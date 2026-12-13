//! Attachment budgets. Estimates are UI hints; the SQLite writer is authoritative.
use super::*;
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::Manager;

pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0085_storage",
    logged: &[],
    sql: "ALTER TABLE attachments ADD COLUMN origin TEXT NOT NULL DEFAULT 'upload';
          ALTER TABLE attachments ADD COLUMN disk_bytes INTEGER NOT NULL DEFAULT -1;
          ALTER TABLE attachments ADD COLUMN last_used_at INTEGER NOT NULL DEFAULT 0;
          CREATE INDEX file_usage ON attachments(origin, last_used_at, id);
          CREATE INDEX pending_sizes ON attachments(disk_bytes) WHERE disk_bytes < 0;
          UPDATE attachments AS a
          SET last_used_at = coalesce((SELECT started_at FROM turns WHERE id=a.turn_id),0),
              origin = CASE WHEN EXISTS (
                  SELECT 1 FROM display_messages m, json_each(m.content_json,'$.attachments') f
                  WHERE m.turn_id=a.turn_id AND json_extract(f.value,'$.id')=a.client_id
                    AND json_extract(f.value,'$.camera')=1
              ) THEN 'camera' ELSE 'upload' END
          WHERE kind IN ('desktop_file','pdf');",
};
const GB: i64 = 1_000_000_000;
// As with GB, use decimal MB. A smaller gap rarely fits another study photo.
// Report it as full for both events and snapshots, without charging extra bytes.
const FULL_RESERVE: i64 = 1_000_000;
const WEEK: i64 = 7 * 86_400_000;
const EXPIRY: Duration = Duration::from_secs(600);
const FULL: CommandError = CommandError::Coded {
    code: "storage_full",
    message: "附件空间不足，文字已保存。",
};
const PLAN_EXPIRED: CommandError = CommandError::Coded {
    code: "plan_expired",
    message: "清单已失效，请重新确认。",
};
const CLEAN_FAILED: CommandError = CommandError::Coded {
    code: "clean_failed",
    message: "清理失败，请重新确认。",
};

fn validate(bytes: i64) -> Cmd<i64> {
    [2, 5, 10, 20, 50]
        .contains(&(bytes / GB))
        .then_some(bytes)
        .filter(|n| n % GB == 0)
        .ok_or_else(|| "存储上限无效".into())
}

#[derive(Default, Clone, Copy, Serialize)]
struct Breakdown {
    camera: i64,
    image: i64,
    pdf: i64,
    text: i64,
}

#[derive(Clone, Copy, Serialize)]
pub struct Stats {
    limit: i64,
    used: i64,
    by_kind: Breakdown,
    state: &'static str,
}

impl Stats {
    fn new(limit: i64, by_kind: Breakdown) -> Self {
        let used = by_kind.camera + by_kind.image + by_kind.pdf + by_kind.text;
        let state = if limit.saturating_sub(used) < FULL_RESERVE {
            "full"
        } else if used * 10 >= limit * 9 {
            "near"
        } else {
            "ok"
        };
        Self {
            limit,
            used,
            by_kind,
            state,
        }
    }
    fn allows(self, bytes: i64) -> bool {
        bytes >= 0 && self.used < self.limit && bytes <= self.limit - self.used
    }
}

fn stats(c: &Connection) -> DbResult<Stats> {
    let limit = c
        .query_row(
            "SELECT CAST(value_json AS INTEGER) FROM settings_kv WHERE key='storage.limit'",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(10 * GB);
    let mut q = c.prepare(
        "SELECT CASE WHEN origin='camera' THEN 'camera'
                     WHEN kind='pdf' OR description LIKE '%.pdf' THEN 'pdf'
                     WHEN mime LIKE 'image/%' THEN 'image'
                     ELSE 'text' END AS category, sum(max(0,disk_bytes))
         FROM attachments
         WHERE kind IN ('desktop_file','pdf')
         GROUP BY category",
    )?;
    let mut rows = q.query([])?;
    let mut by = Breakdown::default();
    while let Some(row) = rows.next()? {
        let amount = row.get(1)?;
        match row.get::<_, String>(0)?.as_str() {
            "camera" => by.camera = amount,
            "pdf" => by.pdf = amount,
            "image" => by.image = amount,
            _ => by.text = amount,
        }
    }
    Ok(Stats::new(limit, by))
}

// Count only materialized attachment data. For pages in the shared SQLite
// file charge the UTF-8 index payload, never the database's shared free pages.
pub(super) fn measure(c: &Connection, dir: &Path, id: &str, pdf: bool) -> DbResult<i64> {
    let path = file_path(dir, id)?;
    let size = |p: &Path| match fs::metadata(p) {
        Ok(m) => Ok(m.len() as i64),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e),
    };
    let mut bytes = size(&path)?;
    if pdf {
        bytes += size(&path.with_extension("pdf"))?;
        bytes += c.query_row(
            "SELECT coalesce(sum(length(CAST(text AS BLOB))),0)
             FROM pdf_pages WHERE attachment_id=?",
            [id],
            |r| r.get::<_, i64>(0),
        )?;
    }
    Ok(bytes)
}

