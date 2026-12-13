//! Superseded rows leave both live indexes. Match their own text, never
//! their successor's rank, profile membership, tags or an unconditional pin.
use super::{fts, Hit, Query};
use rusqlite::{params, Connection};

// Restrict the text scan to retired rows and keep it in SQLite. UNION on
// (origin, next, scope) stops cycles. Every hop must stay in the original
// scope and lead to a visible live row; a deletion breaks the entire path.
const HISTORY: &str = "
WITH RECURSIVE terms(word) AS MATERIALIZED (SELECT value FROM json_each(?1)),
matches AS MATERIALIZED (
    SELECT m.id, m.scope, m.superseded_by, sum(length(word)) AS score, count(*) AS matched
    FROM memory_items m CROSS JOIN terms
    WHERE m.status='superseded' AND m.valid_from<=?2 AND m.valid_to<=?2
      AND (?3 IS NULL OR m.scope IN ('global',?3))
      AND (?4 IS NULL OR m.scope=?4)
      AND (?5 IS NULL OR m.type=?5)
      AND (?6 IS NULL OR m.created_at>=?6) AND (?7 IS NULL OR m.created_at<?7)
      AND instr(lower(m.text),word)>0
    GROUP BY m.id
    ORDER BY score DESC,m.created_at DESC,m.id LIMIT 50
), chain(origin,next,scope) AS (
    SELECT id,superseded_by,scope FROM matches
    UNION
    SELECT c.origin,m.superseded_by,c.scope
    FROM chain c JOIN memory_items m ON m.id=c.next AND m.scope=c.scope
    WHERE m.status='superseded' AND m.valid_from<=?2 AND m.valid_to<=?2
)
SELECT old.id,old.text,old.type,old.scope,old.created_at,m.score,live.text,live.created_at
FROM chain c JOIN matches m ON m.id=c.origin
JOIN memory_items old ON old.id=c.origin
CROSS JOIN memory_items live ON live.id=c.next AND live.scope=c.scope
WHERE live.status IN ('active','pinned') AND live.valid_from<=?2
  AND (live.valid_to IS NULL OR live.valid_to>?2)
  -- A single shared word is weak when only the new item matches more.
  -- Keep multiple direct matches: an abbreviated restatement may omit
  -- an old quantity that the student is asking for.
  AND (m.matched > 1
    OR EXISTS (SELECT 1 FROM terms WHERE instr(lower(old.text),word)>0 AND instr(lower(live.text),word)=0)
    OR NOT EXISTS (SELECT 1 FROM terms WHERE instr(lower(live.text),word)>0 AND instr(lower(old.text),word)=0))
ORDER BY m.score DESC,old.created_at DESC,old.id";

