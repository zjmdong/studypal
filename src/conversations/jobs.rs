//! Closing, switching and idle expiry all claim the same pending conversation.
//! Keep its original provider even if the next chat selects a different model.
use super::*;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use studypal_harness::{
    llm::ByokProvider,
    modules::memory::write::{enabled, Source, Writer},
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

const IDLE: Duration = Duration::from_secs(30 * 60);
const EXIT_BUDGET: Duration = Duration::from_secs(3);

#[derive(Clone)]
struct Job {
    turn: turn::Active,
    provider: ByokProvider,
    model: String,
    flash: bool,
    notify: crate::tutor_turn::Notify,
    recorder: Option<Arc<studypal_harness::agent::devlog::Recorder>>,
    turn_id: String,
}

#[async_trait::async_trait]
impl studypal_harness::modules::memory::write::Accounting for Job {
    async fn record(&self, receipt: studypal_harness::agent::compact::Receipt) {
        stats::charge(&self.turn, "memory", self.flash, receipt, &self.notify).await;
        if let Some(rec) = &self.recorder {
            rec.background_usage(&self.turn_id, "memory", receipt.usage);
        }
    }
}

struct Slot<T> {
    job: Option<T>,
    active: usize,
    finish: bool,
    timer: CancellationToken,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            job: None,
            active: 0,
            finish: false,
            timer: CancellationToken::new(),
        }
    }
}

enum Action<T> {
    None,
    Wait(CancellationToken),
    Finish(T),
}

impl<T> Slot<T> {
    fn begin(&mut self) {
        self.timer.cancel();
        self.active += 1;
    }

    fn next(&mut self) -> Action<T> {
        if self.active > 0 {
            return Action::None;
        }
        self.timer.cancel();
        if self.finish {
            return self.job.take().map_or(Action::None, Action::Finish);
        }
        if self.job.is_none() {
            return Action::None;
        }
        self.timer = CancellationToken::new();
        Action::Wait(self.timer.clone())
    }

    fn close(&mut self) -> Option<T> {
        self.timer.cancel();
        self.job.take()
    }
}

#[derive(Default)]
struct Pending {
    chats: HashMap<String, Slot<Job>>,
    closing: bool,
}
static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Mutex::default);
static WRITER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static RUNNING: LazyLock<watch::Sender<usize>> = LazyLock::new(|| watch::channel(0).0);
static CANCEL: LazyLock<CancellationToken> = LazyLock::new(CancellationToken::new);

pub struct Activity {
    chat: String,
}

/// Also covers a cancelled question: an old timer cannot fire in the middle of it.
pub fn activity(chat: &str) -> Activity {
    let mut state = PENDING.lock().unwrap_or_else(|p| p.into_inner());
    if !state.closing {
        state.chats.entry(chat.to_owned()).or_default().begin();
    }
    Activity {
        chat: chat.to_owned(),
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        update(&self.chat, |slot| {
            slot.active = slot.active.saturating_sub(1)
        });
    }
}

pub fn completed(
    turn: &turn::Active,
    provider: &ByokProvider,
    model: &str,
    flash: bool,
    notify: crate::tutor_turn::Notify,
    recorder: Option<Arc<studypal_harness::agent::devlog::Recorder>>,
    turn_id: String,
) {
    let job = Job {
        turn: turn.clone(),
        provider: provider.clone(),
        model: model.to_string(),
        flash,
        notify,
        recorder,
        turn_id,
    };
    let mut state = PENDING.lock().unwrap_or_else(|p| p.into_inner());
    if state.closing {
        return;
    }
    let slot = state.chats.entry(turn.chat.clone()).or_default();
    slot.job = Some(job.clone());
    schedule(job, false);
    dispatch(&mut state, &turn.chat);
}

#[tauri::command]
pub fn memory_finish(id: String) {
    update(&id, |slot| slot.finish = true);
}

fn update(chat: &str, change: impl FnOnce(&mut Slot<Job>)) {
    let mut state = PENDING.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(slot) = state.chats.get_mut(chat) {
        change(slot);
        dispatch(&mut state, chat);
    }
}

