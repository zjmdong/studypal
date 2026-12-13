//! The desktop conversation store. The browser keeps its public ids (including older
//! non-UUID ids); SQLite rows and all filesystem names use locally generated UUIDv7s.
use futures_util::{
    future::{BoxFuture, Shared},
    FutureExt,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use studypal_harness::modules;
use studypal_harness::registry::module::{module_migrations, Module, ModuleRegistry};
use studypal_harness::store::{
    new_id, now_ms, Migration, Result as DbResult, Store, StoreError, CORE_MIGRATIONS,
};
use tauri::{Emitter, Manager, State, WebviewWindow};
use tempfile::TempDir;

const MIGRATION: Migration = Migration {
    id: "desktop/0001_history_ids",
    logged: &[],
    sql: "
    ALTER TABLE conversations ADD COLUMN client_id TEXT;
    ALTER TABLE conversations ADD COLUMN named INTEGER NOT NULL DEFAULT 0;
    CREATE UNIQUE INDEX conversations_client_id ON conversations(client_id);
    ALTER TABLE turns ADD COLUMN client_id TEXT;
    CREATE UNIQUE INDEX turns_client_id ON turns(conversation_id,client_id);
    ALTER TABLE display_messages ADD COLUMN client_id TEXT;
    CREATE UNIQUE INDEX display_client_id ON display_messages(turn_id,client_id);
    ALTER TABLE attachments ADD COLUMN client_id TEXT;
    CREATE UNIQUE INDEX attachment_client_id ON attachments(turn_id,client_id);",
};

pub mod board;
pub mod compact;
mod context;
pub mod documents;
pub mod files;
pub mod jobs;
mod legacy;
pub mod memory_stats;
pub mod projects;
#[cfg(test)]
mod quota_tests;
pub mod recall;
mod removal;
pub mod stats;
pub mod steps;
pub mod storage;
pub mod turn;
pub struct Database {
    opening: Shared<BoxFuture<'static, Cmd<HistoryDb>>>,
}

#[derive(Clone)]
struct HistoryDb {
    storage: Arc<storage::Tracker>,
    projection: Arc<memory_stats::Cache>,
    vectors: modules::memory::vectors::Index,
    store: Store,
    files: PathBuf,
    staging: Arc<TempDir>,
    /// The modules (H-11) on the same database: their tables are made with the rest, and
    /// their tools and settings use this same `Store`.
    #[allow(dead_code)] // Read by modules' settings and events, which come later.
    modules: Arc<ModuleRegistry>,
}

/// Why the database could not be opened.
#[derive(Debug)]
enum OpenError {
    /// The database itself, as before: the page says it is unavailable.
    Store,
    /// A module could not be registered: a bug in a module, never the student's data.
    Modules(anyhow::Error),
}

impl From<StoreError> for OpenError {
    fn from(_: StoreError) -> Self {
        Self::Store
    }
}

impl From<std::io::Error> for OpenError {
    fn from(_: std::io::Error) -> Self {
        Self::Store
    }
}

impl OpenError {
    /// What the page shows. A module failing to register says so, with the reason.
    fn message(&self) -> String {
        match self {
            Self::Store => UNAVAILABLE.to_string(),
            Self::Modules(error) => format!("功能模块登记失败：{error:#}"),
        }
    }
}

const UNAVAILABLE: &str = "无法打开对话数据库，本次对话仍可查看。";
const STORAGE_ERROR: &str = "对话存储失败，请重试。";
type Cmd<T> = Result<T, String>;

/// An error the page acts on. It compares `code`, which never changes, and words the
/// message itself. `message` is for logs and may be reworded. Errors that are only shown
/// stay plain strings.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum CommandError {
    Coded {
        code: &'static str,
        message: &'static str,
    },
    Text(String),
}

impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::Text(message)
    }
}

impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self::Text(message.into())
    }
}

