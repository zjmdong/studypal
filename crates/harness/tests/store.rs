//! The SQLite store (H-02).

use rusqlite::{params, Transaction};
use std::path::{Path, PathBuf};
use studypal_harness::store::changelog::{self, Change, Logged, Op};
use studypal_harness::store::{
    backup_dir, new_id, now_ms, Migration, Store, StoreError, BACKUPS_KEPT, CORE_MIGRATIONS,
};

fn db(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("data").join("studypal.db")
}

fn changes(store: &Store) -> Vec<Change> {
    store.read(|c| Ok(changelog::since(c, 0, 10_000)?)).unwrap()
}

fn count(store: &Store, table: &'static str) -> i64 {
    store
        .read(move |c| Ok(c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?))
        .unwrap()
}

fn backups(path: &Path) -> Vec<PathBuf> {
    let dir = backup_dir(path);
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    files
}

/// A project, conversation and turn, returning their ids.
fn seed(tx: &Transaction<'_>) -> rusqlite::Result<(String, String, String)> {
    let (project, conversation, turn) = (new_id(), new_id(), new_id());
    let now = now_ms();
    tx.execute(
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, '默认项目', ?2, ?2)",
        params![project, now],
    )?;
    tx.execute(
        "INSERT INTO conversations (id, project_id, title, kind, capability, created_at, updated_at)
         VALUES (?1, ?2, '二次函数', 'live', 'tutor.live', ?3, ?3)",
        params![conversation, project, now],
    )?;
    tx.execute(
        "INSERT INTO turns (id, conversation_id, seq, started_at, model) VALUES (?1, ?2, 1, ?3, 'deepseek-flash')",
        params![turn, conversation, now],
    )?;
    Ok((project, conversation, turn))
}

#[test]
fn opening_creates_every_table_in_wal_mode() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let tables: Vec<String> = store
        .read(|c| {
            let mut s =
                c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
            let names = s
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(names)
        })
        .unwrap();
    for table in [
        "attachments",
        "changelog",
        "checkpoints",
        "conversations",
        "display_messages",
        "model_messages",
        "projects",
        "schema_migrations",
        "settings_kv",
        "turns",
    ] {
        assert!(
            tables.iter().any(|t| t == table),
            "{table} missing: {tables:?}"
        );
    }
    let mode: String = store
        .read(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(mode, "wal");
    assert!(
        backups(store.path()).is_empty(),
        "nothing to back up in a new database"
    );
}

#[test]
fn every_core_table_is_logged() {
    let logged: Vec<_> = changelog::CORE_TABLES.iter().map(|l| l.table).collect();
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let tables: Vec<String> = store
        .read(|c| {
            let mut s = c.prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table'
                 AND name NOT IN ('changelog', 'schema_migrations', 'sqlite_sequence')",
            )?;
            let names = s
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(names)
        })
        .unwrap();
    for table in &tables {
        assert!(logged.contains(&table.as_str()), "{table} is not logged");
    }
    assert_eq!(tables.len(), logged.len());
}

#[test]
fn migrations_run_once_however_often_the_store_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(&dir);
    for _ in 0..3 {
        let store = Store::open(&path).unwrap();
        assert_eq!(
            count(&store, "schema_migrations"),
            CORE_MIGRATIONS.len() as i64
        );
        drop(store);
    }
    // Data survives reopening; no migration ran again, so no backup was made.
    let store = Store::open(&path).unwrap();
    store.write_blocking(|tx| Ok(seed(tx)?)).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(count(&store, "projects"), 1);
    assert!(backups(&path).is_empty());
}

static MODULE_V1: &[Migration] = &[
    CORE_MIGRATIONS[0],
    Migration {
        id: "mistakes/0001_items",
        sql: "CREATE TABLE mistakes_items (id TEXT PRIMARY KEY, text TEXT NOT NULL);",
        logged: &[Logged {
            table: "mistakes_items",
            key: "id",
        }],
    },
];

