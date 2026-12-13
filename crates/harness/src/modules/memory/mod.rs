//! Local memory. Disabled recall does not drop a student's data.
pub mod episodes;
pub mod fts;
pub mod projection;
pub mod retrieval;
mod schedule;
pub mod vectors;
pub mod write;
use crate::registry::module::Module;
use crate::store::{changelog::Logged, Migration};

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        id: "memory/0001_init",
        sql: include_str!("schema.sql"),
        logged: &[
            Logged {
                table: "memory_items",
                key: "id",
            },
            Logged {
                table: "memory_episodes",
                key: "id",
            },
            Logged {
                table: "memory_history",
                key: "item_id",
            },
        ],
    },
    Migration {
        id: "memory/0002_vector_dates",
        sql: include_str!("dates.sql"),
        logged: &[],
    },
    // An explicit confirmation can refer to an existing item without editing it.
    // Keep only the association needed to deduplicate this turn's later extraction.
    Migration {
        id: "memory/0003_remembered",
        sql: "CREATE TABLE memory_remembered (
                turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
                item_id TEXT NOT NULL REFERENCES memory_items(id) ON DELETE CASCADE,
                PRIMARY KEY(turn_id,item_id)
              );
              CREATE INDEX remembered_item ON memory_remembered(item_id);",
        logged: &[Logged {
            table: "memory_remembered",
            key: "turn_id",
        }],
    },
    // Byte range in the normalized student utterance, never a second copy
    // of the text. A paraphrase may have merged into a differently worded row.
    Migration {
        id: "memory/0004_remembered_span",
        sql: "ALTER TABLE memory_remembered ADD COLUMN quote_start INTEGER;
             ALTER TABLE memory_remembered ADD COLUMN quote_end INTEGER;",
        logged: &[],
    },
];

pub fn module() -> Module {
    Module {
        migrations: MIGRATIONS,
        ..Module::new("memory", "记忆")
    }
}

#[cfg(test)]
pub(crate) fn database() -> (tempfile::TempDir, crate::store::Store) {
    use crate::store::{Store, CORE_MIGRATIONS};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("synthetic.db");
    let migrations = [CORE_MIGRATIONS, MIGRATIONS].concat();
    let store = Store::open_with(&path, &migrations).unwrap();
    (dir, store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Store, CORE_MIGRATIONS};
    #[test]
    fn migrates_existing_history_once_and_tracks_crud() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        let store = Store::open(&path).unwrap();
        store
            .write_blocking(|tx| {
                tx.execute_batch(
                    "INSERT INTO projects(id,name,created_at,updated_at)
                     VALUES('p','课',0,0);
                     INSERT INTO conversations(id,project_id,kind,created_at,updated_at)
                     VALUES('c','p','live',1,1);",
                )?;
                Ok(())
            })
            .unwrap();
        drop(store);
        let migrations = [CORE_MIGRATIONS, MIGRATIONS].concat();
        drop(Store::open_with(&path, &migrations).unwrap());
        let store = Store::open_with(&path, &migrations).unwrap();
        store
            .write_blocking(|tx| {
                let sql = "INSERT INTO memory_items(id,text,type,sources,valid_from,
                           created_at,updated_at)
                           VALUES('m','复习分数','goal',?,1,1,1)";
                assert!(tx.execute(sql, ["[]"]).is_err());
                tx.execute(sql, [r#"["turn"]"#])?;
                tx.execute_batch(
                    "INSERT INTO memory_history VALUES('m',1,'复习分数',2,'edit');
                     UPDATE memory_items SET text='练习分数' WHERE id='m';
                     INSERT INTO memory_episodes(id,conversation_id,project_id,
                     started_at,ended_at,summary_json)
                     VALUES('e','c','p',1,2,'{}');
                     INSERT INTO memory_fts VALUES('episode','e','分数');
                     DELETE FROM conversations WHERE id='c';
                     DELETE FROM memory_items WHERE id='m';",
                )?;
                for table in [
                    "memory_items",
                    "memory_episodes",
                    "memory_history",
                    "memory_fts",
                ] {
                    assert_eq!(
                        tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                            .get::<_, i32>(0))?,
                        0
                    );
                }
                assert_eq!(
                    tx.query_row(
                        "SELECT count(*) FROM changelog WHERE tbl LIKE 'memory_%'",
                        [],
                        |r| r.get::<_, i32>(0)
                    )?,
                    7
                );
                Ok(())
            })
            .unwrap();
    }
    #[test]
    fn no_duplicates_or_dangling_versions() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                assert!(tx
                    .execute(
                        "INSERT INTO memory_history VALUES('missing',1,'x',1,'edit')",
                        []
                    )
                    .is_err());
                Ok(())
            })
            .unwrap();
    }
}