impl Database {
    pub fn open(path: tauri::Result<PathBuf>) -> Self {
        let path = crate::test_mode::data_dir().map_or(path, Ok);
        let opening = tauri::async_runtime::spawn_blocking(move || {
            let path = path.map_err(|_| UNAVAILABLE.to_string())?;
            let db = HistoryDb::open(&path).map_err(|error| {
                if let OpenError::Modules(reason) = &error {
                    crate::diag!("modules", "modules registration failed: {reason:#}");
                }
                error.message()
            })?;
            Ok(db)
        });
        Self {
            opening: async move { opening.await.map_err(|_| UNAVAILABLE.to_string())? }
                .boxed()
                .shared(),
        }
    }
    pub async fn refresh(&self, model: Arc<crate::embedding::LocalModel>) -> Cmd<()> {
        self.db().await?.refresh(model);
        Ok(())
    }

    async fn db(&self) -> Cmd<HistoryDb> {
        self.opening.clone().await
    }
}

fn invalid() -> StoreError {
    std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid conversation data").into()
}

fn valid_message(m: &Value) -> bool {
    matches!(m["role"].as_str(), Some("user" | "assistant" | "event")) && m["text"].is_string()
}

fn default_project(tx: &Transaction<'_>) -> DbResult<String> {
    let id: Option<String> = tx
        .query_row(
            "SELECT value_json FROM settings_kv WHERE key='desktop.default_project'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        return serde_json::from_str(&id).map_err(|_| invalid());
    }
    let id = new_id();
    tx.execute(
        "INSERT INTO projects(id,name,created_at,updated_at) VALUES(?1,'默认项目',?2,?2)",
        params![id, now_ms()],
    )?;
    tx.execute(
        "INSERT INTO settings_kv VALUES('desktop.default_project',?1)",
        [Value::String(id.clone()).to_string()],
    )?;
    Ok(id)
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct FileData {
    id: String,
    name: String,
    text: String,
    images: Vec<String>,
    #[serde(default)]
    camera: bool,
    /// A PDF that is indexed but not sent yet. Told to the page, never read back or stored.
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    pending_pdf: bool,
    /// Which page of a PDF `images` shows. Told to the page, never read back or stored.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    preview: Option<PagePreview>,
}

#[derive(Clone, Serialize)]
struct PagePreview {
    page: u32,
    total: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Staged {
    chat: String,
    id: String,
    token: String,
}

#[derive(Clone, Deserialize)]
pub struct Change {
    id: String,
    anchor: String,
    message: Value,
}

#[derive(Deserialize)]
pub struct Save {
    #[serde(default, alias = "projectId")]
    project_id: Option<String>,
    id: String,
    title: String,
    updated: i64,
    #[serde(default)]
    named: bool,
    #[serde(default)]
    live: bool,
    create: bool,
    changes: Vec<Change>,
    #[serde(default)]
    files: Vec<FileData>,
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    project_id: String,
    id: String,
    title: String,
    updated: i64,
    named: bool,
    #[serde(rename = "hasUser")]
    has_user: bool,
}

#[derive(Serialize)]
pub struct Row {
    id: String,
    anchor: String,
    message: Value,
}

#[derive(Serialize, Default)]
pub struct Imported {
    skipped: usize,
    imported: usize,
}

fn file_path(dir: &Path, token: &str) -> DbResult<PathBuf> {
    let id = uuid::Uuid::parse_str(token).map_err(|_| invalid())?;
    Ok(dir.join(format!("history-{id}.json")))
}

// The managed files contain the original materialized attachment object, including
// every PDF page's exact data URL. SQLite stores just its path and metadata.
fn save_file(tx: &Transaction<'_>, dir: &Path, turn: &str, file: &FileData) -> DbResult<()> {
    if tx.execute(
        "UPDATE attachments SET last_used_at=max(last_used_at+1,?)
         WHERE turn_id=? AND client_id=?",
        params![now_ms(), turn, file.id],
    )? != 0
    {
        return Ok(());
    }
    let id = new_id();
    let path = file_path(dir, &id)?;
    let mut output = std::io::BufWriter::new(fs::File::create_new(&path)?);
    serde_json::to_writer(&mut output, file).map_err(std::io::Error::other)?;
    use std::io::Write;
    output.flush()?;
    output.get_ref().sync_all()?;
    let mime = file
        .images
        .first()
        .and_then(|s| s.strip_prefix("data:"))
        .and_then(|s| s.split_once(';'))
        .map(|(m, _)| m)
        .unwrap_or("text/plain");
    let bytes = output.get_ref().metadata()?.len() as i64;
    let origin = if file.camera { "camera" } else { "upload" };
    tx.execute(
        "INSERT INTO attachments(
             id,turn_id,kind,mime,path,description,client_id,origin,disk_bytes,last_used_at
         )
         SELECT ?1,id,'desktop_file',?3,?4,?5,?6,?7,?8,started_at
         FROM turns WHERE id=?2",
        params![
            id,
            turn,
            mime,
            path.file_name().unwrap().to_str(),
            file.name,
            file.id,
            origin,
            bytes
        ],
    )?;
    Ok(())
}

// Run with the SQLite write lock, including at startup. A crash between creating
// a file and committing its row, or between deleting a row and unlinking the file,
// therefore leaves only recoverable, unreferenced files.
fn sweep(tx: &Transaction<'_>, dir: &Path) -> DbResult<()> {
    // Reserve the writer across processes before enumerating files.
    tx.execute("DELETE FROM attachments WHERE 0", [])?;
    let mut q = tx.prepare(
        "SELECT path FROM attachments WHERE kind IN ('desktop_file','pdf')
        UNION ALL SELECT 'history-'||id||'.pdf' FROM attachments WHERE kind='pdf'",
    )?;
    let keep = q
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        files::reap_preview(&entry, name);
        if name
            .strip_prefix("history-")
            .and_then(|s| s.strip_suffix(".json").or_else(|| s.strip_suffix(".pdf")))
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .is_some()
            && !keep.contains(name)
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

impl HistoryDb {
    fn open(dir: &Path) -> Result<Self, OpenError> {
        Self::open_modules(dir, modules::all(), &HashMap::new())
    }

    /// Opens the database with the core, conversation and modules' tables, and registers
    /// the modules on the same `Store`; both steps take the same modules and switches.
    fn open_modules(
        dir: &Path,
        modules: Vec<Module>,
        overrides: &HashMap<String, bool>,
    ) -> Result<Self, OpenError> {
        let mut migrations = CORE_MIGRATIONS.to_vec();
        migrations.push(MIGRATION);
        migrations.push(context::MIGRATION);
        migrations.push(turn::MIGRATION);
        migrations.push(stats::MIGRATION);
        migrations.push(documents::MIGRATION);
        migrations.push(compact::MIGRATION);
        migrations.push(steps::MIGRATION);
        migrations.push(storage::MIGRATION);
        migrations.push(removal::MIGRATION);
        migrations.push(compact::NOTICE_MIGRATION);
        migrations.push(stats::BACKGROUND);
        migrations.push(legacy::MIGRATION);
        migrations.push(legacy::TAIL_MIGRATION);
        migrations.extend(module_migrations(&modules, overrides).map_err(OpenError::Modules)?);
        let store = Store::open_with(dir.join("studypal.db"), &migrations)?;
        let registry = ModuleRegistry::with_store(store.clone(), modules, overrides)
            .map_err(OpenError::Modules)?;
        let files = dir.join("attachments");
        fs::create_dir_all(&files)?;
        let clean = files.clone();
        store.write_blocking(move |tx| {
            default_project(tx)?;
            legacy::repair(tx, &clean)?;
            sweep(tx, &clean)
        })?;
        let vectors = if registry.modules().any(|m| m.id == "memory") {
            store.read(|c| modules::memory::vectors::Flat::load(c, crate::embedding::VERSION))?
        } else {
            Default::default()
        };
        Ok(Self {
            storage: Default::default(),
            projection: Default::default(),
            vectors: Arc::new(std::sync::RwLock::new(vectors)),
            store,
            files,
            staging: Arc::new(tempfile::tempdir()?),
            modules: Arc::new(registry),
        })
    }

    async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> DbResult<T> + Send + 'static,
    ) -> Cmd<T> {
        let store = self.store.clone();
        tauri::async_runtime::spawn_blocking(move || store.read(f))
            .await
            .map_err(|_| STORAGE_ERROR.to_string())?
            .map_err(|_| STORAGE_ERROR.into())
    }

    fn refresh(&self, model: Arc<crate::embedding::LocalModel>) {
        let (store, index) = (self.store.clone(), self.vectors.clone());
        tauri::async_runtime::spawn_blocking(move || {
            if modules::memory::vectors::rebuild(&store, &index, model.as_ref()).is_err() {
                crate::diag!("memory", "vector refresh deferred");
            }
        });
    }

    async fn clean(&self) -> DbResult<()> {
        let dir = self.files.clone();
        self.store.write(move |tx| sweep(tx, &dir)).await
    }

    async fn save(&self, data: Save) -> DbResult<bool> {
        if !data.files.is_empty() {
            storage::backfill(self).await.map_err(|_| invalid())?;
        }
        let staging = self.staging.clone();
        let dir = self.files.clone();
        let tracker = self.storage.clone();
        let result = self
            .store
            .write(move |tx| storage::save(tx, &dir, staging.path(), &tracker, data))
            .await;
        if !matches!(result, Ok(false)) {
            self.clean().await?;
        }
        result
    }

    async fn import(&self, chats: Vec<Value>, staged: Vec<Staged>) -> DbResult<Imported> {
        let dir = self.files.clone();
        let staging = self.staging.clone();
        let result = self
            .store
            .write(move |tx| {
                let mut files = HashMap::new();
                // Remove staging files on commit, rollback, or a concurrent window winning import.
                let mut cleanup = Vec::new();
                for f in staged {
                    let path = file_path(staging.path(), &f.token)?;
                    cleanup.push(tempfile::TempPath::try_from_path(&path)?);
                    files.insert((f.chat, f.id), path);
                }
                let done: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM settings_kv WHERE key='desktop.history_imported')",
                    [],
                    |r| r.get(0),
                )?;
                let mut report = Imported::default();
                if done {
                    return Ok(report);
                }
                let project = default_project(tx)?;
                let mut seen = HashSet::new();
                for raw in chats {
                    let Ok(chat) = serde_json::from_value::<Legacy>(raw) else {
                        report.skipped += 1;
                        continue;
                    };
                    if chat.id.is_empty() || !seen.insert(chat.id.clone()) {
                        report.skipped += 1;
                        continue;
                    }
                    let mut changes = Vec::new();
                    let mut material = Vec::new();
                    let mut anchor = String::new();
                    for message in chat.messages {
                        if !valid_message(&message) {
                            report.skipped += 1;
                            continue;
                        }
                        let id = new_id();
                        if message["role"] == "user" || anchor.is_empty() {
                            anchor = id.clone()
                        }
                        if let Some(refs) = message["attachments"].as_array() {
                            for reference in refs {
                                if let Some(key) = reference["id"].as_str() {
                                    if let Some(path) =
                                        files.remove(&(chat.id.clone(), key.to_owned()))
                                    {
                                        let file = fs::File::open(path)?;
                                        material.push(
                                            serde_json::from_reader(std::io::BufReader::new(file))
                                                .map_err(|_| invalid())?,
                                        );
                                    }
                                }
                            }
                        }
                        changes.push(Change {
                            id,
                            anchor: anchor.clone(),
                            message,
                        });
                    }
                    let live = !chat.named && chat.title == "纸上学习"
                        || changes.iter().any(|m| m.message["role"] == "event");
                    write_chat(
                        tx,
                        &project,
                        &dir,
                        Save {
                            project_id: None,
                            id: chat.id,
                            title: chat.title,
                            named: chat.named,
                            live,
                            updated: chat.updated,
                            create: true,
                            changes,
                            files: material,
                        },
                    )?;
                    report.imported += 1;
                }
                tx.execute(
                    "INSERT INTO settings_kv VALUES('desktop.history_imported','true')",
                    [],
                )?;
                Ok(report)
            })
            .await;
        if result.is_err() {
            self.clean().await?
        }
        result
    }

    async fn delete(&self, id: String) -> DbResult<()> {
        self.store
            .write(move |tx| {
                tx.execute("DELETE FROM conversations WHERE client_id=?", [id])?;
                Ok(())
            })
            .await?;
        self.clean().await
    }
}