#[test]
fn a_module_migration_runs_later_and_its_table_is_logged() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(&dir);
    drop(Store::open(&path).unwrap());
    let store = Store::open_with(&path, MODULE_V1).unwrap();
    store
        .write_blocking(|tx| {
            tx.execute("INSERT INTO mistakes_items VALUES ('m1', '符号错')", [])?;
            Ok(())
        })
        .unwrap();
    let log = changes(&store);
    assert_eq!(
        log.last().map(|c| (c.table.as_str(), c.op)),
        Some(("mistakes_items", Op::Insert))
    );
    assert_eq!(
        backups(&path).len(),
        1,
        "backed up before the new migration"
    );
    drop(store);
    // Running the same list again does nothing.
    let store = Store::open_with(&path, MODULE_V1).unwrap();
    assert_eq!(count(&store, "schema_migrations"), 2);
    assert_eq!(backups(&path).len(), 1);
}

#[test]
fn a_failing_migration_changes_nothing_and_says_which() {
    static BROKEN: &[Migration] = &[
        CORE_MIGRATIONS[0],
        Migration {
            id: "broken/0001",
            sql: "CREATE TABLE broken_a (id TEXT PRIMARY KEY); NOT SQL;",
            logged: &[],
        },
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = db(&dir);
    drop(Store::open(&path).unwrap());
    let Err(StoreError::Migration { id, .. }) = Store::open_with(&path, BROKEN) else {
        panic!("expected a migration error");
    };
    assert_eq!(id, "broken/0001");
    let store = Store::open(&path).unwrap();
    let exists: i64 = store
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'broken_a'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(exists, 0, "rolled back");
    assert_eq!(count(&store, "schema_migrations"), 1);
}

#[test]
fn only_the_newest_backups_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(&dir);
    drop(Store::open(&path).unwrap());
    let mut list: Vec<Migration> = CORE_MIGRATIONS.to_vec();
    let ids = [
        "extra/0001",
        "extra/0002",
        "extra/0003",
        "extra/0004",
        "extra/0005",
    ];
    for id in ids {
        list.push(Migration {
            id,
            sql: "SELECT 1;",
            logged: &[],
        });
        let leaked: &'static [Migration] = Box::leak(list.clone().into_boxed_slice());
        drop(Store::open_with(&path, leaked).unwrap());
    }
    let kept = backups(&path);
    assert_eq!(kept.len(), BACKUPS_KEPT);
    let names: Vec<String> = kept
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for (name, id) in names.iter().zip(&ids[2..]) {
        assert!(
            name.ends_with(&format!("before-{}.db", id.replace('/', "-"))),
            "{names:?}"
        );
    }
    // A backup is a working database.
    let copy = rusqlite::Connection::open(&kept[0]).unwrap();
    let n: i64 = copy
        .query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 3, "taken before extra/0003 ran");
}

/// Runs `sql`, binding whichever of :id, :project, :conversation and :turn it uses.
fn run(tx: &Transaction<'_>, sql: &str, values: &[(&str, &str)]) -> rusqlite::Result<usize> {
    let mut statement = tx.prepare(sql)?;
    for (name, value) in values {
        if let Some(i) = statement.parameter_index(name)? {
            statement.raw_bind_parameter(i, value)?;
        }
    }
    statement.raw_execute()
}

