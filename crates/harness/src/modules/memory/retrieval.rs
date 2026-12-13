//! Automatic board and episode context are independent of explicit search.
mod board;
#[cfg(test)]
mod context_tests;
use super::{fts, vectors::Flat};
use crate::{embedding::Vector, llm::tokens::TokenEstimator};
pub use board::{board, board_with_encoder, Board};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeZone};
use rusqlite::{params, Connection, Transaction};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Default)]
pub struct Query<'a> {
    pub text: &'a str,
    pub vector: Option<&'a Vector>,
    pub project: &'a str,
    pub only_project: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub now: i64,
    pub limit: usize,
    pub offset: usize,
    pub budget: u64,
    /// Restrict general search to the current project and global facts.
    pub local_context: bool,
}

pub fn compose(question: &str, scene: &str, recent: &[&str]) -> String {
    // Date filters use the first line, never the scene or recent turns.
    let clipped = |s: &str| s.chars().take(512).collect::<String>();
    std::iter::once(clipped(question).replace(['\r', '\n'], " "))
        .chain(
            std::iter::once(scene)
                .chain(recent.iter().rev().take(2).copied())
                .map(clipped),
        )
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn midnight(date: NaiveDate) -> Option<i64> {
    Some(
        Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
            .earliest()?
            .timestamp_millis(),
    )
}
fn local_date(now: i64) -> Option<NaiveDate> {
    Some(
        DateTime::from_timestamp_millis(now)?
            .with_timezone(&Local)
            .date_naive(),
    )
}

pub fn calendar_line(now: i64) -> Option<String> {
    let date = local_date(now)?;
    let day = super::schedule::weekday_name(date.weekday());
    Some(format!(
        "今天是 {date}，星期{}（本机时间）",
        day.trim_start_matches('周')
    ))
}

pub fn range(text: &str, now: i64) -> Option<(i64, i64)> {
    let today = local_date(now)?;
    let (end, n) = if text.contains("昨天") {
        (today, 1)
    } else if text.contains("上周") || text.contains("上星期") {
        (
            today.checked_sub_days(Days::new(today.weekday().num_days_from_monday().into()))?,
            7,
        )
    } else {
        return None;
    };
    Some((
        midnight(end.checked_sub_days(Days::new(n))?)?,
        midnight(end)?,
    ))
}

#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub id: String,
    pub text: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub scope: String,
    pub pinned: bool,
    pub at: i64,
    pub score: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_to: Option<(String, i64)>,
}
pub fn recorded_at(at: i64) -> String {
    DateTime::from_timestamp_millis(at)
        .map(|d| {
            d.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

impl Hit {
    pub fn context_line(&self) -> String {
        format!("[学习片段 · {}] {}", recorded_at(self.at), self.text)
    }

    pub fn line(&self, now: i64) -> String {
        if let Some((new, when)) = &self.updated_to {
            return format!(
                "[旧记录 · {}] {}（现行记录：{}，{}）",
                recorded_at(self.at),
                self.text,
                new,
                recorded_at(*when)
            );
        }
        let date = recorded_at(self.at);
        let days = now.saturating_sub(self.at).max(0) / 86_400_000;
        let label = match self.kind.as_str() {
            "profile" => "档案",
            "goal" => "目标",
            "preference" => "偏好",
            "habit" => "习惯",
            "weakness" => "薄弱点",
            "strength" => "强项",
            "event" => "事件",
            "note" => "笔记",
            "episode" => "学习片段",
            _ => "记忆",
        };
        format!(
            "[{} · {date} · {days} 天前 · {label}] {}",
            self.id, self.text
        )
    }
}

// On the pinned multilingual-e5-small int8 model the highest nearest neighbour
// across 12 unrelated calibration queries was 0.8637. Round up to the next
// hundredth and allow 0.01 for phrasing / additional context in a tutor query.
// This cutoff only affects semantic candidates. Exact terms still work offline.
const MIN_COSINE: f32 = 0.88;

#[derive(Copy, Clone, Default)]
struct Rank {
    score: f64,
    lexical: bool,
}

// Reciprocal-rank fusion over just the eligible rows. The soft board budget
// has no top-k or minimum cosine: even low-ranked originals can fill space.
fn fuse(
    c: &Connection,
    index: &Flat,
    q: &Query<'_>,
    ids: &[&str],
    limit: Option<usize>,
) -> rusqlite::Result<HashMap<String, Rank>> {
    let mut ranks = HashMap::<String, Rank>::new();
    if ids.is_empty() {
        return Ok(ranks);
    }
    let weight = |i: usize| 1.0 / (61 + i) as f64;
    let terms = fts::terms(q.text);
    if !terms.is_empty() {
        let expr = format!("\"{}\"", terms.join("\" OR \""));
        let mut stmt = c.prepare_cached(
            "SELECT ref_id FROM memory_fts WHERE memory_fts MATCH ?1
             AND ref_id IN (SELECT value FROM json_each(?2))
             ORDER BY rank,ref_id LIMIT ?3",
        )?;
        let hits = stmt.query_map(
            params![
                expr,
                serde_json::json!(ids).to_string(),
                limit.map_or(-1, |n| n as i64)
            ],
            |r| r.get::<_, String>(0),
        )?;
        for (i, id) in hits.enumerate() {
            ranks.insert(
                id?,
                Rank {
                    score: weight(i),
                    lexical: true,
                },
            );
        }
    }
    if let Some(v) = q.vector {
        let hits = index.nearest_among(v, limit.unwrap_or(ids.len()), ids.iter().copied());
        for (i, (id, similarity)) in hits.into_iter().enumerate() {
            if limit.is_some() && similarity < MIN_COSINE {
                break;
            }
            ranks.entry(id).or_default().score += weight(i);
        }
    }
    Ok(ranks)
}

pub fn search(c: &Connection, index: &Flat, q: &Query<'_>) -> rusqlite::Result<Vec<Hit>> {
    lookup(c, index, q, Channel::Search)
}

/// Only past learning episodes may enter this automatically retrieved block.
pub fn episodes(c: &Connection, index: &Flat, q: &Query<'_>) -> rusqlite::Result<Vec<Hit>> {
    lookup(c, index, q, Channel::Episodes)
}

/// An explicit tool query can also inspect versions before the inline one.
pub fn search_tool(c: &Connection, index: &Flat, q: &Query<'_>) -> rusqlite::Result<Vec<Hit>> {
    lookup(c, index, q, Channel::Tool)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Channel {
    Search,
    Episodes,
    Tool,
}

// These predicates are shared by candidate selection and final loading. A
// concurrent delete or conversation move must also be respected on reload.
const ELIGIBLE: &str = "
    SELECT * FROM (
        SELECT id,text,type,scope,status='pinned' AS pin,created_at AS at,importance
        FROM memory_items WHERE status IN ('active','pinned') AND valid_from<=?1
           AND (valid_to IS NULL OR valid_to>?1) AND ?4 IS NOT 'episode'
        UNION ALL
        SELECT e.id,json_remove(e.summary_json,'$.sources'),'episode','project:'||c.project_id,0,e.ended_at,0.5
        FROM memory_episodes e JOIN conversations c ON c.id=e.conversation_id
        WHERE c.deleted=0 AND (?4 IS NULL OR ?4='episode')
    ) WHERE (?2 IS NULL OR scope IN ('global',?2)) AND (?3 IS NULL OR scope=?3)
        AND (?4 IS NULL OR type=?4) AND (?5 IS NULL OR at>=?5) AND (?6 IS NULL OR at<?6)";

fn lookup(
    c: &Connection,
    index: &Flat,
    q: &Query<'_>,
    channel: Channel,
) -> rusqlite::Result<Vec<Hit>> {
    let started = Instant::now();
    let mut query = Query { ..*q };
    if channel == Channel::Episodes {
        query.kind = Some("episode");
        query.only_project = Some(q.project);
    }
    if channel == Channel::Tool {
        query.local_context = q.only_project.is_none();
    }
    if let Some((a, b)) = range(q.text.lines().next().unwrap_or_default(), q.now) {
        query.since.get_or_insert(a);
        query.until.get_or_insert(b);
    }
    let q = &query;
    let local = q.local_context.then(|| format!("project:{}", q.project));
    let strict = q.only_project.map(|p| format!("project:{p}"));
    // Collect only IDs before ranking. An episode's current conversation
    // owns its project, even when the original episode predates a move.
    let mut stmt = c.prepare_cached(&format!("SELECT id FROM ({ELIGIBLE})"))?;
    let pool = stmt
        .query_map(
            params![q.now, local, strict, q.kind, q.since, q.until],
            |r| r.get::<_, String>(0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ids = pool.iter().map(String::as_str).collect::<Vec<_>>();
    let ranks = fuse(c, index, q, &ids, Some(50))?;
    let targets = serde_json::json!(ranks.keys().collect::<Vec<_>>()).to_string();
    let mut stmt = c.prepare_cached(&format!(
        "{ELIGIBLE} AND id IN (SELECT value FROM json_each(?7))"
    ))?;
    let mut hits = stmt
        .query_map(
            params![q.now, local, strict, q.kind, q.since, q.until, targets],
            |r| {
                let id: String = r.get(0)?;
                let scope: String = r.get(3)?;
                let at: i64 = r.get(5)?;
                let kind: String = r.get(2)?;
                let mut score = ranks[&id].score * (0.5 + r.get::<_, f64>(6)?);
                if scope.strip_prefix("project:") == Some(q.project) {
                    score *= 1.2;
                }
                if matches!(kind.as_str(), "event" | "note") {
                    score *=
                        0.5f64.powf(q.now.saturating_sub(at).max(0) as f64 / (90. * 86_400_000.));
                }
                Ok(Hit {
                    id,
                    text: r.get(1)?,
                    kind,
                    scope,
                    pinned: r.get(4)?,
                    at,
                    score,
                    updated_to: None,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    hits.sort_by(|a, b| {
        ranks[&b.id]
            .lexical
            .cmp(&ranks[&a.id].lexical)
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| b.at.cmp(&a.at))
            .then_with(|| a.id.cmp(&b.id))
    });
    if channel == Channel::Tool && q.kind != Some("episode") {
        hits.extend(versions(c, q)?);
    }
    let mut seen = HashSet::new();
    let mut left = q.budget;
    let est = TokenEstimator::default();
    let mut result = Vec::new();
    let mut skip = q.offset;
    for hit in hits {
        if result.len() >= q.limit {
            break;
        }
        let content = hit.text.trim().trim_end_matches(['。', '！', '!']);
        if !seen.insert((hit.scope.clone(), content.to_owned())) && !hit.pinned {
            continue;
        }
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let cost = est.text(&if channel == Channel::Episodes {
            hit.context_line()
        } else {
            hit.line(q.now)
        });
        if cost > left {
            continue;
        }
        left -= cost;
        result.push(hit);
    }
    index.record_search(started.elapsed());
    Ok(result)
}

// Start at a visible live row and follow links backwards within its scope.
// A deleted or expired successor hides the entire older branch. This query
// runs only on explicit tool requests; the automatic block has no such scan.
fn versions(c: &Connection, q: &Query<'_>) -> rusqlite::Result<Vec<Hit>> {
    let terms = fts::terms(q.text);
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt = c.prepare_cached(
        "WITH RECURSIVE chain(root,id,scope) AS (
             SELECT id,id,scope FROM memory_items
             WHERE status IN ('active','pinned') AND valid_from<=?1 AND (valid_to IS NULL OR valid_to>?1)
             AND (scope=?2 OR (?3 AND scope='global'))
             UNION
             SELECT chain.root,m.id,m.scope FROM chain JOIN memory_items m
               ON m.superseded_by=chain.id AND m.scope=chain.scope
             WHERE m.status='superseded' AND m.valid_from<=?1 AND m.valid_to<=?1
         )
         SELECT old.id,old.text,old.type,old.scope,old.created_at,live.text,live.created_at
         FROM chain JOIN memory_items old ON old.id=chain.id JOIN memory_items live ON live.id=chain.root
         WHERE old.id<>live.id AND (?4 IS NULL OR ?4='history' OR old.type=?4)
           AND (?5 IS NULL OR old.created_at>=?5) AND (?6 IS NULL OR old.created_at<?6)
           AND EXISTS(SELECT 1 FROM json_each(?7) WHERE instr(lower(old.text),value)>0 OR instr(lower(live.text),value)>0)
         ORDER BY old.created_at DESC,old.id")?;
    let scope = format!("project:{}", q.only_project.unwrap_or(q.project));
    let rows = stmt.query_map(
        params![
            q.now,
            scope,
            q.only_project.is_none(),
            q.kind,
            q.since,
            q.until,
            serde_json::json!(terms).to_string()
        ],
        |r| {
            Ok(Hit {
                id: r.get(0)?,
                text: r.get(1)?,
                kind: r.get(2)?,
                scope: r.get(3)?,
                at: r.get(4)?,
                updated_to: Some((r.get(5)?, r.get(6)?)),
                pinned: false,
                score: 0.,
            })
        },
    )?;
    rows.collect()
}

pub fn used(tx: &Transaction<'_>, ids: &[String], now: i64) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "UPDATE memory_items
         SET use_count=use_count+1,last_used_at=?
         WHERE id=?
         AND status IN ('active','pinned')",
    )?;
    for id in ids {
        stmt.execute(params![now, id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::DIM;
    use crate::modules::memory::vectors::blob;
    #[test]
    fn unrelated_vectors_and_pins_do_not_pollute_search_and_lexical_hits_win() {
        let (_dir, store) = super::super::database();
        store.write_blocking(|tx| {
            let mut index=Flat::default();
            let mut query=[0.;DIM];
            query[0]=1.;
            for (id, text, score) in [("goal","考试分数目标",0.84_f32),("other","单词计划",0.87_f32)] {
                let mut v=[0.;DIM];
                v[0]=score;
                v[1]=(1.-score*score).sqrt();
                index.upsert(id.into(),Some(v));
                tx.execute("INSERT INTO memory_items(id,text,type,sources,valid_from,created_at,updated_at,scope)
                     VALUES(?1,?2,'note','[1]',1,1,1,'global')",params![id,text])?;
                fts::index(tx,"item",id,text)?;
            }
            tx.execute("UPDATE memory_items SET status='pinned' WHERE id='other'",[])?;
            let q=Query{now:2,limit:5,budget:1000,vector:Some(&query),..Default::default()};
            for text in ["火锅","zzqqxx"] {
                assert!(search(tx,&index,&Query{text,..q})?.is_empty());
            }
            index.upsert("other".into(),Some(query));
            let hits=search(tx,&index,&Query{text:"考试分数",..q})?;
            assert_eq!(hits.iter().map(|h|h.id.as_str()).collect::<Vec<_>>(),["goal","other"]);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn concurrent_lookups_record_on_a_shared_index_even_without_hits() {
        let (_dir, store) = super::super::database();
        let index = super::super::vectors::Index::default();
        let initial = index.read().unwrap();
        assert_eq!(initial.search_ms(), None);
        // The first read guard stays live throughout all the worker lookups.
        // Tracking elapsed time must not require an exclusive index guard.
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let reader = index.read().unwrap();
                    for _ in 0..6 {
                        let q = Query {
                            text: "geometry",
                            limit: 2,
                            ..Default::default()
                        };
                        let hits = store.read(|c| Ok(search(c, &reader, &q)?)).unwrap();
                        assert!(hits.is_empty());
                        assert!(reader
                            .search_ms()
                            .is_some_and(|ms| ms.is_finite() && ms >= 0.0));
                    }
                });
            }
        });
        assert!(initial.search_ms().is_some());
    }

    #[test]
    fn local_and_unscoped_search_follow_the_current_conversation_owner() {
        let (_dir, store) = super::super::database();
        store.write_blocking(|tx| {
            tx.execute_batch(
                "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','数学',0,0),('q','物理',0,0);
                 INSERT INTO conversations(id,project_id,kind,created_at,updated_at) VALUES('c','p','text',0,0),('d','q','text',0,0);
                 INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                 VALUES('here','c','p',1,2,'{}'),('away','d','q',1,2,'{}');
                 INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status)
                 VALUES('profile','档案','habit','global','[1]',1,1,1,'active'),
                       ('foreign','其他笔记','note','project:q','[1]',1,1,1,'pinned');")?;
            for (kind,id) in [("episode","here"),("episode","away"),("item","profile"),("item","foreign")] {
                fts::index(tx,kind,id,"讲义")?;
            }
            tx.execute("UPDATE memory_episodes SET summary_json=? WHERE id='away'", [r#"{"summary":"old"}"#])?;
            let index=Flat::default();
            let ids=|local_context:bool|->rusqlite::Result<Vec<String>> {
                let mut ids:Vec<_>=search(tx,&index,&Query{
                    text:"讲义",project:"p",now:3,limit:10,budget:2000,local_context,
                    ..Default::default()
                })?.into_iter().map(|h|h.id).collect();
                ids.sort();
                Ok(ids)
            };
            assert_eq!(ids(true)?,["here","profile"]);
            assert_eq!(ids(false)?,["away","foreign","here","profile"]);
            // Episodes predate a possible conversation move. Use the owner's
            // current project without rewriting old summaries.
            tx.execute("UPDATE conversations SET project_id='p' WHERE id='d'",[])?;
            assert_eq!(ids(true)?,["away","here","profile"]);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn identical_vectors_keep_distinct_text_with_recent_project_match_first() {
        let (_dir, store) = super::super::database();
        store
            .write_blocking(|tx| {
                let now = 200 * 86_400_000_i64;
                let mut index = Flat::default();
                for (id, project, at) in [("a", "q", now), ("b", "p", 1), ("c", "p", now)] {
                    let v = [1.; DIM];
                    index.upsert(id.into(), Some(v));
                    tx.execute(
                        "INSERT INTO memory_items(id,text,type,sources,valid_from,
                         created_at,updated_at,embedding,scope)
                         VALUES(?1,?1,'event','[1]',1,?3,?3,?4,'project:'||?2)",
                        params![id, project, at, blob(&v)],
                    )?;
                }
                let q = Query {
                    now,
                    project: "p",
                    vector: Some(&[1.; DIM]),
                    budget: 512,
                    limit: 5,
                    ..Default::default()
                };
                let hits = search(tx, &index, &q)?;
                assert_eq!(
                    hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
                    ["c", "a", "b"]
                );
                assert_eq!(
                    search(
                        tx,
                        &index,
                        &Query {
                            until: Some(now),
                            ..q
                        }
                    )?[0]
                        .id,
                    "b"
                );
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn time_and_mixed_recall() {
        let now = midnight(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()).unwrap();
        assert_eq!(range("昨天", now).unwrap().1, now);
        assert_eq!(
            range("上周", now).unwrap().0,
            midnight(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()).unwrap()
        );
        assert_eq!(compose("q", "s", &["a", "b", "c"]), "q\ns\nc\nb");
        let (_dir, store) = super::super::database();
        store
            .write_blocking(move |tx| {
                let mut index = Flat::default();
                let words = [
                    "因式分解",
                    "英语听力",
                    "三角函数",
                    "光合作用",
                    "化学方程式",
                    "机械能",
                    "编程",
                    "分式",
                    "古诗",
                    "概率",
                ];
                for (i, text) in words.iter().enumerate() {
                    let mut v = [0.; DIM];
                    v[i] = 1.;
                    let id = i.to_string();
                    index.upsert(id.clone(), Some(v));
                    tx.execute(
                        "INSERT INTO memory_items(id,text,type,sources,valid_from,
                         created_at,updated_at,embedding,scope)
                         VALUES(?1,?2,'note','[1]',1,?3,?3,?4,'project:p')",
                        params![id, text, now - 1000, blob(&v)],
                    )?;
                    fts::index(tx, "item", &id, text)?;
                }
                let mut found = 0;
                for (i, text) in words.iter().enumerate() {
                    let mut v = [0.; DIM];
                    v[i] = 1.;
                    let q = Query {
                        text,
                        now,
                        vector: Some(&v),
                        project: "p",
                        limit: 5,
                        budget: 1024,
                        ..Default::default()
                    };
                    let hits = search(tx, &index, &q)?;
                    found += usize::from(hits.iter().any(|h| h.id == i.to_string()));
                    assert!(hits[0].line(now).contains("笔记"));
                    used(tx, &[hits[0].id.clone()], now)?;
                    assert!(search(
                        tx,
                        &index,
                        &Query {
                            kind: Some("goal"),
                            ..q
                        }
                    )?
                    .is_empty());
                }
                println!("fixed-vector smoke Recall@5={found}/10");
                assert!(found >= 9);
                tx.execute_batch(
                    "UPDATE memory_items SET status='pinned' WHERE id='0';
                     UPDATE memory_items SET status='deleted' WHERE id='1';",
                )?;
                let hits = search(
                    tx,
                    &index,
                    &Query {
                        now,
                        text: "英语听力",
                        limit: 5,
                        budget: 1024,
                        ..Default::default()
                    },
                )?;
                assert!(hits.is_empty());
                assert_eq!(
                    tx.query_row("SELECT sum(use_count) FROM memory_items", [], |r| r
                        .get::<_, i64>(0))?,
                    10
                );
                Ok(())
            })
            .unwrap();
    }
}
