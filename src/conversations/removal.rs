//! Attachment rows and derived context change in the same SQLite transaction.
//! Files are unlinked by the post-commit sweep, which also runs on startup.
use super::*;
use serde_json::json;
use studypal_harness::llm::{tokens::TokenEstimator, Message};

pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0085_removal",
    logged: &[],
    sql: "ALTER TABLE conversations ADD COLUMN attachment_revision INTEGER NOT NULL DEFAULT 0;
          ALTER TABLE turns ADD COLUMN attachment_redacted INTEGER NOT NULL DEFAULT 0;
          CREATE TABLE removed_attachments (
              turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
              client_id TEXT NOT NULL,
              PRIMARY KEY (turn_id, client_id)
          ) WITHOUT ROWID;",
};

/// What the model reads in place of a deleted attachment. The page is told with `DELETED`.
const NOTICE: &str = "附件已删除";
/// Set on a displayed message that lost an attachment.
const DELETED: &str = "attachment_deleted";

fn strip(message: &mut Value, keys: &HashSet<String>) -> bool {
    let Some(files) = message.get_mut("attachments").and_then(Value::as_array_mut) else {
        return false;
    };
    let before = files.len();
    files.retain(|f| !f["id"].as_str().is_some_and(|key| keys.contains(key)));
    files.len() != before
}

fn with_notice(text: &str) -> String {
    if text.lines().any(|line| line.trim() == NOTICE) {
        text.into()
    } else {
        format!("{text}\n{NOTICE}").trim().into()
    }
}

/// The model's copy of a displayed message.
pub(super) fn model_text(message: &Value) -> Value {
    match message["text"].as_str() {
        Some(text) if message[DELETED] == true => json!(with_notice(text)),
        _ => message["text"].clone(),
    }
}

/// Old data only: until U-05 the notice was the last line of the displayed text. Call it
/// for turns in `removed_attachments`, so that a question ending in these words is kept.
pub(super) fn upgrade(message: &mut Value) {
    if message["role"] != "user" || message[DELETED] == true {
        return;
    }
    let text = message["text"].as_str().unwrap_or_default();
    let (rest, last) = text.rsplit_once('\n').unwrap_or(("", text));
    if last == NOTICE {
        message["text"] = json!(rest);
        message[DELETED] = json!(true);
    }
}

/// A window that missed a delete notification may save a stale message again.
/// Keep visible captions, but don't restore the old assistant's model-side copy.
pub(super) fn filter_late(tx: &Transaction<'_>, turn: &str, message: &mut Value) -> DbResult<bool> {
    if message["attachments"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        let mut stmt =
            tx.prepare_cached("SELECT client_id FROM removed_attachments WHERE turn_id = ?")?;
        let keys = stmt
            .query_map([turn], |row| row.get(0))?
            .collect::<rusqlite::Result<HashSet<String>>>()?;
        if strip(message, &keys) {
            message[DELETED] = json!(true);
        }
    }
    if message["role"] != "assistant" {
        return Ok(false);
    }
    Ok(tx.query_row(
        "SELECT attachment_redacted FROM turns WHERE id = ?",
        [turn],
        |row| row.get(0),
    )?)
}

#[derive(Default)]
struct Selection {
    keys: HashSet<String>,
    turns: HashMap<String, HashSet<String>>,
    sequences: HashSet<i64>,
    uploads: HashSet<i64>,
}