pub(super) fn find(
    c: &Connection,
    q: &Query<'_>,
    since: Option<i64>,
    until: Option<i64>,
) -> rusqlite::Result<Vec<Hit>> {
    // Automatic queries also include the scene and recent turns. Those
    // may rank live items, but cannot summon history by themselves.
    let input = if q.local_context {
        q.text.lines().next().unwrap_or_default()
    } else {
        q.text
    }
    .trim();
    if input.is_empty()
        || !c
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM memory_items WHERE status='superseded')")?
            .query_row([], |row| row.get::<_, bool>(0))?
    {
        return Ok(Vec::new());
    }
    let mut terms = fts::tokens(input);
    terms.truncate(128);
    terms.retain(|w| w.chars().count() > 1 || w.eq_ignore_ascii_case(input));
    terms.sort();
    terms.dedup();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = c.prepare_cached(HISTORY)?;
    let rows = stmt.query_map(
        params![
            serde_json::json!(terms).to_string(),
            q.now,
            q.local_context.then(|| format!("project:{}", q.project)),
            q.only_project.map(|id| format!("project:{id}")),
            q.kind,
            since,
            until
        ],
        |r| {
            Ok(Hit {
                id: r.get(0)?,
                text: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                pinned: false,
                at: r.get(4)?,
                score: r.get(5)?,
                vector: None,
                updated_to: Some((r.get(6)?, r.get(7)?)),
            })
        },
    )?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::super::{compose, recorded_at, search, search_excluding, Query};
    use crate::{
        embedding::DIM,
        llm::tokens::TokenEstimator,
        modules::memory::{database, fts, vectors::Flat},
    };
    use rusqlite::Transaction;

    fn seed(tx: &Transaction<'_>) -> rusqlite::Result<()> {
        // A replacement removes the retired row from both live indexes.
        tx.execute_batch(
            "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status,valid_to,superseded_by)
             VALUES ('current','weekly survey','note','project:p','[1]',4000,4000,4000,'active',NULL,NULL),
                    ('prior','weekly archive','note','project:p','[1]',2000,2000,4000,'superseded',4000,'current'),
                    ('first','食材分析每月四次','note','project:p','[1]',1000,1000,2000,'superseded',2000,'prior');"
        )?;
        fts::index(tx, "item", "current", "weekly survey")
    }

    fn query(text: &str) -> Query<'_> {
        Query {
            text,
            local_context: true,
            project: "p",
            now: 5000,
            limit: 8,
            budget: 2000,
            ..Default::default()
        }
    }

    #[test]
    fn history_has_to_match_the_question_itself() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                let mut index = Flat::default();
                let hits = search(tx, &index, &query("食材分析"))?;
                assert_eq!(hits.len(), 1);
                let old = &hits[0];
                assert_eq!(old.id, "first");
                for text in [old.context_line(), old.line(5000)] {
                    assert!(text.starts_with("[旧记录，记录于 "));
                    assert!(text.contains("食材分析每月四次"));
                    assert!(text.contains("已更新为「weekly survey」"));
                    assert!(text.contains(&recorded_at(1000)) && text.contains(&recorded_at(4000)));
                    assert!(!text.contains("archive"));
                }
                // The second line is still the student's question. The scene
                // and a prior question must not make "archive" eligible.
                let multi = compose("你好\r\n食材分析", "archive", &["archive"]);
                let hits = search(tx, &index, &query(&multi))?;
                assert!(hits.iter().any(|hit| hit.id == "first"));
                assert!(!hits.iter().any(|hit| hit.id == "prior"));
                // Even a stale vector or an unconditional pin cannot pull in its predecessors.
                let vector = [1.; DIM];
                index.upsert("prior".into(), Some(vector));
                tx.execute(
                    "UPDATE memory_items SET status='pinned' WHERE id='current'",
                    [],
                )?;
                for text in [
                    "survey",
                    "weekly survey",
                    "unrelated",
                    &compose("survey", "archive", &["食材分析"]),
                ] {
                    let hits = search(
                        tx,
                        &index,
                        &Query {
                            vector: Some(&vector),
                            ..query(text)
                        },
                    )?;
                    assert_eq!(hits.len(), 1);
                    assert!(hits[0].pinned && hits[0].updated_to.is_none());
                }
                let hits = search(
                    tx,
                    &index,
                    &Query {
                        matches_only: true,
                        ..query("archive")
                    },
                )?;
                assert_eq!(hits[0].id, "prior");
                assert!(!hits[0].pinned);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn only_the_retired_day_matches_and_the_latest_schedule_is_still_visible() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                let old = "每周四去画室上课";
                let new = "画室课挪到周二";
                tx.execute("UPDATE memory_items SET text=? WHERE id='first'", [old])?;
                tx.execute("UPDATE memory_items SET text=? WHERE id='current'", [new])?;
                fts::index(tx, "item", "current", new)?;
                let index = Flat::default();
                let mut q = query("我周四安排了什么？");
                let hits = search(tx, &index, &q)?;
                assert_eq!(hits.len(), 1);
                let line = hits[0].context_for(q.text);
                assert!(line.starts_with("[旧记录，"));
                assert!(line.find(old).unwrap() < line.find(new).unwrap());
                assert!(line.contains("只匹配改期前"));
                for other in ["原来哪天去画室？", "星期二", "哪天上课？\n周四"] {
                    assert!(!hits[0].context_for(other).contains("只匹配改期前"));
                }
                let cost = TokenEstimator::default().text(&line);
                q.budget = cost - 1;
                assert!(search(tx, &index, &q)?.is_empty());
                q.budget = cost;
                assert_eq!(search(tx, &index, &q)?.len(), 1);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn a_shorter_restatement_can_omit_the_requested_detail() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                tx.execute(
                    "UPDATE memory_items SET text='weekly archive notes' WHERE id='current'",
                    [],
                )?;
                tx.execute(
                    "UPDATE memory_items SET text='weekly archive 2 copies' WHERE id='prior'",
                    [],
                )?;
                fts::index(tx, "item", "current", "weekly archive notes")?;
                let hits = search(tx, &Flat::default(), &query("weekly archive notes"))?;
                assert_eq!(hits.len(), 2);
                assert!(hits[1].context_line().contains("2 copies"));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn live_entries_spend_the_budget_before_annotated_history() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                let index = Flat::default();
                let q = query("weekly");
                let hits = search(tx, &index, &q)?;
                assert_eq!(
                    hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
                    ["current", "prior"]
                );
                let est = TokenEstimator::default();
                let total: u64 = hits.iter().map(|h| est.text(&h.context_line())).sum();
                assert_eq!(search(tx, &index, &Query { budget: total, ..q })?.len(), 2);
                for page in [
                    Query {
                        budget: total - 1,
                        ..q
                    },
                    Query { limit: 1, ..q },
                ] {
                    let result = search(tx, &index, &page)?;
                    assert_eq!(result.len(), 1);
                    assert_eq!(result[0].id, "current");
                }
                let next = search(
                    tx,
                    &index,
                    &Query {
                        limit: 1,
                        offset: 1,
                        ..q
                    },
                )?;
                assert_eq!(next[0].id, "prior");
                tx.execute(
                    "UPDATE memory_items SET status='pinned' WHERE id='current'",
                    [],
                )?;
                let pinned = search(tx, &index, &Query { budget: 0, ..q })?;
                assert_eq!(pinned.len(), 1);
                assert!(pinned[0].pinned);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn injected_profile_does_not_spend_recall_slots_or_tokens() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                let ids: Vec<_> = (0..8).map(|n| format!("p{n}")).collect();
                for id in &ids {
                    tx.execute(
                        "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status)
                         VALUES (?1,?1,'goal','project:p','[1]',3000,3000,3000,'pinned')",
                        [id],
                    )?;
                }
                let index = Flat::default();
                let q = query("weekly");
                let profile = ids.iter().map(String::as_str).collect();
                let all = search(tx, &index, &q)?;
                assert_eq!(all.iter().filter(|hit| hit.pinned).count(), 8);
                assert!(!all.iter().any(|hit| hit.id == "prior"));
                let hits = search_excluding(tx, &index, &q, &profile)?;
                assert_eq!(
                    hits.iter().map(|hit| hit.id.as_str()).collect::<Vec<_>>(),
                    ["current", "prior"]
                );
                let est = TokenEstimator::default();
                let total: u64 = hits.iter().map(|hit| est.text(&hit.context_line())).sum();
                let recall = |limit, budget| {
                    search_excluding(tx, &index, &Query { limit, budget, ..q }, &profile)
                };
                assert_eq!(recall(2, total)?.len(), 2);
                for hits in [recall(1, total)?, recall(2, total - 1)?] {
                    assert_eq!(hits.len(), 1);
                    assert_eq!(hits[0].id, "current");
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn deleted_expired_or_cross_scope_successors_break_the_chain() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                seed(tx)?;
                let index = Flat::default();
                let q = query("食材分析");
                for filter in [
                    Query {
                        project: "other",
                        ..q
                    },
                    Query {
                        kind: Some("habit"),
                        ..q
                    },
                    Query {
                        only_project: Some("other"),
                        local_context: false,
                        ..q
                    },
                    Query {
                        since: Some(1500),
                        ..q
                    },
                    Query {
                        until: Some(1000),
                        ..q
                    },
                ] {
                    assert!(search(tx, &index, &filter)?.is_empty());
                }
                for sql in [
                    "UPDATE memory_items SET status='deleted' WHERE id='first'",
                    "UPDATE memory_items SET status='deleted' WHERE id='prior'",
                    "UPDATE memory_items SET status='deleted' WHERE id='current'",
                    "UPDATE memory_items SET valid_to=4500 WHERE id='current'",
                    "UPDATE memory_items SET valid_from=6000 WHERE id='current'",
                    "UPDATE memory_items SET scope='global' WHERE id='current'",
                    "UPDATE memory_items SET scope='project:q' WHERE id='prior'",
                    "UPDATE memory_items SET superseded_by='first' WHERE id='prior'",
                    "UPDATE memory_items SET superseded_by=NULL WHERE id='prior'",
                ] {
                    tx.execute_batch("SAVEPOINT edge")?;
                    tx.execute(sql, [])?;
                    assert!(search(tx, &index, &q)?.is_empty(), "{sql}");
                    tx.execute_batch("ROLLBACK TO edge; RELEASE edge")?;
                }
                tx.execute("UPDATE memory_items SET scope='global'", [])?;
                assert_eq!(search(tx, &index, &q)?.len(), 1);
                assert!(search(
                    tx,
                    &index,
                    &Query {
                        only_project: Some("p"),
                        ..q
                    }
                )?
                .is_empty());
                Ok(())
            })
            .unwrap();
    }
}
