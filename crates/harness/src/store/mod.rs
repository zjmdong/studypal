//! The local SQLite store (harness.md §3).
//!
//! - One database file, its path chosen by the caller (the app passes its data
//!   directory). WAL mode.
//! - All writes go through one dedicated writer thread, each in its own transaction;
//!   reads run concurrently on their own connections.
//! - Versioned migrations run at open, each once, in order. Before any migration runs on
//!   an existing database, a copy goes to `backups/` beside it; the newest 3 are kept.
//! - Every insert, update and delete in a user table is recorded in `changelog`
//!   ([`changelog`]).

pub mod changelog;

use changelog::Logged;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::oneshot;

/// Backups kept in `backups/`.
pub const BACKUPS_KEPT: usize = 3;

/// How long a connection waits for a lock before giving up.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// One schema change. Ids sort in the order they run within their owner (`core/0001_…`);
/// a module's migrations use its own prefix and tables named after it
/// (`mistakes_items`).
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub id: &'static str,
    pub sql: &'static str,
    /// Tables this migration creates whose changes must be logged.
    pub logged: &'static [Logged],
}

/// The store's own migrations.
pub const CORE_MIGRATIONS: &[Migration] = &[Migration {
    id: "core/0001_init",
    sql: include_str!("migrations/0001_init.sql"),
    logged: changelog::CORE_TABLES,
}];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("数据库错误：{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("无法读写数据库文件：{0}")]
    Io(#[from] std::io::Error),
    #[error("数据库迁移 {id} 失败：{source}")]
    Migration {
        id: &'static str,
        source: rusqlite::Error,
    },
    #[error("数据库已关闭")]
    Closed,
    #[error("数据库写入出现内部错误")]
    Panicked,
}

pub type Result<T> = std::result::Result<T, StoreError>;

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

struct Inner {
    path: PathBuf,
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    writer: Mutex<Option<JoinHandle<()>>>,
    readers: Mutex<Vec<Connection>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Closing the queue ends the writer once the queued writes are done.
        self.jobs.get_mut().map(Option::take).ok();
        if let Ok(Some(writer)) = self.writer.get_mut().map(Option::take) {
            let _ = writer.join();
        }
    }
}

/// The store. Cheap to clone; clones share the writer and the read connections.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl Store {
    /// Opens (creating if needed) the database at `path` with the core migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Store> {
        Store::open_with(path, CORE_MIGRATIONS)
    }

    /// Opens the database and runs `migrations` that have not run yet, in order.
    pub fn open_with(path: impl AsRef<Path>, migrations: &[Migration]) -> Result<Store> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let mut conn = connect(&path, false)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&mut conn, &path, migrations)?;

        let (tx, rx) = mpsc::channel::<Job>();
        let writer = std::thread::Builder::new()
            .name("studypal-store-writer".into())
            .spawn(move || {
                for job in rx {
                    job(&mut conn);
                }
            })?;
        Ok(Store {
            inner: Arc::new(Inner {
                path,
                jobs: Mutex::new(Some(tx)),
                writer: Mutex::new(Some(writer)),
                readers: Mutex::new(Vec::new()),
            }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    fn queue<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> Result<R> + Send + 'static,
    ) -> Result<oneshot::Receiver<Result<R>>> {
        let (reply, answer) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let result = catch_unwind(AssertUnwindSafe(|| {
                let tx = conn.transaction()?;
                let value = f(&tx)?;
                tx.commit()?;
                Ok(value)
            }))
            .unwrap_or(Err(StoreError::Panicked));
            let _ = reply.send(result);
        });
        let jobs = self.inner.jobs.lock().map_err(|_| StoreError::Closed)?;
        jobs.as_ref()
            .ok_or(StoreError::Closed)?
            .send(job)
            .map_err(|_| StoreError::Closed)?;
        Ok(answer)
    }

    /// Runs `f` in one transaction on the writer thread: committed if it returns `Ok`,
    /// rolled back otherwise.
    pub async fn write<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        self.queue(f)?.await.map_err(|_| StoreError::Closed)?
    }

    /// [`write`](Self::write) for code outside an async runtime. Must not be called from
    /// inside one.
    pub fn write_blocking<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> Result<R> + Send + 'static,
    ) -> Result<R> {
        self.queue(f)?
            .blocking_recv()
            .map_err(|_| StoreError::Closed)?
    }

    /// Runs `f` on a read-only connection, concurrently with other reads and the writer.
    /// Blocking: call it from blocking code or `spawn_blocking`.
    pub fn read<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let pooled = self.inner.readers.lock().ok().and_then(|mut p| p.pop());
        let conn = match pooled {
            Some(conn) => conn,
            None => connect(&self.inner.path, true)?,
        };
        let result = f(&conn);
        if let Ok(mut pool) = self.inner.readers.lock() {
            pool.push(conn);
        }
        result
    }
}

fn connect(path: &Path, read_only: bool) -> Result<Connection> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    Ok(conn)
}

/// Unix milliseconds now.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A new UUIDv7 id (time-ordered), as every table uses.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn migrate(conn: &mut Connection, path: &Path, migrations: &[Migration]) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             id TEXT PRIMARY KEY,
             applied_at INTEGER NOT NULL
         );",
    )?;
    let mut pending = Vec::new();
    for m in migrations {
        let done: Option<i64> = conn
            .query_row(
                "SELECT applied_at FROM schema_migrations WHERE id = ?1",
                [m.id],
                |r| r.get(0),
            )
            .optional()?;
        if done.is_none() {
            pending.push(m);
        }
    }
    let Some(first) = pending.first() else {
        return Ok(());
    };
    let applied: i64 =
        conn.query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))?;
    if applied > 0 {
        backup(conn, path, first.id)?;
    }
    for m in pending {
        let tx = conn.transaction()?;
        let run = |tx: &Transaction<'_>| -> rusqlite::Result<()> {
            tx.execute_batch(m.sql)?;
            for logged in m.logged {
                tx.execute_batch(&changelog::triggers(*logged))?;
            }
            tx.execute(
                "INSERT INTO schema_migrations (id, applied_at) VALUES (?1, ?2)",
                (m.id, now_ms()),
            )?;
            Ok(())
        };
        run(&tx).map_err(|source| StoreError::Migration { id: m.id, source })?;
        tx.commit()
            .map_err(|source| StoreError::Migration { id: m.id, source })?;
    }
    Ok(())
}

/// The directory backups go to, beside the database.
pub fn backup_dir(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new(".")).join("backups")
}

/// Copies the database to `backups/` before `migration` runs, then keeps the newest
/// [`BACKUPS_KEPT`].
fn backup(conn: &Connection, path: &Path, migration: &str) -> Result<PathBuf> {
    let dir = backup_dir(path);
    std::fs::create_dir_all(&dir)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("studypal");
    let tag = migration.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    // UUIDv7 sorts by time, so names sort oldest first.
    let file = dir.join(format!("{stem}-{}-before-{tag}.db", new_id()));
    conn.backup(rusqlite::MAIN_DB, &file, rusqlite::backup::NO_PROGRESS)?;

    let prefix = format!("{stem}-");
    let mut backups: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".db"))
        })
        .collect();
    backups.sort();
    let extra = backups.len().saturating_sub(BACKUPS_KEPT);
    for old in &backups[..extra] {
        std::fs::remove_file(old)?;
    }
    Ok(file)
}