pub(super) fn remove_many(tx: &Transaction<'_>, ids: &[String]) -> DbResult<Vec<(String, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    // A JSON array avoids the SQLite parameter limit even on large cleanups.
    let unique: HashSet<_> = ids.iter().collect();
    let batch = json!(unique).to_string();
    let mut chats: HashMap<String, Selection> = HashMap::new();
    let mut removed = Vec::with_capacity(unique.len());
    {
        let mut stmt = tx.prepare(
            "SELECT c.id, c.client_id, t.id, t.seq, a.client_id, a.origin = 'upload'
             FROM attachments a
             JOIN turns t ON t.id = a.turn_id
             JOIN conversations c ON c.id = t.conversation_id
             WHERE a.id IN (SELECT value FROM json_each(?))
               AND a.kind IN ('desktop_file', 'pdf') AND c.deleted = 0",
        )?;
        let mut rows = stmt.query([&batch])?;
        while let Some(row) = rows.next()? {
            let selection = chats.entry(row.get(0)?).or_default();
            let key: String = row.get(4)?;
            selection.keys.insert(key.clone());
            selection
                .turns
                .entry(row.get(2)?)
                .or_default()
                .insert(key.clone());
            let seq = row.get(3)?;
            selection.sequences.insert(seq);
            if row.get::<_, bool>(5)? {
                selection.uploads.insert(seq);
            }
            removed.push((row.get(1)?, key));
        }
    }
    if removed.len() != unique.len() {
        return Err(invalid());
    }

    tx.execute(
        "INSERT OR IGNORE INTO removed_attachments(turn_id, client_id)
         SELECT turn_id, client_id FROM attachments
         WHERE id IN (SELECT value FROM json_each(?))",
        [&batch],
    )?;
    for (chat, mut selection) in chats {
        tx.execute(
            "UPDATE conversations
             SET attachment_revision = attachment_revision + 1
             WHERE id = ?",
            [&chat],
        )?;
        selection.strip_rows(tx, "display_messages")?;
        selection.strip_rows(tx, "model_messages")?;
        selection.redact(tx, &chat)?;
        selection.checkpoints(tx, &chat)?;
    }
    // pdf_pages references attachments with ON DELETE CASCADE.
    let count = tx.execute(
        "DELETE FROM attachments WHERE id IN (SELECT value FROM json_each(?))",
        [&batch],
    )?;
    if count != removed.len() {
        return Err(invalid());
    }
    Ok(removed)
}

// read_turns may read an earlier answer or a long result, which can itself
// contain another tool call's data. Walk those edges once per conversation.
#[derive(Hash, PartialEq, Eq)]
enum Source {
    Turn(i64),
    Result(String),
}

#[derive(Default)]
struct Uses {
    dependents: HashMap<Source, Vec<Source>>,
    pending: Vec<Source>,
}

impl Uses {
    fn link(&mut self, source: Source, consumer: Source) {
        self.dependents.entry(source).or_default().push(consumer);
    }

    fn read_turns(&mut self, seq: i64, arg: &Value, keys: &HashSet<String>) {
        if let Some(key) = arg["id"].as_str() {
            if keys.contains(key) {
                self.pending.push(Source::Turn(seq));
            }
            self.link(Source::Result(key.to_owned()), Source::Turn(seq));
        } else if let Some(earlier) = arg["seq"].as_i64() {
            self.link(Source::Turn(earlier), Source::Turn(seq));
        }
    }

    fn pdf_result(text: &str, keys: &HashSet<String>) -> bool {
        text.strip_prefix("附件 ")
            .and_then(|s| s.split_once('，'))
            .is_some_and(|(key, _)| keys.contains(key))
    }

