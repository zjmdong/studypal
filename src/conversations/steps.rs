//! Only public step fields cross IPC. Resolve PDF names at read time, so deletion
//! removes the name from every later turn without rewriting a conversation.
use super::*;
use serde_json::json;
use std::time::Instant;

pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0084_steps",
    logged: &[],
    sql: "ALTER TABLE turns ADD COLUMN steps_json TEXT;",
};

#[derive(Default)]
pub struct Steps {
    rows: Vec<Value>,
    running: HashMap<String, (usize, Instant)>,
    reasoning: Option<(usize, Instant)>,
}

fn safe_label(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let unsafe_text = [
        "sk-",
        "bearer",
        "://",
        "/",
        "\\",
        "www.",
        "token=",
        "api_key",
        "apikey",
        "localhost",
        "github_pat_",
        "ghp_",
        "authorization",
    ];
    if text.chars().any(char::is_control) || unsafe_text.iter().any(|s| lower.contains(s)) {
        return None;
    }
    Some(text.chars().take(80).collect())
}
fn title(file: Option<&str>, args: &Value) -> String {
    let name = file.unwrap_or("PDF");
    match args["pages"].as_str() {
        Some(p) => format!("读取 {name} 第 {p} 页"),
        None => format!("读取 {name}"),
    }
}
fn describe(step: &mut Value, file: Option<&str>) {
    step["title"] = json!(title(file, &step["args"]));
    if let Some(name) = file {
        step["file"] = json!(name);
    }
}

impl Steps {
    pub fn delta(&mut self, delta: &str) {
        let (index, _) = self.reasoning.get_or_insert_with(|| {
            let n = self.rows.len();
            self.rows.push(json!({"type":"reasoning","text":"","ms":0}));
            (n, Instant::now())
        });
        if let Value::String(s) = &mut self.rows[*index]["text"] {
            s.push_str(delta);
        }
    }

    pub fn reasoned(&mut self, ms: u64) {
        if let Some((i, _)) = self.reasoning.take() {
            self.rows[i]["ms"] = json!(ms);
        }
    }

    pub fn start(
        &mut self,
        call_id: &str,
        name: &str,
        raw: &str,
        files: &HashMap<String, String>,
    ) -> Value {
        let input: Value = serde_json::from_str(raw).unwrap_or_default();
        let mut args = json!({});
        let mut key = None;
        let mut file = None;
        let label = match name {
            "read_pdf" => {
                key = input["attachment_id"]
                    .as_str()
                    .filter(|id| files.contains_key(*id));
                file = key.and_then(|id| safe_label(&files[id]));
                if let Some(pages) = input["pages"].as_str().filter(|s| {
                    !s.is_empty()
                        && s.len() <= 64
                        && s.chars().all(|c| c.is_ascii_digit() || ", -".contains(c))
                }) {
                    args["pages"] = json!(pages);
                }
                if let Some(mode @ ("image" | "text")) = input["mode"].as_str() {
                    args["mode"] = json!(mode);
                }
                "读取 PDF"
            }
            "read_turns" => "查阅对话原文",
            "read_aloud" => "朗读选定内容",
            "search_memory" => {
                if let Some(query) = input["query"].as_str().and_then(safe_label) {
                    args["query"] = json!(query);
                }
                "搜索学习记忆"
            }
            "remember" => "保存学习记忆",
            "forget" => "移除学习记忆",
            _ => "使用工具",
        };
        let mut event = json!({"call_id":call_id, "name":name, "title":label, "args":args});
        let mut stored = event.clone();
        stored["type"] = json!("tool");
        if name == "read_turns" {
            stored["source"] = input.clone();
        }
        if name == "read_pdf" {
            stored["attachment"] = json!(key);
            describe(&mut event, file.as_deref());
        }
        self.running
            .insert(call_id.to_owned(), (self.rows.len(), Instant::now()));
        self.rows.push(stored);
        event["args_preview"] = json!(args.to_string());
        event
    }

    pub fn end(&mut self, call_id: &str, ok: bool, error: Option<Value>) -> Value {
        let active = self.running.remove(call_id);
        let ms = active.map_or(0, |(_, started)| started.elapsed().as_millis() as u64);
        let summary = if ok {
            "已完成"
        } else {
            error
                .as_ref()
                .and_then(|e| e["message"].as_str())
                .unwrap_or("操作失败，请重试。")
        };
        let mut result = json!({"call_id":call_id,"ok":ok,"ms":ms,"summary":summary});
        if !ok {
            result["error"] = error.unwrap_or_else(
                || json!({"code":"failed","params":{},"message":"操作失败，请重试。"}),
            );
        }
        if let Some((index, _)) = active {
            self.rows[index]
                .as_object_mut()
                .unwrap()
                .extend(result.as_object().unwrap().clone());
        }
        result
    }

    pub fn finish(mut self) -> Value {
        if let Some((_, started)) = self.reasoning {
            self.reasoned(started.elapsed().as_millis() as u64);
        }
        for call in self.running.keys().cloned().collect::<Vec<_>>() {
            self.end(
                &call,
                false,
                Some(json!({
                    "code":"cancelled","params":{},"message":"本轮已取消。"
                })),
            );
        }
        Value::Array(self.rows)
    }
}