// Claim while holding the registry lock, before spawning any asynchronous work.
fn dispatch(state: &mut Pending, chat: &str) {
    let Some(slot) = state.chats.get_mut(chat) else {
        return;
    };
    match slot.next() {
        Action::None if slot.active > 0 => return,
        Action::None => (),
        Action::Finish(job) => schedule(job, true),
        Action::Wait(timer) => {
            let chat = chat.to_owned();
            tauri::async_runtime::spawn(async move {
                if idle(&timer, IDLE).await {
                    let mut state = PENDING.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(job) = claim(&mut state.chats, &chat, &timer) {
                        schedule(job, true);
                    }
                }
            });
            return;
        }
    }
    state.chats.remove(chat);
}

async fn idle(timer: &CancellationToken, delay: Duration) -> bool {
    tokio::select! {
        biased;
        _ = timer.cancelled() => false,
        _ = tokio::time::sleep(delay) => true,
    }
}

// A question or explicit finish may have won the lock after the sleep expired.
fn claim<T>(
    chats: &mut HashMap<String, Slot<T>>,
    chat: &str,
    timer: &CancellationToken,
) -> Option<T> {
    if timer.is_cancelled() {
        return None;
    }
    chats.remove(chat)?.close()
}

struct Worker;
impl Drop for Worker {
    fn drop(&mut self) {
        RUNNING.send_modify(|n| *n -= 1);
    }
}

fn schedule(job: Job, end: bool) {
    RUNNING.send_modify(|n| *n += 1);
    let worker = Worker;
    tauri::async_runtime::spawn(async move {
        let _worker = worker;
        let _guard = WRITER.lock().await;
        if CANCEL.is_cancelled() {
            return;
        }
        let handle = tokio::runtime::Handle::current();
        let result = tokio::task::spawn_blocking(move || handle.block_on(job.run(end))).await;
        if !matches!(result, Ok(Ok(()))) && !CANCEL.is_cancelled() {
            crate::diag!("memory", "deferred memory update");
        }
    });
}

/// Leave room for a final episode without waiting for a full provider timeout.
pub async fn shutdown() {
    {
        let mut state = PENDING.lock().unwrap_or_else(|p| p.into_inner());
        state.closing = true;
        for (_, mut slot) in state.chats.drain() {
            if let Some(job) = slot.close() {
                schedule(job, true);
            }
        }
    }
    let mut running = RUNNING.subscribe();
    let idle = running.wait_for(|count| *count == 0);
    if tokio::time::timeout(EXIT_BUDGET, idle).await.is_err() {
        CANCEL.cancel();
    }
}

#[derive(Default)]
struct Batch {
    id: String,
    project: String,
    last: i64,
    turns: Vec<Source>,
}

fn pending(c: &Connection, chat: &str) -> DbResult<Batch> {
    if !enabled(c)? {
        return Ok(Batch::default());
    }
    let Some(mut batch) = c
        .query_row(
            "SELECT id, project_id FROM conversations WHERE client_id = ? AND deleted = 0",
            [chat],
            |r| {
                Ok(Batch {
                    id: r.get(0)?,
                    project: r.get(1)?,
                    ..Default::default()
                })
            },
        )
        .optional()?
    else {
        return Ok(Batch::default());
    };
    let mut q = c.prepare(
        "SELECT t.seq, t.id, json_extract(m.content_json, '$.text')
         FROM turns t
         JOIN model_messages m ON m.turn_id = t.id AND m.role = 'user' AND m.seq = 0
         WHERE t.conversation_id = ?1 AND t.status = 'ok'
           AND t.seq > coalesce((
               SELECT CAST(value_json AS INTEGER) FROM settings_kv
               WHERE key = 'memory.cursor.' || ?1
           ), 0)
         ORDER BY t.seq LIMIT 20",
    )?;
    let mut rows = q.query([&batch.id])?;
    while let Some(row) = rows.next()? {
        batch.last = row.get(0)?;
        batch.turns.push(Source {
            id: row.get(1)?,
            text: row.get::<_, String>(2)?.chars().take(4000).collect(),
        });
    }
    Ok(batch)
}