    fn replay(&mut self, seq: i64, raw: &str, keys: &HashSet<String>) -> DbResult<()> {
        let messages: Vec<Message> = serde_json::from_str(raw).map_err(|_| invalid())?;
        for message in messages {
            match message {
                Message::Assistant { tool_calls, .. } => {
                    for call in tool_calls {
                        let args =
                            serde_json::from_str::<Value>(&call.arguments).unwrap_or_default();
                        match call.name.as_str() {
                            "read_pdf"
                                if args["attachment_id"]
                                    .as_str()
                                    .is_some_and(|id| keys.contains(id)) =>
                            {
                                self.pending.push(Source::Turn(seq));
                            }
                            "read_turns" => self.read_turns(seq, &args, keys),
                            _ => {}
                        }
                    }
                }
                Message::Tool { content, .. } if Self::pdf_result(&content, keys) => {
                    self.pending.push(Source::Turn(seq));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn stopped(&mut self, seq: i64, raw: &str, keys: &HashSet<String>) -> DbResult<()> {
        let steps: Vec<Value> = serde_json::from_str(raw).map_err(|_| invalid())?;
        for step in steps {
            if step["attachment"]
                .as_str()
                .is_some_and(|key| keys.contains(key))
            {
                self.pending.push(Source::Turn(seq));
            } else if step["name"] == "read_turns" && step["ok"] == true {
                // Older stopped turns record a successful read but omit its target.
                if let Some(arg) = step
                    .get("source")
                    .filter(|v| v["id"].is_string() || v["seq"].as_i64().is_some())
                {
                    self.read_turns(seq, arg, keys);
                } else {
                    self.pending.push(Source::Turn(seq));
                }
            }
        }
        Ok(())
    }

    fn results(
        &mut self,
        tx: &Transaction<'_>,
        chat: &str,
        keys: &HashSet<String>,
    ) -> DbResult<()> {
        let mut stmt = tx.prepare(
            "SELECT r.id, t.seq, substr(r.content, 1, 256)
             FROM tool_results r
             LEFT JOIN turns t ON t.conversation_id = r.conversation_id
                              AND t.client_id = r.anchor
             WHERE r.conversation_id = ?",
        )?;
        let mut rows = stmt.query([chat])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let seq: Option<i64> = row.get(1)?;
            let start: String = row.get(2)?;
            // Cancelled calls may have saved their full PDF result without a replay.
            if Self::pdf_result(&start, keys) {
                self.pending.push(Source::Result(id.clone()));
                if let Some(n) = seq {
                    self.pending.push(Source::Turn(n));
                }
            }
            if let Some(n) = seq {
                self.link(Source::Turn(n), Source::Result(id));
            }
        }
        Ok(())
    }

    fn collect(mut self, sequences: &mut HashSet<i64>) -> HashSet<String> {
        self.pending.extend(sequences.drain().map(Source::Turn));
        let mut results = HashSet::new();
        while let Some(item) = self.pending.pop() {
            if let Some(children) = self.dependents.remove(&item) {
                self.pending.extend(children);
            }
            match item {
                Source::Turn(seq) => {
                    sequences.insert(seq);
                }
                Source::Result(id) => {
                    results.insert(id);
                }
            }
        }
        results
    }
}

impl Selection {
    fn strip_rows(&self, tx: &Transaction<'_>, table: &str) -> DbResult<()> {
        let mut read = tx.prepare_cached(&format!(
            "SELECT id, content_json FROM {table} WHERE turn_id = ?"
        ))?;
        let mut write =
            tx.prepare_cached(&format!("UPDATE {table} SET content_json = ? WHERE id = ?"))?;
        for (turn, keys) in &self.turns {
            let mut rows = read.query([turn])?;
            while let Some(row) = rows.next()? {
                let raw: String = row.get(1)?;
                let mut message: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
                if strip(&mut message, keys) {
                    if table == "display_messages" {
                        upgrade(&mut message);
                        message[DELETED] = json!(true);
                    } else {
                        let text = message["text"].as_str().unwrap_or_default();
                        message["text"] = json!(with_notice(text));
                    }
                    write.execute(params![message.to_string(), row.get::<_, String>(0)?])?;
                }
            }
        }
        Ok(())
    }

    // history() automatically supplies the latest answered upload to a later
    // question, even when the model makes no tool calls. Old rows don't record
    // the actual input. The next upload still receives the previous file in
    // history, then replaces it for future requests. Camera frames never do.
    fn implicit_reads(&mut self, tx: &Transaction<'_>, chat: &str) -> DbResult<()> {
        let Some(first) = self.uploads.iter().min().copied() else {
            return Ok(());
        };
        let mut stmt = tx.prepare(
            "SELECT t.seq, EXISTS(
                 SELECT 1 FROM attachments a
                 JOIN model_messages m ON m.turn_id=a.turn_id AND m.seq=1
                 WHERE a.turn_id=t.id AND a.origin='upload'
                   AND trim(json_extract(m.content_json, '$.text')) <> ''
             )
             FROM turns t WHERE t.conversation_id=? AND t.seq>=? ORDER BY t.seq",
        )?;
        let mut rows = stmt.query(params![chat, first])?;
        let mut exposed = false;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            if exposed {
                self.sequences.insert(seq);
            }
            if row.get::<_, bool>(1)? {
                exposed = self.uploads.contains(&seq);
            }
        }
        Ok(())
    }

    fn redact(&mut self, tx: &Transaction<'_>, chat: &str) -> DbResult<()> {
        self.implicit_reads(tx, chat)?;
        let mut uses = Uses::default();
        uses.results(tx, chat, &self.keys)?;
        let mut stmt = tx.prepare(
            "SELECT t.seq, json_extract(m.content_json, '$.replay'), t.steps_json
             FROM turns t
             LEFT JOIN model_messages m ON m.turn_id = t.id AND m.seq = 1
             WHERE t.conversation_id = ? AND t.seq >= ?
               AND (t.steps_json IS NOT NULL OR instr(m.content_json, 'replay') > 0)",
        )?;
        let first = self.sequences.iter().min().ok_or_else(invalid)?;
        let mut rows = stmt.query(params![chat, first])?;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let raw: Option<String> = row.get(1)?;
            if let Some(text) = raw.as_deref().filter(|s| *s != "[]") {
                uses.replay(seq, text, &self.keys)?;
            } else if let Some(steps) = row.get::<_, Option<String>>(2)? {
                uses.stopped(seq, &steps, &self.keys)?;
            }
        }
        let results = uses.collect(&mut self.sequences);
        if !results.is_empty() {
            tx.execute(
                "DELETE FROM tool_results
                 WHERE conversation_id = ? AND id IN (SELECT value FROM json_each(?))",
                params![chat, json!(results).to_string()],
            )?;
        }
        // A visible answer may quote a deleted document. Preserve the student's
        // display history while retiring the whole replay group and model text.
        let affected = json!(self.sequences).to_string();
        tx.execute(
            "UPDATE turns SET attachment_redacted = 1
             WHERE conversation_id = ? AND seq IN (SELECT value FROM json_each(?))",
            params![chat, affected],
        )?;
        tx.execute(
            "UPDATE model_messages SET content_json = json_object('text', ?1)
             WHERE seq = 1 AND role = 'assistant' AND turn_id IN (
                 SELECT id FROM turns
                 WHERE conversation_id = ?2 AND seq IN (SELECT value FROM json_each(?3))
             )",
            params![NOTICE, chat, affected],
        )?;
        Ok(())
    }