fn read(c: &Connection, id: &str) -> DbResult<Vec<Value>> {
    let row = c
        .query_row(
            "SELECT t.conversation_id, t.steps_json, t.thinking_ms,
                json_extract(m.content_json,'$.reasoning_content')
         FROM turns t
         LEFT JOIN model_messages m ON m.turn_id=t.id AND m.seq=1
         WHERE t.runtime_id=?1 OR t.id=?1 OR t.client_id=?1
         ORDER BY t.runtime_id=?1 DESC, t.id=?1 DESC LIMIT 1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((chat, steps, ms, old)) = row else {
        return Ok(vec![]);
    };
    let Some(raw) = steps else {
        return Ok(old
            .filter(|s| !s.is_empty())
            .map(|text| json!({"type":"reasoning","text":text,"ms":ms.unwrap_or_default()}))
            .into_iter()
            .collect());
    };
    let mut results: Vec<Value> = serde_json::from_str(&raw).map_err(|_| invalid())?;
    let mut lookup = c.prepare(
        "SELECT a.description FROM attachments a
         JOIN turns t ON a.turn_id=t.id
         WHERE t.conversation_id=? AND a.client_id=? AND a.kind='pdf'",
    )?;
    for step in &mut results {
        if let Some(row) = step.as_object_mut() {
            row.remove("source");
        }
        if let Some(key) = step.as_object_mut().and_then(|o| o.remove("attachment")) {
            let file = lookup
                .query_row(params![chat, key.as_str()], |r| r.get::<_, String>(0))
                .optional()?
                .as_deref()
                .and_then(safe_label);
            describe(step, file.as_deref());
        }
    }
    Ok(results)
}

#[tauri::command]
pub async fn turn_steps(db: State<'_, Database>, turn_id: String) -> Cmd<Vec<Value>> {
    db.db().await?.read(move |c| read(c, &turn_id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_keep_order_on_restart_and_resolve_names_until_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let mut steps = Steps::default();
        let names = HashMap::from([("f".to_string(), "讲义.pdf".to_string())]);
        steps.delta("开始");
        steps.delta("检查");
        steps.reasoned(800);
        let event = steps.start(
            "1",
            "read_pdf",
            r#"{"attachment_id":"f","pages":"57","mode":"text","extra":"hidden"}"#,
            &names,
        );
        assert_eq!(event["file"], "讲义.pdf");
        assert_eq!(event["title"], "读取 讲义.pdf 第 57 页");
        assert_eq!(event["args"], json!({"pages":"57","mode":"text"}));
        assert!(event.get("attachment_id").is_none());
        steps.end("1", true, None);
        steps.delta("再次核对");
        steps.reasoned(140);
        steps.start("2", "search_memory", r#"{"query":"复习"}"#, &names);
        steps.end(
            "2",
            false,
            Some(json!({"code":"denied","params":{},"message":"权限不足"})),
        );
        steps.start("3", "read_turns", "{}", &names);
        let saved = steps.finish().to_string();
        assert!(!saved.contains("讲义.pdf") && !saved.contains("hidden"));
        {
            let db = HistoryDb::open(dir.path()).unwrap();
            let files = db.files.clone();
            db.store
                .write_blocking(move |tx| {
                    let project = default_project(tx)?;
                    let data = json!({
                        "id":"a","title":"a","updated":100,"create":true,
                        "changes":[{"id":"q","anchor":"q",
                            "message":{"role":"user","text":"读","attachments":[{"id":"f"}]}}],
                        "files":[{"id":"f","name":"讲义.pdf","text":"资料","images":[]}]
                    });
                    write_chat(tx, &project, &files, serde_json::from_value(data).unwrap())?;
                    tx.execute("UPDATE attachments SET kind='pdf'", [])?;
                    tx.execute("UPDATE turns SET steps_json=?, runtime_id='rt'", [saved])?;
                    Ok(())
                })
                .unwrap();
        }
        let db = HistoryDb::open(dir.path()).unwrap();
        db.store
            .write_blocking(|tx| {
                let rows = read(tx, "rt")?;
                assert_eq!(rows.len(), 5);
                assert_eq!(
                    rows[0],
                    json!({"type":"reasoning","text":"开始检查","ms":800})
                );
                assert_eq!(rows[1]["file"], "讲义.pdf");
                assert_eq!(rows[2]["ms"], 140);
                assert_eq!(rows[3]["args"]["query"], "复习");
                assert_eq!(rows[3]["error"]["code"], "denied");
                assert_eq!(rows[4]["error"]["code"], "cancelled");
                assert_eq!(rows, read(tx, "q")?);
                tx.execute("DELETE FROM attachments", [])?;
                assert!(!json!(read(tx, "q")?).to_string().contains("讲义.pdf"));
                tx.execute("UPDATE turns SET steps_json=NULL, thinking_ms=42", [])?;
                tx.execute(
                    "INSERT INTO model_messages(id,turn_id,seq,role,content_json)
                 SELECT ?,id,1,'assistant',? FROM turns",
                    params![new_id(), json!({"reasoning_content":"旧记录"}).to_string()],
                )?;
                assert_eq!(read(tx, "q")?[0]["text"], "旧记录");
                assert!(read(tx, "missing")?.is_empty());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn unsafe_names_and_queries_are_not_forwarded() {
        let mut steps = Steps::default();
        let query = json!({"query": "代数".repeat(45)}).to_string();
        let event = steps.start("id", "search_memory", &query, &HashMap::new());
        assert_eq!(event["args"]["query"], "代数".repeat(40));
        for raw in [
            "sk-example",
            "HTTPS://host",
            "d:\\user",
            "/tmp/a",
            "bearer abc",
        ] {
            let names = HashMap::from([("f".to_owned(), raw.to_owned())]);
            let mut steps = Steps::default();
            let event = steps.start("a", "read_pdf", r#"{"attachment_id":"f"}"#, &names);
            assert!(event.get("file").is_none());
            let query = json!({"query":raw}).to_string();
            let event = steps.start("b", "search_memory", &query, &names);
            assert_eq!(event["args"], json!({}));
        }
    }
}
