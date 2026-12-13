//! Supplement direct lexical and vector matches with recurring schedules
//! for the student's question. No changes to the stored text or live indexes.
use super::{Connection, Query};
use crate::modules::memory::write::schedule::Recurrence;
use rusqlite::params;
use std::collections::HashSet;

pub(super) fn candidates(
    c: &Connection,
    q: &Query<'_>,
    since: Option<i64>,
    until: Option<i64>,
    profile: &HashSet<&str>,
) -> rusqlite::Result<Vec<String>> {
    // Only chat context expands a query. Neither attachments nor previous
    // turns can qualify it. Explicit memory searches keep their own filters.
    if !q.local_context {
        return Ok(vec![]);
    }
    let Some(question) = Recurrence::question(q.text.lines().next().unwrap_or_default()) else {
        return Ok(vec![]);
    };
    // Parse original phrases, not segmented FTS terms. Weekday aliases
    // and 每天 can be part of longer tokens. Fetch no embedding blobs here.
    let mut stmt = c.prepare_cached(
        "SELECT id,text FROM memory_items
         WHERE status IN ('active','pinned') AND scope IN ('global','project:'||?1)
           AND valid_from<=?2 AND (valid_to IS NULL OR valid_to>?2)
           AND (?3 IS NULL OR scope='project:'||?3) AND (?4 IS NULL OR type=?4)
           AND (?5 IS NULL OR created_at>=?5) AND (?6 IS NULL OR created_at<?6)
           AND (instr(text,'周') OR instr(text,'星期') OR instr(text,'礼拜')
                OR instr(text,'工作日') OR instr(text,'每天'))
         ORDER BY created_at DESC,id",
    )?;
    let mut rows = stmt.query(params![
        q.project,
        q.now,
        q.only_project,
        q.kind,
        since,
        until
    ])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if !profile.contains(id.as_str()) && question.matches(&row.get::<_, String>(1)?) {
            ids.push(id);
            if ids.len() == 50 {
                break;
            }
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::super::{compose, search_excluding, Flat, Query};
    use rusqlite::params;
    use std::collections::HashSet;

    #[test]
    fn expand_within_visible_local_rows_and_the_existing_budget() {
        let (_dir, db) = super::super::super::database();
        db.write_blocking(|tx| {
            // No embeddings or FTS entries. Any result must come from the
            // schedule match and then pass the normal admission checks.
            for (id, text, scope, status, start, end) in [
                ("daily", "每天背单词", "global", "active", 1, None),
                ("mid", "每礼拜三打球", "project:p", "active", 1, None),
                ("week", "工作日练习", "project:p", "active", 1, None),
                ("wrong", "周末看书", "project:p", "active", 1, None),
                ("away", "每天画画", "project:q", "active", 1, None),
                ("gone", "每天打鼓", "project:p", "deleted", 1, None),
                ("early", "每天练字", "project:p", "active", 11, None),
                ("expired", "每天拍照", "project:p", "active", 1, Some(10)),
                ("unspecified", "早上练口算", "project:p", "active", 1, None),
            ] {
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,status,valid_from,valid_to,
                     sources,created_at,updated_at)
                     VALUES(?1,?2,'note',?3,?4,?5,?6,'[1]',1,1)",
                    params![id, text, scope, status, start, end],
                )?;
            }
            let index = Flat::default();
            let query = Query {
                text: "我周三安排了什么",
                project: "p",
                local_context: true,
                now: 10,
                limit: 8,
                budget: 2000,
                ..Query::default()
            };
            let none = HashSet::new();
            let ids = |q: &Query<'_>, profile: &HashSet<&str>| -> rusqlite::Result<_> {
                let mut out = search_excluding(tx, &index, q, profile)?
                    .into_iter()
                    .map(|h| h.id)
                    .collect::<Vec<_>>();
                out.sort();
                Ok(out)
            };
            assert_eq!(ids(&query, &none)?, ["daily", "mid", "week"]);
            assert_eq!(ids(&query, &HashSet::from(["daily"]))?, ["mid", "week"]);
            assert!(ids(&Query { budget: 1, ..query }, &none)?.is_empty());
            assert_eq!(ids(&Query { limit: 1, ..query }, &none)?.len(), 1);
            assert_eq!(
                ids(
                    &Query {
                        text: "星期天做什么",
                        ..query
                    },
                    &none
                )?,
                ["daily", "wrong"]
            );
            let composed = compose("你好", "周三", &["星期五"]);
            assert!(ids(
                &Query {
                    text: &composed,
                    ..query
                },
                &none
            )?
            .is_empty());
            assert!(ids(
                &Query {
                    local_context: false,
                    ..query
                },
                &none
            )?
            .is_empty());
            Ok(())
        })
        .unwrap();
    }
}