#[derive(Deserialize)]
struct Legacy {
    id: String,
    title: String,
    updated: i64,
    #[serde(default)]
    named: bool,
    messages: Vec<Value>,
}

fn write_chat(tx: &Transaction<'_>, project: &str, dir: &Path, data: Save) -> DbResult<()> {
    if data.id.is_empty() {
        return Err(invalid());
    }
    if data.create {
        let project = data.project_id.as_deref().unwrap_or(project);
        projects::available(tx, project)?;
        tx.execute(
            "INSERT INTO conversations(
                 id,project_id,title,kind,capability,created_at,updated_at,client_id,named
             )
             VALUES(?1,?2,?3,?4,'tutor',?5,?5,?6,?7)
             ON CONFLICT(client_id) DO NOTHING",
            params![
                new_id(),
                project,
                data.title,
                if data.live { "live" } else { "text" },
                data.updated,
                data.id,
                data.named
            ],
        )?;
        tx.execute(
            "UPDATE conversations
             SET chat_settings=(SELECT value_json FROM settings_kv WHERE key='chat.last')
             WHERE client_id=? AND chat_settings IS NULL",
            [&data.id],
        )?;
    }
    let chat: String = tx.query_row(
        "SELECT id FROM conversations WHERE client_id=?",
        [&data.id],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE conversations SET title=CASE WHEN named THEN title ELSE ?2 END,
        kind=CASE WHEN ?3 THEN 'live' ELSE kind END,updated_at=max(updated_at,?4) WHERE id=?1",
        params![chat, data.title, data.live, data.updated],
    )?;
    let mut files: HashMap<_, _> = data.files.into_iter().map(|f| (f.id.clone(), f)).collect();
    for mut c in data.changes {
        if !valid_message(&c.message) || c.id.is_empty() || c.anchor.is_empty() {
            return Err(invalid());
        }

        tx.execute(
            "INSERT INTO turns(id,conversation_id,seq,started_at,capability,client_id)
            SELECT ?1,?2,coalesce(max(seq),0)+1,?3,'tutor',?4 FROM turns WHERE conversation_id=?2
            ON CONFLICT(conversation_id,client_id) DO NOTHING",
            params![new_id(), chat, data.updated, c.anchor],
        )?;
        let turn: String = tx.query_row(
            "SELECT id FROM turns WHERE conversation_id=? AND client_id=?",
            params![chat, c.anchor],
            |r| r.get(0),
        )?;
        let redacted = removal::filter_late(tx, &turn, &mut c.message)?;
        let role = c.message["role"].as_str().unwrap();
        tx.execute(
            "INSERT INTO display_messages(id,turn_id,role,content_json,created_at,client_id)
             VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(turn_id,client_id) DO UPDATE SET content_json=excluded.content_json",
            params![
                new_id(),
                turn,
                role,
                c.message.to_string(),
                data.updated,
                c.id
            ],
        )?;
        if !redacted && matches!(role, "user" | "assistant") {
            let content = serde_json::json!({
                "text":removal::model_text(&c.message), "attachments":c.message["attachments"]
            });
            tx.execute(
                "INSERT INTO model_messages(id,turn_id,seq,role,content_json)
                 VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(turn_id,seq) DO UPDATE SET
                     content_json=json_patch(model_messages.content_json,excluded.content_json)
                 WHERE excluded.role<>'assistant' OR NOT EXISTS (
                     SELECT 1 FROM turns
                     WHERE id=excluded.turn_id AND runtime_id IS NOT NULL
                       AND length(json_extract(model_messages.content_json,'$.text')) >
                           length(json_extract(excluded.content_json,'$.text'))
                 )",
                params![
                    new_id(),
                    turn,
                    i32::from(role == "assistant"),
                    role,
                    content.to_string()
                ],
            )?;
        }
        if role == "assistant" {
            tx.execute(
                "UPDATE turns SET finished_at=?2,status=coalesce(status,'ok')
                 WHERE id=?1 AND runtime_id IS NULL",
                params![turn, data.updated],
            )?;
        }
        if let Some(refs) = c.message["attachments"].as_array() {
            for item in refs {
                let Some(key) = item["id"].as_str() else {
                    continue;
                };
                if let Some(mut file) = files.remove(key) {
                    file.camera |= item["camera"] == true;
                    save_file(tx, dir, &turn, &file)?;
                }
            }
        }
    }
    Ok(())
}

