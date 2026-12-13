//! Write decisions need competing versions, even when their embeddings are nearly identical.
use crate::{
    embedding::Vector,
    modules::memory::{fts, vectors::Flat},
    store::now_ms,
};
use rusqlite::{params, Connection};

#[derive(Clone, Debug, serde::Serialize)]
pub struct Candidate {
    pub id: String,
    pub text: String,
    pub scope: String,
    pub kind: String,
    #[serde(skip)]
    pub revision: i64,
}

// Rank mutable facts within scope. Fuse BM25 and vector ranks like recall, but
// keep distinct IDs. Fuse the top ten of each channel. Only the final
// lookup needs text. CROSS JOIN keeps index probes keyed by a hit's ID.
const FIND: &str = "
WITH eligible AS NOT MATERIALIZED (
    SELECT id,updated_at FROM memory_items
    WHERE status='active' AND scope IN ('global',?1)
      AND valid_from<=?2 AND valid_to IS NULL
), lexical AS (
    SELECT id,rank FROM memory_fts CROSS JOIN eligible ON id=ref_id
    WHERE memory_fts MATCH ?3 AND kind='item'
    ORDER BY rank,id LIMIT 10
), semantic AS (
    SELECT eligible.id,j.key AS pos FROM json_each(?4) j CROSS JOIN eligible ON eligible.id=j.value
    ORDER BY j.key LIMIT 10
), signals AS (
    SELECT id,1.0/(60+row_number() OVER (ORDER BY rank,id)) AS score FROM lexical
    UNION ALL
    SELECT id,1.0/(60+row_number() OVER (ORDER BY pos)) FROM semantic
), fused AS (
    SELECT id,sum(score) AS score FROM signals GROUP BY id
)
SELECT id,text,scope,updated_at,(SELECT count(*) FROM semantic),type
FROM fused JOIN memory_items USING(id)
ORDER BY score DESC,updated_at DESC,id LIMIT 10";

pub(super) fn find(
    c: &Connection,
    index: &Flat,
    text: &str,
    vector: Option<&Vector>,
    project: &str,
) -> rusqlite::Result<Vec<Candidate>> {
    let mut terms = fts::tokens(text);
    terms.truncate(128);
    terms.sort();
    terms.dedup();
    // Tokens are alphanumeric. An empty quoted phrase has no FTS matches.
    let query = format!("\"{}\"", terms.join("\" OR \""));
    let scope = format!("project:{project}");
    let now = now_ms();
    let mut stmt = c.prepare_cached(FIND)?;
    let mut window = 64;
    loop {
        let hits = vector.map(|v| index.nearest(v, window)).unwrap_or_default();
        let ids: Vec<_> = hits.iter().map(|(id, _)| id).collect();
        let mut rows = stmt.query(params![
            scope,
            now,
            query,
            serde_json::json!(ids).to_string()
        ])?;
        let mut candidates = Vec::new();
        let mut eligible = 0;
        while let Some(row) = rows.next()? {
            eligible = row.get::<_, i64>(4)?;
            candidates.push(Candidate {
                id: row.get(0)?,
                text: row.get(1)?,
                scope: row.get(2)?,
                revision: row.get(3)?,
                kind: row.get(5)?,
            });
        }
        // Flat includes episodes and other projects. Widen only when they
        // could have crowded out a local match in a full candidate list.
        if hits.len() < window || eligible >= 10 {
            return Ok(candidates);
        }
        window *= 8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{embedding::DIM, modules::memory::database};

    #[test]
    fn scope_and_validity_precede_the_limit_even_with_a_time_phrase() {
        let (_dir, store) = database();
        store.write_blocking(|tx| {
            tx.execute_batch(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                 VALUES ('old','数学目标','goal','project:p','[1]',1,1,1),
                        ('other','数学目标','goal','project:q','[1]',1,1,90);
                 WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<18)
                 INSERT INTO memory_items(id,text,type,sources,valid_from,created_at,updated_at)
                 SELECT 'g'||n,'习惯'||n,'habit','[1]',1,1,n FROM seq;
                 UPDATE memory_items SET status='pinned' WHERE id='g18';
                 UPDATE memory_items SET valid_to=2 WHERE id='g17';
                 UPDATE memory_items SET valid_from=9223372036854775807 WHERE id='g16';
                 UPDATE memory_items SET status='deleted' WHERE id='g15';",
            )?;
            for id in ["other", "old","g15","g16","g17","g18"] {
                fts::index(tx, "item", id, "数学目标")?;
            }
            let found = find(tx, &Flat::default(), "上周的数学目标", None, "p")?;
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].id, "old");
            assert!(find(tx,&Flat::default(),"完全无关",None,"p")?.is_empty());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn similar_facts_survive_even_below_the_chat_recall_threshold() {
        let (_dir, store) = database();
        store
            .write_blocking(|tx| {
                let mut index = Flat::default();
                let mut query = [0.; DIM];
                query[0] = 1.;
                for i in 0..70 {
                    index.upsert(format!("episode-{i}"), Some(query));
                }
                for i in 1..=14 {
                    let id = format!("m{i}");
                    tx.execute(
                        "INSERT INTO memory_items(id,text,type,sources,valid_from,
                            created_at,updated_at) VALUES(?1,?1,'goal','[1]',1,1,?2)",
                        params![id, i],
                    )?;
                    if i <= 2 {
                        let mut similar = query;
                        similar[1] = 1.;
                        index.upsert(id, Some(similar));
                    }
                }
                let found = find(tx, &index, "新计划", Some(&query), "p")?;
                assert_eq!(found[0].id, "m1");
                assert_eq!(found[1].id, "m2");
                assert_eq!(found[1].revision, 2);
                for i in 3..=14 {
                    index.upsert(format!("m{i}"), Some(query));
                }
                let capped = find(tx, &index, "新计划", Some(&query), "p")?;
                assert_eq!(capped.len(), 10);
                Ok(())
            })
            .unwrap();
    }
}