pub(super) async fn backfill(db: &HistoryDb) -> Cmd<()> {
    db.storage
        .ready
        .get_or_try_init(|| async {
            loop {
                let dir = db.files.clone();
                let batch = db
                    .read(move |c| {
                        let mut stmt = c.prepare(
                            "SELECT id,kind='pdf' FROM attachments
                     WHERE disk_bytes<0 AND kind IN ('desktop_file','pdf') LIMIT 128",
                        )?;
                        let mut rows = stmt.query([])?;
                        let mut sizes = Vec::new();
                        while let Some(r) = rows.next()? {
                            let id: String = r.get(0)?;
                            let bytes = measure(c, &dir, &id, r.get(1)?)?;
                            sizes.push((id, bytes));
                        }
                        Ok(sizes)
                    })
                    .await?;
                if batch.is_empty() {
                    break;
                }
                db.store
                    .write(move |tx| {
                        let mut stmt = tx.prepare(
                            "UPDATE attachments SET disk_bytes=? WHERE id=? AND disk_bytes<0",
                        )?;
                        for (id, bytes) in batch {
                            stmt.execute(params![bytes, id])?;
                        }
                        Ok(())
                    })
                    .await
                    .map_err(|_| STORAGE_ERROR.to_string())?;
            }
            Ok::<(), String>(())
        })
        .await
        .map(|_| ())
}

#[derive(Default)]
pub(super) struct Tracker {
    ready: tokio::sync::OnceCell<()>,
    state: Mutex<StateData>,
}
#[derive(Default)]
struct StateData {
    live: Option<Live>,
    asking: HashMap<String, usize>,
    last: Option<&'static str>,
    warned: bool,
    proposals: HashMap<String, Proposal>,
}
struct Live {
    chat: String,
    save: bool,
}
impl StateData {
    fn busy(&self, chat: &str) -> bool {
        self.live.as_ref().is_some_and(|v| v.chat == chat) || self.asking.contains_key(chat)
    }
    fn event(&mut self, s: Stats) -> Option<Value> {
        if self.live.is_some() {
            return None;
        }
        if s.used * 100 < s.limit * 85 {
            self.warned = false;
        }
        if self.last == Some(s.state) {
            return None;
        }
        let initial = self.last.replace(s.state).is_none();
        if s.state == "near" && self.warned {
            return None;
        }
        if s.state != "ok" {
            self.warned = true;
        }
        if initial && s.state == "ok" {
            return None;
        }
        Some(json!({"state":s.state,"limit":s.limit,"used":s.used}))
    }
}

impl HistoryDb {
    async fn totals(&self) -> Cmd<Stats> {
        backfill(self).await?;
        self.read(stats).await
    }
    pub(super) async fn report_space(&self, app: &tauri::AppHandle) {
        if let Ok(s) = self.totals().await {
            let event = self.storage.state.lock().unwrap().event(s);
            if let Some(data) = event {
                let _ = app.emit("storage_state", data);
            }
        }
    }
}

pub async fn startup(app: tauri::AppHandle) {
    if let Ok(db) = app.state::<Database>().db().await {
        db.report_space(&app).await
    }
}

pub struct Asking {
    tracker: Arc<Tracker>,
    chat: String,
}
impl Drop for Asking {
    fn drop(&mut self) {
        let mut state = self.tracker.state.lock().unwrap();
        if let Some(n) = state.asking.get_mut(&self.chat) {
            *n -= 1;
            if *n == 0 {
                state.asking.remove(&self.chat);
            }
        }
    }
}
impl Database {
    pub async fn asking(&self, chat: &str) -> Cmd<Asking> {
        let db = self.db().await?;
        let tracker = db.storage;
        let chat = chat.to_owned();
        // Register on the same queue as cleanup, before reading any history.
        db.store
            .write(move |_| {
                *tracker
                    .state
                    .lock()
                    .unwrap()
                    .asking
                    .entry(chat.clone())
                    .or_default() += 1;
                Ok(Asking { tracker, chat })
            })
            .await
            .map_err(|_| STORAGE_ERROR.into())
    }

