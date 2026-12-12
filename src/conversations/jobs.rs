//! An end-of-conversation signal uses the provider of that conversation, never a later selection.
use super::*;
use std::sync::{LazyLock, Mutex};
use studypal_harness::{
    llm::ByokProvider,
    modules::memory::write::{enabled, Source, Writer},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Job {
    turn: turn::Active,
    provider: ByokProvider,
    model: String,
}
static PENDING: LazyLock<Mutex<HashMap<String, Job>>> = LazyLock::new(Mutex::default);
static WRITER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn completed(turn: &turn::Active, provider: &ByokProvider, model: &str) {
    let job = Job {
        turn: turn.clone(),
        provider: provider.clone(),
        model: model.to_string(),
    };
    PENDING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(turn.chat.clone(), job.clone());
    schedule(job, false);
}

#[tauri::command]
pub fn memory_finish(id: String) {
    if let Some(job) = PENDING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&id)
    {
        schedule(job, true)
    }
}

fn schedule(job: Job, end: bool) {
    tauri::async_runtime::spawn(async move {
        let _guard = WRITER.lock().await;
        let handle = tokio::runtime::Handle::current();
        let result = tokio::task::spawn_blocking(move || handle.block_on(job.run(end))).await;
        if !matches!(result, Ok(Ok(()))) {
            crate::diag!("memory", "deferred memory update");
        }
    });
}

fn pending(c: &Connection, chat: &str) -> DbResult<(String, String, i64, Vec<Source>)> {
    if !enabled(c)? {
        return Ok(Default::default());
    }
    let Some((id, project)) = c
        .query_row(
            "SELECT id,project_id FROM conversations WHERE client_id=? AND deleted=0",
            [chat],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(Default::default());
    };
    let mut q=c.prepare("SELECT t.seq,t.id,json_extract(m.content_json,'$.text') FROM turns t
        JOIN model_messages m ON m.turn_id=t.id AND m.role='user' AND m.seq=0
        WHERE t.conversation_id=?1 AND t.status='ok' AND t.seq>coalesce((SELECT CAST(value_json AS INTEGER)
        FROM settings_kv WHERE key='memory.cursor.'||?1),0) ORDER BY t.seq LIMIT 20")?;
    let mut rows = q.query([&id])?;
    let mut turns = vec![];
    let mut last = 0;
    while let Some(row) = rows.next()? {
        last = row.get(0)?;
        turns.push(Source {
            id: row.get(1)?,
            text: row.get::<_, String>(2)?.chars().take(4000).collect(),
        });
    }
    Ok((id, project, last, turns))
}

impl Job {
    async fn run(self, end: bool) -> anyhow::Result<()> {
        let store = &self.turn.store;
        if end {
            let (id, project, _, _) = store.read(|c| pending(c, &self.turn.chat))?;
            if !id.is_empty() {
                let cancel = CancellationToken::new();
                let writer = Writer {
                    provider: &self.provider,
                    model: &self.model,
                    store,
                    index: &self.turn.vectors,
                    project: &project,
                    encoder: crate::embedding::current(),
                    cancel: &cancel,
                };
                loop {
                    match writer.episode(&id).await {
                        Ok(true) => continue,
                        Ok(false) => break,
                        Err(_) => {
                            crate::diag!("memory", "episode deferred");
                            break;
                        }
                    }
                }
            }
        }
        loop {
            let (id, project, last, source) = store.read(|c| pending(c, &self.turn.chat))?;
            if source.is_empty() || (!end && source.len() < 20) {
                break;
            }
            let cancel = CancellationToken::new();
            let writer = Writer {
                provider: &self.provider,
                model: &self.model,
                store,
                index: &self.turn.vectors,
                project: &project,
                encoder: crate::embedding::current(),
                cancel: &cancel,
            };
            writer.extract(&source).await?;
            store.write(move|tx|{
                if enabled(tx)?{
                    tx.execute("INSERT INTO settings_kv VALUES('memory.cursor.'||?1,?2) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json WHERE CAST(value_json AS INTEGER)<CAST(excluded.value_json AS INTEGER)",params![id,last.to_string()])?;
                }
                Ok(())
            }).await?;
            if source.len() < 20 {
                break;
            }
        }
        Ok(())
    }
}