/// Inserts, updates and deletes one row of `table`, checking the change log each time.
fn round_trip(store: &Store, table: &'static str, insert: &'static str, update: &'static str) {
    let row = new_id();
    let (project, conversation, turn) = store.write_blocking(|tx| Ok(seed(tx)?)).unwrap();
    let skip = changes(store).len();
    let key_col = if table == "settings_kv" { "key" } else { "id" };
    let delete = format!("DELETE FROM {table} WHERE {key_col} = :id");
    for (sql, what) in [
        (insert.to_owned(), "insert"),
        (update.to_owned(), "update"),
        (delete, "delete"),
    ] {
        let values = [
            (":id".to_owned(), row.clone()),
            (":project".to_owned(), project.clone()),
            (":conversation".to_owned(), conversation.clone()),
            (":turn".to_owned(), turn.clone()),
        ];
        let n = store
            .write_blocking(move |tx| {
                let values: Vec<(&str, &str)> = values
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Ok(run(tx, &sql, &values)?)
            })
            .unwrap();
        assert_eq!(n, 1, "{table} {what}");
    }

    let log = changes(store);
    let mine: Vec<_> = log[skip..]
        .iter()
        .filter(|c| c.table == table && c.row_id == row)
        .map(|c| c.op)
        .collect();
    assert_eq!(mine, [Op::Insert, Op::Update, Op::Delete], "{table}");
    assert_eq!(log.len() - skip, 3, "{table}: one log row per change");
    assert!(log.windows(2).all(|w| w[0].seq < w[1].seq));
    let now = now_ms();
    assert!(
        log.iter()
            .all(|c| (now - 60_000..=now + 1_000).contains(&c.at)),
        "at is Unix ms"
    );
}
#[test]
fn every_table_supports_insert_update_delete_and_logs_each() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let cases: [(&str, &str, &str); 8] = [
        (
            "projects",
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES (:id, '物理', 1, 1)",
            "UPDATE projects SET archived = 1 WHERE id = :id",
        ),
        (
            "conversations",
            "INSERT INTO conversations (id, project_id, kind, created_at, updated_at) VALUES (:id, :project, 'text', 1, 1)",
            "UPDATE conversations SET deleted = 1 WHERE id = :id",
        ),
        (
            "turns",
            "INSERT INTO turns (id, conversation_id, seq, started_at) VALUES (:id, :conversation, 2, 1)",
            "UPDATE turns SET status = 'ok', finished_at = 2, input_tokens = 10 WHERE id = :id",
        ),
        (
            "display_messages",
            "INSERT INTO display_messages (id, turn_id, role, content_json, created_at) VALUES (:id, :turn, 'assistant', '{}', 1)",
            "UPDATE display_messages SET content_json = '{\"text\":\"好\"}' WHERE id = :id",
        ),
        (
            "model_messages",
            "INSERT INTO model_messages (id, turn_id, seq, role, content_json) VALUES (:id, :turn, 1, 'user', '{}')",
            "UPDATE model_messages SET role = 'assistant' WHERE id = :id",
        ),
        (
            "attachments",
            "INSERT INTO attachments (id, turn_id, kind, mime, path) VALUES (:id, :turn, 'image', 'image/jpeg', 'attachments/a.jpg')",
            "UPDATE attachments SET description = '本轮纸面' WHERE id = :id",
        ),
        (
            "checkpoints",
            "INSERT INTO checkpoints (id, conversation_id, from_seq, to_seq, summary_json, created_at) VALUES (:id, :conversation, 1, 4, '{}', 1)",
            "UPDATE checkpoints SET tokens = 300 WHERE id = :id",
        ),
        (
            "settings_kv",
            "INSERT INTO settings_kv (key, value_json) VALUES (:id, '1')",
            "UPDATE settings_kv SET value_json = '2' WHERE key = :id",
        ),
    ];
    for (table, insert, update) in cases {
        round_trip(&store, table, insert, update);
    }
}