    pub async fn begin_live(&self, chat: String) -> Cmd<bool> {
        let db = self.db().await?;
        backfill(&db).await?;
        let tracker = db.storage.clone();
        db.store
            .write(move |tx| {
                let save = stats(tx)?.state != "full";
                tracker.state.lock().unwrap().live = Some(Live { chat, save });
                Ok(save)
            })
            .await
            .map_err(|_| STORAGE_ERROR.into())
    }
    pub async fn end_live(&self, app: &tauri::AppHandle) {
        if let Ok(db) = self.db().await {
            db.storage.state.lock().unwrap().live = None;
            db.report_space(app).await;
        }
    }
}

pub(super) async fn touch(store: &Store, id: String) -> DbResult<()> {
    store
        .write(move |tx| {
            tx.execute(
                "UPDATE attachments SET last_used_at=max(last_used_at+1,?) WHERE id=?",
                params![now_ms(), id],
            )?;
            Ok(())
        })
        .await
}

pub(super) async fn used_by(
    store: &Store,
    chat: String,
    key: Option<String>,
    seq: Option<i64>,
) -> DbResult<()> {
    store
        .write(move |tx| {
            tx.execute(
                "UPDATE attachments SET last_used_at=max(last_used_at+1,?1)
             WHERE turn_id IN (
                 SELECT t.id FROM turns t JOIN conversations c ON c.id=t.conversation_id
                 WHERE c.client_id=?2 AND (?3 IS NULL OR t.seq=?3)
             ) AND (?4 IS NULL OR client_id=?4)",
                params![now_ms(), chat, seq, key],
            )?;
            Ok(())
        })
        .await
}

#[tauri::command]
pub async fn storage_stats(db: State<'_, Database>) -> Cmd<Stats> {
    db.db().await?.totals().await
}

#[tauri::command]
pub async fn storage_check(db: State<'_, Database>, bytes: i64) -> Cmd<Value> {
    let s = storage_stats(db).await?;
    Ok(json!({"ok":s.allows(bytes),"used":s.used,"limit":s.limit}))
}

#[tauri::command]
pub async fn set_storage_limit(
    db: State<'_, Database>,
    app: tauri::AppHandle,
    bytes: i64,
) -> Cmd<()> {
    validate(bytes)?;
    let data = db.db().await?;
    data.store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO settings_kv VALUES('storage.limit',?)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                [bytes.to_string()],
            )?;
            Ok(())
        })
        .await
        .map_err(|_| STORAGE_ERROR)?;
    data.report_space(&app).await;
    Ok(())
}

struct Candidate {
    id: String,
    used: i64,
    size: i64,
}
struct Proposal {
    created: Instant,
    files: Vec<Candidate>,
}

#[derive(Default, Serialize)]
struct Group {
    reason: &'static str,
    count: usize,
    bytes: i64,
}
fn plan(c: &Connection, tracker: &Tracker, limit: Option<i64>, now: i64) -> DbResult<Value> {
    let s = stats(c)?;
    let target = limit.unwrap_or(s.limit) * 8 / 10;
    let mut files = vec![];
    let mut remaining = s.used;
    let mut groups = vec![];
    let mut state = tracker.state.lock().unwrap();
    for (origin, reason) in [("camera", "camera"), ("upload", "unused")] {
        let mut group = Group {
            reason,
            ..Default::default()
        };
        let mut stmt = c.prepare(
            "SELECT a.id,a.last_used_at,a.disk_bytes,c.client_id
             FROM attachments a JOIN turns t ON t.id=a.turn_id
             JOIN conversations c ON c.id=t.conversation_id
             WHERE a.origin=?1 AND a.kind IN ('desktop_file','pdf')
               AND (?1='camera' OR a.last_used_at<=?2)
             ORDER BY CASE WHEN ?1='camera' THEN t.started_at ELSE a.last_used_at END, a.id",
        )?;
        let mut rows = stmt.query(params![origin, now - WEEK])?;
        while remaining > target {
            let Some(r) = rows.next()? else { break };
            if state.busy(&r.get::<_, String>(3)?) {
                continue;
            }
            let size: i64 = r.get(2)?;
            if size <= 0 {
                continue;
            }
            remaining -= size;
            group.count += 1;
            group.bytes += size;
            files.push(Candidate {
                id: r.get(0)?,
                used: r.get(1)?,
                size,
            });
        }
        if group.count > 0 {
            groups.push(group);
        }
        if remaining <= target {
            break;
        }
    }
    let token = new_id();
    state.proposals.retain(|_, p| p.created.elapsed() < EXPIRY);
    state.proposals.insert(
        token.clone(),
        Proposal {
            created: Instant::now(),
            files,
        },
    );
    Ok(json!({"token":token,"groups":groups,"remaining":remaining,
        "bytes":s.used-remaining,"enough":remaining<=target}))
}