fn notify(window: &WebviewWindow, id: &str, action: &str) {
    let _ = window.emit(
        "conversation-changed",
        serde_json::json!({"id":id,"action":action,"source":window.label()}),
    );
}

#[tauri::command]
pub async fn stage_legacy_file(
    db: State<'_, Database>,
    file: FileData,
    chat: String,
) -> Cmd<Staged> {
    let dir = db.db().await?.staging;
    tauri::async_runtime::spawn_blocking(move || {
        let token = new_id();
        let path = file_path(dir.path(), &token)?;
        let mut writer = std::io::BufWriter::new(fs::File::create_new(path)?);
        serde_json::to_writer(&mut writer, &file).map_err(std::io::Error::other)?;
        std::io::Write::flush(&mut writer)?;
        Ok::<_, StoreError>(Staged {
            chat,
            id: file.id,
            token,
        })
    })
    .await
    .map_err(|_| STORAGE_ERROR.to_string())?
    .map_err(|_| STORAGE_ERROR.into())
}

#[tauri::command]
pub async fn import_legacy_history(
    db: State<'_, Database>,
    window: WebviewWindow,
    chats: Vec<Value>,
    files: Vec<Staged>,
) -> Cmd<Imported> {
    let report = db
        .db()
        .await?
        .import(chats, files)
        .await
        .map_err(|_| STORAGE_ERROR.to_string())?;
    if report.imported > 0 {
        notify(&window, "", "import");
    }
    if report.skipped > 0 {
        crate::diag!("history", "skipped {} malformed entries", report.skipped);
    }
    Ok(report)
}