impl Job {
    fn writer<'a>(&'a self, project: &'a str) -> Writer<'a> {
        Writer {
            accounting: Some(self),
            provider: &self.provider,
            model: &self.model,
            store: &self.turn.store,
            index: &self.turn.vectors,
            project,
            encoder: crate::embedding::current(),
            cancel: &CANCEL,
        }
    }

    async fn run(self, end: bool) -> anyhow::Result<()> {
        let store = &self.turn.store;
        if end {
            let batch = store.read(|c| pending(c, &self.turn.chat))?;
            if !batch.id.is_empty() {
                let writer = self.writer(&batch.project);
                while !CANCEL.is_cancelled() {
                    match writer.episode(&batch.id).await {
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
        while !CANCEL.is_cancelled() {
            let batch = store.read(|c| pending(c, &self.turn.chat))?;
            if batch.turns.is_empty() || (!end && batch.turns.len() < 20) {
                break;
            }
            self.writer(&batch.project).extract(&batch.turns).await?;
            if CANCEL.is_cancelled() {
                break;
            }
            let (id, last) = (batch.id, batch.last);
            store
                .write(move |tx| {
                    if enabled(tx)? {
                        tx.execute(
                            "INSERT INTO settings_kv VALUES('memory.cursor.' || ?1, ?2)
                         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json
                         WHERE CAST(value_json AS INTEGER) < CAST(excluded.value_json AS INTEGER)",
                            params![id, last.to_string()],
                        )?;
                    }
                    Ok(())
                })
                .await?;
            if batch.turns.len() < 20 {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn idle_expiry_cannot_finish_a_reopened_chat_or_run_twice() {
        let mut chats = HashMap::new();
        let mut slot = Slot {
            job: Some(1),
            ..Default::default()
        };
        let Action::Wait(old) = slot.next() else {
            panic!()
        };
        assert!(idle(&old, Duration::ZERO).await);
        slot.begin();
        slot.active -= 1;
        slot.job = Some(2);
        let Action::Wait(current) = slot.next() else {
            panic!()
        };
        chats.insert("c".to_owned(), slot);
        assert!(!idle(&old, IDLE).await);
        assert_eq!(claim(&mut chats, "c", &old), None);
        assert!(idle(&current, Duration::ZERO).await);
        assert_eq!(claim(&mut chats, "c", &current), Some(2));
        assert_eq!(claim(&mut chats, "c", &current), None);
        assert!(chats.is_empty());
    }

    #[test]
    fn idle_resets_on_new_activity_and_switch_claims_the_latest_once() {
        let mut slot = Slot {
            job: Some("first"),
            ..Default::default()
        };
        let Action::Wait(old) = slot.next() else {
            panic!()
        };
        assert_eq!(IDLE.as_secs(), 1800);
        slot.begin();
        assert!(old.is_cancelled());
        slot.begin();
        slot.finish = true;
        assert!(matches!(slot.next(), Action::None));
        slot.active -= 1;
        assert!(matches!(slot.next(), Action::None));
        slot.job = Some("last");
        slot.active -= 1;
        assert!(matches!(slot.next(), Action::Finish("last")));
        assert!(matches!(slot.next(), Action::None));
        assert_eq!(slot.close(), None);
    }

    #[test]
    fn cancelled_turn_rearms_and_shutdown_cancels_the_timer() {
        let mut slot = Slot::<u32>::default();
        assert!(matches!(slot.next(), Action::None));
        slot.job = Some(4);
        let Action::Wait(first) = slot.next() else {
            panic!()
        };
        slot.begin();
        slot.active -= 1;
        let Action::Wait(second) = slot.next() else {
            panic!()
        };
        assert!(first.is_cancelled());
        assert!(!second.is_cancelled());
        assert_eq!(slot.close(), Some(4));
        assert!(second.is_cancelled());
        assert_eq!(slot.close(), None);
    }
}