#[tauri::command]
pub async fn storage_plan(db: State<'_, Database>, limit: Option<i64>) -> Cmd<Value> {
    let limit = limit.map(validate).transpose()?;
    let db = db.db().await?;
    backfill(&db).await?;
    let tracker = db.storage.clone();
    db.read(move |c| plan(c, &tracker, limit, now_ms())).await
}

type Removed = Vec<(String, String)>;

async fn cleaned(data: &HistoryDb, window: &WebviewWindow, rows: Removed) -> Cmd<()> {
    let mut changed = HashSet::new();
    for (chat, key) in rows {
        changed.insert(chat);
        if let Ok(path) = file_path(data.staging.path(), &key) {
            for ext in ["pdf", "idx"] {
                let _ = fs::remove_file(path.with_extension(ext));
            }
        }
    }
    data.clean().await.map_err(|_| STORAGE_ERROR)?;
    for chat in changed {
        notify(window, &chat, "save");
    }
    data.report_space(window.app_handle()).await;
    Ok(())
}
pub(super) async fn delete(data: HistoryDb, window: WebviewWindow, ids: Vec<String>) -> Cmd<()> {
    let tracker = data.storage.clone();
    let rows = data
        .store
        .write(move |tx| {
            let mut active = tx.prepare(
                "SELECT DISTINCT c.client_id
             FROM attachments a
             JOIN turns t ON t.id=a.turn_id
             JOIN conversations c ON c.id=t.conversation_id
             WHERE a.id IN (SELECT value FROM json_each(?))",
            )?;
            let chats = active.query_map([json!(ids).to_string()], |r| r.get::<_, String>(0))?;
            for chat in chats {
                if tracker.state.lock().unwrap().busy(&chat?) {
                    return Ok(None);
                }
            }
            removal::remove_many(tx, &ids).map(Some)
        })
        .await
        .map_err(|_| "附件不存在或无法删除")?
        .ok_or("请等本轮回答或实时学习结束后再删除附件。")?;
    cleaned(&data, &window, rows).await
}