#[tauri::command]
pub async fn list_conversations(db: State<'_, Database>) -> Cmd<Vec<Summary>> {
    db.db()
        .await?
        .read(|conn| {
            let mut q = conn.prepare(
                "SELECT c.client_id,c.title,c.updated_at,c.named,
                    EXISTS(
                        SELECT 1 FROM turns t
                        JOIN display_messages m ON m.turn_id=t.id
                        WHERE t.conversation_id=c.id AND m.role='user'
                    ),c.project_id
             FROM conversations c
             WHERE c.client_id IS NOT NULL
             ORDER BY c.updated_at DESC,c.rowid",
            )?;
            let rows = q.query_map([], |r| {
                Ok(Summary {
                    project_id: r.get(5)?,
                    id: r.get(0)?,
                    title: r.get(1)?,
                    updated: r.get(2)?,
                    named: r.get(3)?,
                    has_user: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
}

#[tauri::command]
pub async fn read_conversation(db: State<'_, Database>, id: String) -> Cmd<Vec<Row>> {
    db.db().await?.read(move |conn| read_rows(conn, &id)).await
}

fn read_rows(conn: &Connection, id: &str) -> DbResult<Vec<Row>> {
    let mut q = conn.prepare(
        "SELECT m.client_id,t.client_id,m.content_json,
                EXISTS(SELECT 1 FROM removed_attachments r WHERE r.turn_id=t.id)
         FROM conversations c
         JOIN turns t ON t.conversation_id=c.id
         JOIN display_messages m ON m.turn_id=t.id
         WHERE c.client_id=?
         ORDER BY t.seq,m.rowid",
    )?;
    let mut rows = q.query([id])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let json: String = r.get(2)?;
        let mut message = serde_json::from_str(&json).map_err(|_| invalid())?;
        if r.get(3)? {
            removal::upgrade(&mut message);
        }
        out.push(Row {
            id: r.get(0)?,
            anchor: r.get(1)?,
            message,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn save_conversation(
    db: State<'_, Database>,
    window: WebviewWindow,
    data: Save,
) -> Result<(), CommandError> {
    let id = data.id.clone();
    let data_db = db.db().await?;
    let has_files = !data.files.is_empty();
    let result = storage::save_result(&data_db, data).await;
    if has_files {
        data_db.report_space(window.app_handle()).await;
    }
    notify(&window, &id, "save");
    result
}

#[tauri::command]
pub async fn rename_conversation(
    db: State<'_, Database>,
    window: WebviewWindow,
    id: String,
    title: String,
    updated: i64,
) -> Cmd<()> {
    let key = id.clone();
    db.db()
        .await?
        .store
        .write(move |tx| {
            if tx.execute(
                "UPDATE conversations SET title=?,named=1,updated_at=max(updated_at,?)
             WHERE client_id=?",
                params![title, updated, key],
            )? == 0
            {
                return Err(invalid());
            }
            Ok(())
        })
        .await
        .map_err(|_| STORAGE_ERROR.to_string())?;
    notify(&window, &id, "rename");
    Ok(())
}

#[tauri::command]
pub async fn delete_conversation(
    db: State<'_, Database>,
    window: WebviewWindow,
    id: String,
) -> Cmd<()> {
    db.db()
        .await?
        .delete(id.clone())
        .await
        .map_err(|_| STORAGE_ERROR.to_string())?;
    db.db().await?.report_space(window.app_handle()).await;
    notify(&window, &id, "delete");
    Ok(())
}

fn load_file(conn: &Connection, dir: &Path, chat: &str, id: &str) -> DbResult<Option<FileData>> {
    let file: Option<String> = conn
        .query_row(
            "SELECT a.id FROM attachments a
         JOIN turns t ON a.turn_id=t.id
         JOIN conversations c ON c.id=t.conversation_id
         WHERE c.client_id=? AND a.client_id=? AND a.kind IN ('desktop_file','pdf')
         LIMIT 1",
            params![chat, id],
            |r| r.get(0),
        )
        .optional()?;
    file.map(|id| {
        let file = fs::File::open(file_path(dir, &id)?)?;
        serde_json::from_reader(std::io::BufReader::new(file)).map_err(|_| invalid())
    })
    .transpose()
}

#[tauri::command]
pub async fn read_attachment(
    db: State<'_, Database>,
    chat: String,
    id: String,
    thumbnail: Option<bool>,
) -> Cmd<Option<FileData>> {
    let db = db.db().await?;
    let dir = db.files.clone();
    let (owner, key) = (chat.clone(), id.clone());
    let file = db
        .read(move |conn| {
            let mut file = load_file(conn, &dir, &chat, &id)?;
            if let Some(f) = file.as_mut().filter(|_| thumbnail != Some(true)) {
                documents::preview(conn, &dir, &chat, &id, f)?;
            }
            Ok(file)
        })
        .await?;
    if file.is_some() && thumbnail != Some(true) {
        storage::used_by(&db.store, owner, Some(key), None)
            .await
            .map_err(|_| STORAGE_ERROR)?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests;