#[test]
fn changing_a_key_logs_the_old_row_as_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    store
        .write_blocking(|tx| {
            tx.execute("INSERT INTO settings_kv VALUES ('volume', '0.8')", [])?;
            tx.execute(
                "UPDATE settings_kv SET key = 'speech.volume' WHERE key = 'volume'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let log: Vec<_> = changes(&store)
        .into_iter()
        .map(|c| (c.row_id, c.op))
        .collect();
    assert_eq!(
        log,
        [
            ("volume".to_owned(), Op::Insert),
            ("volume".to_owned(), Op::Delete),
            ("speech.volume".to_owned(), Op::Update),
        ]
    );
}

#[test]
fn deleting_a_turn_removes_and_logs_its_messages() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let (_, _, turn) = store.write_blocking(|tx| Ok(seed(tx)?)).unwrap();
    let t = turn.clone();
    store
        .write_blocking(move |tx| {
            tx.execute(
                "INSERT INTO model_messages (id, turn_id, seq, role, content_json) VALUES ('mm', ?1, 1, 'user', '{}')",
                [&t],
            )?;
            tx.execute(
                "INSERT INTO display_messages (id, turn_id, role, content_json, created_at) VALUES ('dm', ?1, 'user', '{}', 1)",
                [&t],
            )?;
            tx.execute("DELETE FROM turns WHERE id = :id", [&t])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(count(&store, "model_messages"), 0);
    assert_eq!(count(&store, "display_messages"), 0);
    let deletes: Vec<_> = changes(&store)
        .into_iter()
        .filter(|c| c.op == Op::Delete)
        .map(|c| c.table)
        .collect();
    assert!(
        deletes.contains(&"model_messages".to_owned()),
        "{deletes:?}"
    );
    assert!(deletes.contains(&"display_messages".to_owned()));
    assert!(deletes.contains(&"turns".to_owned()));
}

#[test]
fn constraints_are_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let orphan = store.write_blocking(|tx| {
        tx.execute(
            "INSERT INTO turns (id, conversation_id, seq, started_at) VALUES ('t', 'nope', 1, 1)",
            [],
        )?;
        Ok(())
    });
    assert!(
        matches!(orphan, Err(StoreError::Sqlite(_))),
        "foreign keys are on"
    );
    let bad_kind = store.write_blocking(|tx| {
        let (project, _, _) = seed(tx)?;
        tx.execute(
            "INSERT INTO conversations (id, project_id, kind, created_at, updated_at) VALUES ('c', ?1, 'video', 1, 1)",
            [project],
        )?;
        Ok(())
    });
    assert!(bad_kind.is_err());
    assert_eq!(count(&store, "projects"), 0, "the whole write rolled back");
    assert!(changes(&store).is_empty(), "and so did its log rows");
}

#[test]
fn a_failed_or_panicking_write_rolls_back_and_the_writer_lives_on() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let panicked = store.write_blocking(|tx| -> studypal_harness::store::Result<()> {
        seed(tx)?;
        panic!("bug in a write");
    });
    assert!(matches!(panicked, Err(StoreError::Panicked)));
    assert_eq!(count(&store, "projects"), 0);
    store.write_blocking(|tx| Ok(seed(tx)?)).unwrap();
    assert_eq!(count(&store, "projects"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_are_serialised_and_none_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let (_, conversation, _) = store.write(|tx| Ok(seed(tx)?)).await.unwrap();
    let mut tasks = Vec::new();
    for task in 0..8 {
        let (store, conversation) = (store.clone(), conversation.clone());
        tasks.push(tokio::spawn(async move {
            for i in 0..25 {
                let conversation = conversation.clone();
                store
                    .write(move |tx| {
                        // Read-then-write: only safe because writes are serial.
                        let next: i64 = tx.query_row(
                            "SELECT coalesce(max(seq), 0) + 1 FROM turns WHERE conversation_id = ?1",
                            [&conversation],
                            |r| r.get(0),
                        )?;
                        tx.execute(
                            "INSERT INTO turns (id, conversation_id, seq, started_at, model) VALUES (?1, ?2, ?3, 1, ?4)",
                            params![new_id(), conversation, next, format!("{task}-{i}")],
                        )?;
                        Ok(next)
                    })
                    .await
                    .unwrap();
            }
        }));
    }
    // Reads run alongside the writes.
    let reader = {
        let store = store.clone();
        tokio::task::spawn_blocking(move || {
            for _ in 0..50 {
                let n = count(&store, "turns");
                assert!((1..=201).contains(&n));
            }
        })
    };
    for t in tasks {
        t.await.unwrap();
    }
    reader.await.unwrap();
    assert_eq!(count(&store, "turns"), 201);
    let seqs: Vec<i64> = store
        .read(|c| {
            let mut s = c.prepare("SELECT seq FROM turns ORDER BY seq")?;
            let v = s
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(v)
        })
        .unwrap();
    assert_eq!(
        seqs,
        (1..=201).collect::<Vec<_>>(),
        "no gaps, no duplicates"
    );
    let logged = changes(&store)
        .iter()
        .filter(|c| c.table == "turns")
        .count();
    assert_eq!(logged, 201);
}

#[test]
fn fts5_is_available_for_the_memory_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let hits: i64 = store
        .write_blocking(|tx| {
            tx.execute_batch(
                "CREATE VIRTUAL TABLE temp.notes USING fts5(body);
                 INSERT INTO temp.notes VALUES ('quadratic vertex form'), ('linear slope');",
            )?;
            Ok(tx.query_row(
                "SELECT count(*) FROM temp.notes WHERE notes MATCH 'vertex'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(hits, 1);
}

#[test]
fn a_clone_keeps_the_store_open() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(db(&dir)).unwrap();
    let clone = store.clone();
    drop(store);
    clone.write_blocking(|tx| Ok(seed(tx)?)).unwrap();
    drop(clone);
    // Reopening sees the data: the writer finished before shutting down.
    let store = Store::open(db(&dir)).unwrap();
    assert_eq!(count(&store, "projects"), 1);
}
