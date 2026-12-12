//! Compactions outlive the question's channel. The UI gets a terminal event even if
//! a live task is aborted. A successful checkpoint and its history marker commit together.
use super::*;
use crate::tutor_turn::Notify;
use std::sync::Mutex;
use std::time::Instant;
use tokio::task::JoinHandle;

pub(in crate::conversations) const NOTICE_MIGRATION: Migration = Migration {
    id: "desktop/0084_compactions",
    logged: &[],
    sql: "CREATE TABLE compaction_notices(
              id TEXT PRIMARY KEY,
              conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
              after_turn TEXT NOT NULL,
              data TEXT NOT NULL
          );
          CREATE INDEX notices_by_chat ON compaction_notices(conversation_id);",
};

pub(super) fn completed(c: &Connection, chat: &str) -> DbResult<Vec<Value>> {
    let mut stmt = c.prepare(
        "SELECT n.data, n.after_turn
         FROM compaction_notices n
         JOIN conversations c ON c.id = n.conversation_id
         WHERE c.client_id = ? AND c.deleted = 0
         ORDER BY n.rowid",
    )?;
    let mut rows = stmt.query([chat])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let raw: String = row.get(0)?;
        let mut event: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
        event["after_turn"] = json!(row.get::<_, String>(1)?);
        events.push(event);
    }
    Ok(events)
}

#[tauri::command]
pub async fn conversation_compactions(db: State<'_, Database>, id: String) -> Cmd<Vec<Value>> {
    db.db().await?.read(move |c| completed(c, &id)).await
}

pub(super) struct Checkpoint {
    pub to: u64,
    pub text: String,
}

impl Checkpoint {
    fn insert(&self, tx: &Transaction<'_>, chat: &str) -> DbResult<bool> {
        let tokens = TokenEstimator::default().text(&self.text);
        let count = tx.execute(
            "INSERT INTO checkpoints(
                 id, conversation_id, from_seq, to_seq, summary_json, tokens, created_at
             )
             SELECT ?1, ?2, 1, ?3, ?4, ?5, ?6
             WHERE NOT EXISTS (
                 SELECT 1 FROM checkpoints WHERE conversation_id = ?2 AND to_seq >= ?3
             )",
            params![
                new_id(),
                chat,
                self.to as i64,
                self.text,
                tokens as i64,
                now_ms()
            ],
        )?;
        Ok(count == 1)
    }
}

// The question's client anchor is the id exposed by history_open. Before a
// question, the marker belongs after the newest answered turn, not after the
// oldest group summarised. The current live transcript may still be in flight.
#[derive(Clone)]
pub(super) struct Destination {
    store: Store,
    revision: i64,
    chat: String,
    anchor: String,
    notify: Notify,
}

impl Destination {
    pub(super) fn new(active: &Active, notify: Notify) -> Self {
        Self {
            store: active.store.clone(),
            revision: active.revision,
            chat: active.chat.clone(),
            anchor: active.anchor.clone(),
            notify,
        }
    }

    pub(super) fn start(&self, trigger: &'static str, turns: usize, before: u64) -> Progress {
        let data = json!({
            "conversation_id": self.chat,
            "id": new_id(),
            "kind": if trigger == "emergency" { "omitted" } else { "summary" },
            "trigger": trigger,
            "turns": turns,
            "before": before,
            "state": "started",
        });
        let progress = Progress {
            dest: self.clone(),
            data,
            started: Instant::now(),
            done: false,
            flight: None,
        };
        (self.notify)("compaction", progress.data.clone());
        progress
    }
}

pub(super) struct Progress {
    dest: Destination,
    data: Value,
    started: Instant,
    done: bool,
    flight: Option<Flight>,
}

impl Drop for Progress {
    fn drop(&mut self) {
        if !self.done {
            self.data["state"] = json!("failed");
            self.data["ms"] = json!(self.started.elapsed().as_millis() as u64);
            (self.dest.notify)("compaction", self.data.clone());
        }
    }
}