/// None if the list is unknown, already used or too old.
fn consume(
    tx: &Transaction<'_>,
    tracker: &Tracker,
    token: String,
) -> DbResult<Option<(Removed, i64)>> {
    let mut state = tracker.state.lock().unwrap();
    let Some(proposal) = state
        .proposals
        .remove(&token)
        .filter(|p| p.created.elapsed() < EXPIRY)
    else {
        return Ok(None);
    };
    let mut ids = vec![];
    let mut bytes = 0;
    {
        let mut lookup = tx.prepare(
            "SELECT c.client_id FROM attachments a
             JOIN turns t ON t.id=a.turn_id
             JOIN conversations c ON c.id=t.conversation_id
             WHERE a.id=? AND a.last_used_at=? AND a.disk_bytes=?",
        )?;
        for row in proposal.files {
            let chat = lookup
                .query_row(params![row.id, row.used, row.size], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?;
            if chat.is_some_and(|id| !state.busy(&id)) {
                ids.push(row.id);
                bytes += row.size;
            }
        }
    }
    drop(state);
    Ok(Some((removal::remove_many(tx, &ids)?, bytes)))
}

async fn confirmed(data: &HistoryDb, token: String) -> Result<(Removed, i64), CommandError> {
    let tracker = data.storage.clone();
    data.store
        .write(move |tx| consume(tx, &tracker, token))
        .await
        .map_err(|_| CLEAN_FAILED)?
        .ok_or(PLAN_EXPIRED)
}

#[tauri::command]
pub async fn storage_clean(
    db: State<'_, Database>,
    window: WebviewWindow,
    token: String,
) -> Result<Value, CommandError> {
    let data = db.db().await?;
    let (rows, bytes) = confirmed(&data, token).await?;
    let count = rows.len();
    cleaned(&data, &window, rows).await?;
    Ok(json!({"count":count,"bytes":bytes}))
}

#[derive(Clone, Copy)]
enum Camera {
    Regular,
    Allow,
    Skip,
}
impl Tracker {
    fn camera(&self, chat: &str) -> Camera {
        let state = self.state.lock().unwrap();
        match state.live.as_ref().filter(|v| v.chat == chat) {
            Some(v) if v.save => Camera::Allow,
            Some(_) => Camera::Skip,
            None => Camera::Regular,
        }
    }
}

fn without(data: &mut Save, skipped: &HashSet<String>) {
    data.files.retain(|f| !skipped.contains(&f.id));
    for change in &mut data.changes {
        if let Some(files) = change.message["attachments"].as_array_mut() {
            files.retain(|f| !f["id"].as_str().is_some_and(|id| skipped.contains(id)));
        }
    }
}

fn write(
    tx: &Transaction<'_>,
    dir: &Path,
    staging: &Path,
    project: &str,
    data: Save,
) -> DbResult<()> {
    let keys = data.files.iter().map(|f| f.id.clone()).collect::<Vec<_>>();
    let chat = data.id.clone();
    write_chat(tx, project, dir, data)?;
    documents::install(tx, staging, dir, &chat, &keys)
}

// The write is tentative until the exact bytes (including any PDF index) are known.
// On refusal retry only the text and any in-session camera material, in this transaction.
pub(super) fn save(
    tx: &Transaction<'_>,
    dir: &Path,
    staging: &Path,
    tracker: &Tracker,
    mut data: Save,
) -> DbResult<bool> {
    let project = default_project(tx)?;
    if data.files.is_empty() {
        write_chat(tx, &project, dir, data)?;
        return Ok(false);
    }
    let mode = tracker.camera(&data.id);
    let mut skip = HashSet::new();
    let mut limited = HashSet::new();
    let mut refs = HashSet::new();
    let mut saved = HashSet::new();
    let mut existing = tx.prepare(
        "SELECT EXISTS(
             SELECT 1 FROM attachments a
             JOIN turns t ON t.id=a.turn_id
             JOIN conversations c ON c.id=t.conversation_id
             WHERE c.client_id=? AND t.client_id=? AND a.client_id=?
         )",
    )?;
    for change in &data.changes {
        for r in change.message["attachments"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(id) = r["id"].as_str() else { continue };
            if existing.query_row(params![data.id, change.anchor, id], |r| r.get::<_, bool>(0))? {
                saved.insert(id.to_owned());
            }
            if r["camera"] == true {
                refs.insert(id.to_owned());
            }
        }
    }
    for f in &mut data.files {
        if saved.contains(&f.id) {
            continue;
        }
        f.camera |= refs.contains(&f.id);
        if f.camera && matches!(mode, Camera::Skip) {
            skip.insert(f.id.clone());
        } else if !(f.camera && matches!(mode, Camera::Allow)) {
            limited.insert(f.id.clone());
        }
    }
    without(&mut data, &skip);
    if limited.is_empty() {
        write(tx, dir, staging, &project, data)?;
        return Ok(false);
    }
    let before = stats(tx)?;
    let mut fallback = Save {
        id: data.id.clone(),
        project_id: data.project_id.clone(),
        title: data.title.clone(),
        live: data.live,
        create: data.create,
        named: data.named,
        updated: data.updated,
        changes: data.changes.clone(),
        files: data
            .files
            .iter()
            .filter(|f| !limited.contains(&f.id))
            .cloned()
            .collect(),
    };
    without(&mut fallback, &limited);
    tx.execute_batch("SAVEPOINT attachment_budget")?;
    write(tx, dir, staging, &project, data)?;
    let after = stats(tx)?;
    if after.used > before.limit && after.used > before.used {
        tx.execute_batch("ROLLBACK TO attachment_budget; RELEASE attachment_budget")?;
        write(tx, dir, staging, &project, fallback)?;
        return Ok(true);
    }
    tx.execute_batch("RELEASE attachment_budget")?;
    Ok(false)
}

pub(super) async fn save_result(db: &HistoryDb, data: Save) -> Result<(), CommandError> {
    let rejected = db.save(data).await.map_err(|_| STORAGE_ERROR)?;
    if rejected {
        Err(FULL)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;