    fn checkpoints(&self, tx: &Transaction<'_>, chat: &str) -> DbResult<()> {
        let first = self.sequences.iter().min().ok_or_else(invalid)?;
        let mut read = tx.prepare(
            "SELECT id, summary_json FROM checkpoints
             WHERE conversation_id = ? AND to_seq >= ?",
        )?;
        let mut write =
            tx.prepare("UPDATE checkpoints SET summary_json = ?, tokens = ? WHERE id = ?")?;
        let mut rows = read.query(params![chat, first])?;
        let estimator = TokenEstimator::default();
        while let Some(row) = rows.next()? {
            let raw: String = row.get(1)?;
            let mut summary: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
            let references = |item: &Value| {
                item["seq"]
                    .as_i64()
                    .is_some_and(|seq| self.sequences.contains(&seq))
            };
            let mut changed = false;
            // The two required fields must still satisfy compact::validate.
            for name in ["goal", "student_state"] {
                if references(&summary[name]) {
                    summary[name]["text"] = json!(NOTICE);
                    changed = true;
                }
            }
            for name in ["resolved", "open", "attempts", "quotes", "refs"] {
                if let Some(items) = summary[name].as_array_mut() {
                    let count = items.len();
                    items.retain(|item| !references(item));
                    changed |= items.len() != count;
                }
            }
            if changed {
                let raw = summary.to_string();
                write.execute(params![
                    raw,
                    estimator.text(&raw) as i64,
                    row.get::<_, String>(0)?
                ])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studypal_harness::llm::ToolCall;

    fn sample() -> Save {
        let mut changes = vec![];
        for n in 1..=5 {
            let anchor = format!("q{n}");
            let mut question = json!({"role": "user", "text": format!("question {n}")});
            if n == 1 {
                question["attachments"] = json!([
                    {"id":"paper","camera":true},
                    {"id":"detail","camera":true}
                ]);
            }
            let answer = if n < 5 {
                "quoted private material"
            } else {
                "unrelated answer"
            };
            changes.push(json!({"id":anchor,"anchor":anchor,"message":question}));
            changes.push(json!({
                "id": format!("a{n}"), "anchor": anchor,
                "message": {"role":"assistant","text":answer}
            }));
        }
        serde_json::from_value(json!({
            "id":"lesson", "title":"Notes", "updated":100, "create":true,
            "changes":changes,
            "files":[
                {"id":"paper","name":"page.jpg","camera":true,"text":"","images":["page"]},
                {"id":"detail","name":"crop.jpg","camera":true,"text":"","images":["crop"]}
            ]
        }))
        .unwrap()
    }

    fn files(tx: &Transaction<'_>) -> DbResult<Vec<String>> {
        let mut stmt = tx.prepare("SELECT id FROM attachments ORDER BY client_id")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn add_dependencies(tx: &Transaction<'_>) -> DbResult<()> {
        for (seq, name, args) in [
            (
                2,
                "read_pdf",
                json!({"attachment_id":"paper","pages":"1","mode":"text"}),
            ),
            (3, "read_turns", json!({"id":"saved"})),
            (4, "read_turns", json!({"seq":3})),
        ] {
            let replay = vec![
                Message::Assistant {
                    content: None,
                    reasoning_content: String::new(),
                    tool_calls: vec![ToolCall {
                        id: "call".to_owned(),
                        name: name.to_owned(),
                        arguments: args.to_string(),
                    }],
                },
                Message::Tool {
                    call_id: "call".to_owned(),
                    content: "private".to_owned(),
                },
            ];
            tx.execute(
                "UPDATE model_messages
                 SET content_json = json_set(content_json, '$.replay', json(?))
                 WHERE seq = 1 AND turn_id = (SELECT id FROM turns WHERE seq = ?)",
                params![json!(replay).to_string(), seq],
            )?;
        }
        tx.execute(
            "UPDATE turns SET steps_json = ? WHERE seq = 5",
            [json!([{"name":"read_turns", "ok":true, "source":{"id":"other"}}]).to_string()],
        )?;
        for (id, anchor, text) in [("saved", "q2", "private"), ("other", "q5", "safe")] {
            tx.execute(
                "INSERT INTO tool_results(id, conversation_id, anchor, content)
                 SELECT ?, id, ?, ? FROM conversations WHERE client_id = 'lesson'",
                params![id, anchor, text],
            )?;
        }
        for (id, source) in [("mixed", 1), ("unrelated", 5)] {
            let mut summary = json!({
                "goal":{"seq":source,"text":if source == 1 {"private"} else {"keep"}},
                "student_state":{"seq":5,"text":"keep"},
                "resolved":[],"open":[],"attempts":[],"quotes":[],"refs":[]
            });
            if source == 1 {
                summary["quotes"] = json!([
                    {"seq":4,"text":"private"},
                    {"seq":5,"text":"unrelated quote"}
                ]);
                summary["refs"] = json!([{"seq":2,"text":"private"}]);
            }
            tx.execute(
                "INSERT INTO checkpoints(
                     id, conversation_id, from_seq, to_seq, summary_json, tokens, created_at
                 )
                 SELECT ?, id, 1, 5, ?, 999, 100 FROM conversations WHERE client_id = 'lesson'",
                params![id, summary.to_string()],
            )?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn batch_redacts_indirect_reads_keeps_other_sources_and_blocks_stale_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
            .await
            .unwrap()
            .unwrap();
        let data = db.clone();
        let database = Database {
            opening: async move { Ok(data) }.boxed().shared(),
        };
        let folder = db.files.clone();
        db.store
            .write(move |tx| {
                let project = default_project(tx)?;
                write_chat(tx, &project, &folder, sample())?;
                add_dependencies(tx)?;
                let mut ids = files(tx)?;
                assert_eq!(ids.len(), 2);
                ids.push(ids[0].clone());
                assert_eq!(remove_many(tx, &ids)?.len(), 2);
                // A different window saves its stale snapshots after the delete notification.
                write_chat(tx, &project, &folder, sample())?;
                assert!(files(tx)?.is_empty());
                let revision: i64 = tx.query_row(
                    "SELECT attachment_revision FROM conversations WHERE client_id = 'lesson'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(revision, 1);
                for table in ["display_messages", "model_messages"] {
                    let raw: String = tx.query_row(
                        &format!(
                            "SELECT content_json FROM {table}
                         WHERE turn_id = (SELECT id FROM turns WHERE seq = 1) AND role = 'user'"
                        ),
                        [],
                        |row| row.get(0),
                    )?;
                    let user: Value = serde_json::from_str(&raw).unwrap();
                    let display = table == "display_messages";
                    let text = if display {
                        "question 1"
                    } else {
                        "question 1\n附件已删除"
                    };
                    assert_eq!(user["text"], text);
                    assert_eq!(user[DELETED] == true, display);
                    assert_eq!(user["attachments"], json!([]));
                }
                let visible: String = tx.query_row(
                    "SELECT json_extract(content_json, '$.text') FROM display_messages
                 WHERE role = 'assistant' AND turn_id = (SELECT id FROM turns WHERE seq = 1)",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(visible, "quoted private material");
                let read = |id| {
                    tx.query_row(
                        "SELECT summary_json, tokens FROM checkpoints WHERE id = ?",
                        [id],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                    )
                };
                let (mixed, cost) = read("mixed")?;
                assert_eq!(cost, TokenEstimator::default().text(&mixed) as i64);
                assert!(mixed.contains("unrelated quote") && !mixed.contains("private"));
                let summary: Value = serde_json::from_str(&mixed).unwrap();
                assert!(studypal_harness::agent::compact::validate(&summary, 5));
                assert_eq!(read("unrelated")?.1, 999);
                Ok(())
            })
            .await
            .unwrap();
        let active = database.bind("lesson", "new".into()).await.unwrap();
        let reader = compact::ReadTurns::new(active);
        for key in ["paper", "detail", "saved"] {
            assert!(reader.fetch(&json!({"id":key})).await.is_none());
        }
        for n in 1..=4 {
            let turn = reader.fetch(&json!({"seq": n})).await.unwrap();
            assert!(!turn.content.contains("private"));
        }
        assert_eq!(
            reader.fetch(&json!({"id":"other"})).await.unwrap().content,
            "safe"
        );
        let history = database.history("lesson").await.unwrap();
        assert_eq!(history.len(), 5);
        assert_eq!(history[4].answer, "unrelated answer");
        assert!(history[..4]
            .iter()
            .all(|t| t.answer == NOTICE && t.replay.is_empty()));
    }

    #[test]
    fn deleted_files_are_a_field_for_the_page_and_old_rows_are_converted() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let folder = db.files.clone();
        db.store
            .write_blocking(move |tx| {
                let project = default_project(tx)?;
                write_chat(tx, &project, &folder, sample())?;
                let ids = files(tx)?;
                remove_many(tx, &ids[..1])?;
                let first = |tx: &Transaction<'_>| -> DbResult<Value> {
                    Ok(read_rows(tx, "lesson")?.remove(0).message)
                };
                let model = |tx: &Transaction<'_>| -> DbResult<String> {
                    Ok(tx.query_row(
                        "SELECT json_extract(m.content_json, '$.text') FROM model_messages m
                         JOIN turns t ON t.id = m.turn_id WHERE t.seq = 1 AND m.seq = 0",
                        [],
                        |r| r.get(0),
                    )?)
                };
                let shown = first(tx)?;
                assert_eq!(
                    (&shown["text"], &shown[DELETED]),
                    (&json!("question 1"), &json!(true))
                );

                // The page saves the message again as it got it: the model keeps the notice.
                let mut again = sample();
                again.files.clear();
                again.changes.truncate(1);
                again.changes[0].message = shown.clone();
                write_chat(tx, &project, &folder, again)?;
                assert_eq!(first(tx)?, shown);
                assert_eq!(model(tx)?, "question 1\n附件已删除");

                // A row written before U-05 reads the same, also after another file goes.
                let old = "UPDATE display_messages
                           SET content_json = json_remove(json_set(content_json, '$.text', ?),
                                                          '$.attachment_deleted')
                           WHERE role = 'user' AND turn_id = (SELECT id FROM turns WHERE seq = ?)";
                tx.execute(old, params!["question 1\n附件已删除", 1])?;
                assert_eq!(first(tx)?, shown);
                remove_many(tx, &ids[1..])?;
                let shown = first(tx)?;
                assert_eq!(
                    (&shown["text"], &shown[DELETED]),
                    (&json!("question 1"), &json!(true))
                );
                assert_eq!(shown["attachments"], json!([]));
                tx.execute(old, params!["附件已删除", 1])?;
                let shown = first(tx)?;
                assert_eq!(
                    (&shown["text"], &shown[DELETED]),
                    (&json!(""), &json!(true))
                );

                // The same words in a question that lost nothing are the student's own.
                tx.execute(old, params!["为什么显示\n附件已删除", 2])?;
                let own = read_rows(tx, "lesson")?.remove(2).message;
                assert_eq!(own["text"], "为什么显示\n附件已删除");
                assert!(own[DELETED].is_null());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn upload_is_supplied_without_tools_until_the_next_answered_upload() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let folder = db.files.clone();
        db.store
            .write_blocking(move |tx| {
                let mut data = sample();
                for f in &mut data.files {
                    f.camera = false;
                }
                data.changes[0].message["attachments"] = json!([{"id":"paper"}]);
                data.changes[6].message["attachments"] = json!([{"id":"detail"}]);
                write_chat(tx, &default_project(tx)?, &folder, data)?;
                add_dependencies(tx)?;
                // No recorded tool calls. Only the automatic history input links
                // the second, third and fourth answers to the first upload.
                tx.execute(
                    "UPDATE model_messages SET content_json=json_remove(content_json,'$.replay')",
                    [],
                )?;
                let ids = files(tx)?;
                let paper = tx.query_row(
                    "SELECT id FROM attachments WHERE client_id='paper'",
                    [],
                    |r| r.get(0),
                )?;
                remove_many(tx, &[paper])?;
                assert_eq!(files(tx)?, &ids[..1]);
                let turns = context::history(tx, &folder, "lesson")?;
                assert!(turns[..4].iter().all(|t| t.answer == NOTICE));
                assert_eq!(turns[3].attachments.len(), 1);
                assert_eq!(turns[4].answer, "unrelated answer");
                let summary: String = tx.query_row(
                    "SELECT summary_json FROM checkpoints WHERE id='mixed'",
                    [],
                    |r| r.get(0),
                )?;
                assert!(summary.contains("unrelated quote") && !summary.contains("private"));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn stopped_read_with_a_filtered_target_is_treated_as_unknown() {
        let mut uses = Uses::default();
        let raw = json!([
            {"name":"read_turns","ok":true,"source":{}},
            {"name":"read_turns","ok":false,"source":{"seq":1}}
        ]);
        uses.stopped(2, &raw.to_string(), &HashSet::new()).unwrap();
        let mut affected = HashSet::new();
        uses.collect(&mut affected);
        assert_eq!(affected, HashSet::from([2]));
    }

    #[test]
    fn rollback_preserves_files_and_restart_sweeps_committed_orphans() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let folder = db.files.clone();
        let ids = db
            .store
            .write_blocking(move |tx| {
                write_chat(tx, &default_project(tx)?, &folder, sample())?;
                let ids = files(tx)?;
                for id in &ids {
                    let bytes = fs::metadata(file_path(&folder, id)?)?.len();
                    tx.execute(
                        "UPDATE attachments SET disk_bytes = ? WHERE id = ?",
                        params![bytes as i64, id],
                    )?;
                }
                fs::write(file_path(&folder, &ids[0])?.with_extension("pdf"), b"pdf")?;
                tx.execute(
                    "UPDATE attachments SET kind = 'pdf', disk_bytes = disk_bytes + 7 WHERE id = ?",
                    [&ids[0]],
                )?;
                tx.execute(
                    "INSERT INTO pdf_pages(attachment_id, page, text) VALUES (?, 1, 'test')",
                    [&ids[0]],
                )?;
                Ok(ids)
            })
            .unwrap();
        let target = file_path(&db.files, &ids[0]).unwrap();
        let retained = file_path(&db.files, &ids[1]).unwrap();
        let all = ids.clone();
        let aborted: DbResult<()> = db.store.write_blocking(move |tx| {
            remove_many(tx, &all)?;
            Err(invalid())
        });
        assert!(aborted.is_err());
        assert!(target.exists() && retained.exists());
        db.store
            .write_blocking(move |tx| {
                assert_eq!(files(tx)?, ids);
                remove_many(tx, &ids[..1])?;
                Ok(())
            })
            .unwrap();
        // Simulate a process exit after sqlite commit but before the caller's sweep.
        drop(db);
        assert!(target.exists() && target.with_extension("pdf").exists());
        let reopened = HistoryDb::open(dir.path()).unwrap();
        assert!(!target.exists() && !target.with_extension("pdf").exists());
        reopened
            .store
            .read(|c| {
                let used: i64 =
                    c.query_row("SELECT sum(disk_bytes) FROM attachments", [], |r| r.get(0))?;
                let pages: i64 = c.query_row("SELECT count(*) FROM pdf_pages", [], |r| r.get(0))?;
                assert_eq!(used, fs::metadata(&retained)?.len() as i64);
                assert_eq!(pages, 0);
                Ok(())
            })
            .unwrap();
    }
}