impl Progress {
    // Keep the conversation reserved through the detached checkpoint transaction,
    // even if the originating live question is interrupted during the write.
    pub(super) fn holding(mut self, flight: Flight) -> Self {
        self.flight = Some(flight);
        self
    }

    /// Dropping the caller must not report failure while an already queued SQLite
    /// transaction commits. Move ownership of the terminal notification into the task.
    pub(super) fn commit(
        mut self,
        after: Value,
        checkpoint: Option<Checkpoint>,
        previous: Option<u64>,
        cancel: CancellationToken,
    ) -> JoinHandle<bool> {
        tokio::spawn(async move {
            let mut event = self.data.clone();
            event["state"] = json!("finished");
            event["after"] = after["used"].clone();
            event["ms"] = json!(self.started.elapsed().as_millis() as u64);
            let chat = self.dest.chat.clone();
            let current = self.dest.anchor.clone();
            let revision = self.dest.revision;
            let context = after.to_string();
            let row = event.clone();
            let wrote = self
                .dest
                .store
                .write(move |tx| {
                    let Some(id) = tx
                        .query_row(
                            "SELECT id FROM conversations
                             WHERE client_id=? AND deleted=0 AND attachment_revision=?",
                            params![chat, revision],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?
                    else {
                        return Ok(false);
                    };
                    let anchor = match previous {
                        Some(seq) => tx
                            .query_row(
                                "SELECT client_id FROM turns
                         WHERE conversation_id = ? AND seq <= ?
                         ORDER BY seq DESC LIMIT 1",
                                params![id, seq as i64],
                                |r| r.get::<_, Option<String>>(0),
                            )
                            .optional()?
                            .flatten()
                            .unwrap_or(current),
                        None => current,
                    };
                    if cancel.is_cancelled() {
                        return Ok(false);
                    }
                    if let Some(summary) = checkpoint {
                        if !summary.insert(tx, &id)? {
                            return Ok(false);
                        }
                    }
                    tx.execute(
                        "INSERT INTO compaction_notices(id, conversation_id, after_turn, data)
                     VALUES(?, ?, ?, ?)",
                        params![row["id"].as_str(), id, anchor, row.to_string()],
                    )?;
                    tx.execute(
                        "UPDATE turns SET context_json = ?
                     WHERE conversation_id = ? AND client_id = ?",
                        params![context, id, anchor],
                    )?;
                    Ok(true)
                })
                .await;
            if !matches!(wrote, Ok(true)) {
                return false;
            }
            self.done = true;
            (self.dest.notify)("compaction", event);
            (self.dest.notify)("compaction_context", after);
            true
        })
    }
}

/// The event bus calls sinks synchronously. Do the SQLite work outside its lock
/// and wait for it before the caller declares the turn complete.
pub struct Omissions {
    dest: Destination,
    running: Mutex<Option<Progress>>,
    writes: Mutex<Vec<JoinHandle<bool>>>,
}

impl Omissions {
    pub fn new(active: &Active, notify: Notify) -> Self {
        Self {
            dest: Destination::new(active, notify),
            running: Mutex::default(),
            writes: Mutex::default(),
        }
    }

    pub fn start(&self, turns: usize, before: u64) {
        *self.running.lock().unwrap() = Some(self.dest.start("emergency", turns, before));
    }

    pub fn finish(&self, after: Option<Value>) {
        if let Some(progress) = self.running.lock().unwrap().take() {
            if let Some(context) = after {
                // The omitted groups have already been removed by the synchronous
                // retry preparation. A later cancellation cannot undo that action.
                let job = progress.commit(context, None, None, CancellationToken::new());
                self.writes.lock().unwrap().push(job);
            }
        }
    }

    pub async fn flush(&self) {
        let writes = std::mem::take(&mut *self.writes.lock().unwrap());
        for job in writes {
            let _ = job.await;
        }
    }
}
