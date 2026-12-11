//! The change log (harness.md §3): one row per insert, update or delete in a user
//! table, for cloud sync later. Triggers write it, so no code path can forget to.

use rusqlite::{Connection, Row};

/// A user table and its key column. Every table listed here is logged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logged {
    pub table: &'static str,
    pub key: &'static str,
}

/// The tables of migration 0001 (§3.1).
pub const CORE_TABLES: &[Logged] = &[
    Logged {
        table: "projects",
        key: "id",
    },
    Logged {
        table: "conversations",
        key: "id",
    },
    Logged {
        table: "turns",
        key: "id",
    },
    Logged {
        table: "display_messages",
        key: "id",
    },
    Logged {
        table: "model_messages",
        key: "id",
    },
    Logged {
        table: "attachments",
        key: "id",
    },
    Logged {
        table: "checkpoints",
        key: "id",
    },
    Logged {
        table: "settings_kv",
        key: "key",
    },
];

/// Unix milliseconds, in SQL.
const NOW_MS: &str = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";

/// The triggers that log `table`. Names are checked to be plain identifiers.
pub fn triggers(logged: Logged) -> String {
    let Logged { table: t, key: k } = logged;
    assert!(
        is_identifier(t) && is_identifier(k),
        "not a plain identifier: {t}.{k}"
    );
    let log = |op: &str, row: &str| {
        format!("INSERT INTO changelog (tbl, row_id, op, at) VALUES ('{t}', {row}.{k}, '{op}', {NOW_MS});")
    };
    // One trigger per event: SQLite does not promise an order between triggers. A key
    // change logs the old key as deleted, then the new one as updated.
    let rekey = format!(
        "INSERT INTO changelog (tbl, row_id, op, at) \
         SELECT '{t}', OLD.{k}, 'delete', {NOW_MS} WHERE OLD.{k} IS NOT NEW.{k};"
    );
    format!(
        "CREATE TRIGGER {t}_log_insert AFTER INSERT ON {t} BEGIN {} END;\n\
         CREATE TRIGGER {t}_log_update AFTER UPDATE ON {t} BEGIN {rekey} {} END;\n\
         CREATE TRIGGER {t}_log_delete AFTER DELETE ON {t} BEGIN {} END;\n",
        log("insert", "NEW"),
        log("update", "NEW"),
        log("delete", "OLD"),
    )
}

fn is_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// What happened to a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Insert,
    Update,
    Delete,
}

impl Op {
    fn parse(op: &str) -> Option<Op> {
        match op {
            "insert" => Some(Op::Insert),
            "update" => Some(Op::Update),
            "delete" => Some(Op::Delete),
            _ => None,
        }
    }
}

/// One change log row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub seq: i64,
    pub table: String,
    pub row_id: String,
    pub op: Op,
    /// Unix milliseconds.
    pub at: i64,
}

impl Change {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Change> {
        let op: String = row.get(3)?;
        Ok(Change {
            seq: row.get(0)?,
            table: row.get(1)?,
            row_id: row.get(2)?,
            op: Op::parse(&op).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    3,
                    rusqlite::types::Type::Text,
                    format!("unknown op {op}").into(),
                )
            })?,
            at: row.get(4)?,
        })
    }
}

/// Changes after `seq`, oldest first, at most `limit`.
pub fn since(conn: &Connection, seq: i64, limit: u32) -> rusqlite::Result<Vec<Change>> {
    let mut statement = conn.prepare_cached(
        "SELECT seq, tbl, row_id, op, at FROM changelog WHERE seq > ?1 ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map((seq, limit), Change::from_row)?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "not a plain identifier")]
    fn odd_names_are_refused() {
        triggers(Logged {
            table: "x; DROP TABLE projects",
            key: "id",
        });
    }
}
