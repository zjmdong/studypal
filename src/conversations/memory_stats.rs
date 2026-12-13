//! Only aggregates and projected coordinates cross the WebView boundary.
use super::*;
use chrono::{Local, NaiveDate, TimeZone};
use modules::memory::{
    projection::{project, Sample},
    vectors::decode,
};
use std::sync::Mutex;

type Point = (f64, f64, f64, bool);

#[derive(Default)]
pub(super) struct Cache {
    snapshot: Mutex<Option<Snapshot>>,
}

struct Snapshot {
    revision: i64,
    day: NaiveDate,
    computed: i64,
    expires: Option<i64>,
    points: Vec<Point>,
}

fn local_day(ms: i64) -> Option<NaiveDate> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|date| date.date_naive())
}

#[derive(Serialize)]
pub struct Stats {
    items: usize,
    conversations: i64,
    week: usize,
    growth: [usize; 30],
    vectors: usize,
    today: usize,
    search_ms: Option<f64>,
    db_bytes: u64,
}

fn database_bytes(dir: &Path) -> DbResult<u64> {
    let mut size = fs::metadata(dir.join("studypal.db"))?.len();
    match fs::metadata(dir.join("studypal.db-wal")) {
        Ok(wal) => size += wal.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(size)
}

fn visit_vectors(
    c: &Connection,
    now: i64,
    mut visit: impl FnMut(studypal_harness::embedding::Vector, bool),
) -> DbResult<()> {
    let mut q = c.prepare(
        "SELECT d.added_at, CASE d.kind WHEN 'item' THEN m.embedding ELSE e.embedding END
         FROM vector_dates d
         LEFT JOIN memory_items m ON d.kind='item' AND d.id=m.id
         LEFT JOIN memory_episodes e ON d.kind='episode' AND d.id=e.id
         WHERE (m.status IN ('active','pinned') AND m.valid_from<=?1
                AND (m.valid_to IS NULL OR m.valid_to>?1) AND m.embed_model=?2)
            OR e.embed_model=?2
         ORDER BY d.kind,d.id",
    )?;
    let day = local_day(now);
    let mut rows = q.query(params![now, crate::embedding::VERSION])?;
    while let Some(row) = rows.next()? {
        if let Some(v) = decode(&row.get::<_, Vec<u8>>(1)?) {
            visit(v, local_day(row.get(0)?) == day);
        }
    }
    Ok(())
}

fn statistics(c: &Connection, dir: &Path, now: i64, search_ms: Option<f64>) -> DbResult<Stats> {
    let tx = c.unchecked_transaction()?;
    let mut stats = Stats {
        items: 0,
        conversations: 0,
        week: 0,
        growth: [0; 30],
        vectors: 0,
        today: 0,
        search_ms,
        db_bytes: database_bytes(dir)?,
    };
    let day = local_day(now).ok_or_else(invalid)?;
    let mut q = tx.prepare(
        "SELECT created_at FROM memory_items
         WHERE status IN ('active','pinned') AND valid_from<=?1
           AND (valid_to IS NULL OR valid_to>?1)",
    )?;
    for row in q.query_map([now], |r| r.get(0))? {
        stats.items += 1;
        if let Some(created) = local_day(row?) {
            let age = day.signed_duration_since(created).num_days();
            if (0..7).contains(&age) {
                stats.week += 1;
            }
            if age >= 0 {
                stats.growth[29 - age.min(29) as usize] += 1;
            }
        }
    }
    for i in 1..30 {
        stats.growth[i] += stats.growth[i - 1];
    }
    stats.conversations = tx.query_row(
        "SELECT count(DISTINCT t.conversation_id)
         FROM memory_items m, json_each(m.sources) s
         JOIN turns t ON t.id=s.value
         WHERE m.status IN ('active','pinned') AND m.valid_from<=?1
           AND (m.valid_to IS NULL OR m.valid_to>?1)",
        [now],
        |r| r.get(0),
    )?;
    visit_vectors(&tx, now, |_, today| {
        stats.vectors += 1;
        stats.today += usize::from(today);
    })?;
    Ok(stats)
}

impl Cache {
    fn points(&self, c: &Connection, now: i64, available: bool) -> DbResult<Vec<Point>> {
        if !available {
            return Ok(Vec::new());
        }
        // Serialize card requests only. No search/index lock is held during PCA.
        let mut state = self.snapshot.lock().unwrap_or_else(|p| p.into_inner());
        let day = local_day(now).ok_or_else(invalid)?;
        let tx = c.unchecked_transaction()?;
        let revision = tx.query_row("SELECT revision FROM projection_version", [], |r| r.get(0))?;
        if let Some(hit) = state.as_ref().filter(|v| {
            v.revision == revision
                && v.day == day
                && v.computed <= now
                && v.expires.is_none_or(|until| now < until)
        }) {
            return Ok(hit.points.clone());
        }
        let expires = tx.query_row(
            "SELECT min(boundary) FROM (
                 SELECT valid_from AS boundary FROM memory_items WHERE valid_from>?1
                 UNION ALL
                 SELECT valid_to FROM memory_items WHERE valid_to>?1
             )",
            [now],
            |r| r.get(0),
        )?;
        let mut rows = Vec::new();
        visit_vectors(&tx, now, |v, today| {
            rows.push(Sample {
                vector: v.to_vec(),
                today,
            })
        })?;
        tx.commit()?;
        let points = project(rows);
        *state = Some(Snapshot {
            revision,
            day,
            computed: now,
            expires,
            points: points.clone(),
        });
        Ok(points)
    }
}

#[tauri::command]
pub async fn memory_stats(db: State<'_, Database>) -> Cmd<Stats> {
    let db = db.db().await?;
    let index = db.vectors.clone();
    let dir = db.files.parent().ok_or(STORAGE_ERROR)?.to_owned();
    db.read(move |c| {
        let median = index.read().unwrap_or_else(|p| p.into_inner()).search_ms();
        statistics(c, &dir, now_ms(), median)
    })
    .await
}

#[derive(Serialize)]
pub struct Points {
    points: Vec<Point>,
}

#[tauri::command]
pub async fn memory_points(db: State<'_, Database>) -> Cmd<Points> {
    let db = db.db().await?;
    let cache = db.projection.clone();
    db.read(move |c| {
        let available = crate::embedding::current().is_some();
        Ok(Points {
            points: cache.points(c, now_ms(), available)?,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use modules::memory::vectors::blob;
    use serde_json::json;
    use std::time::Instant;
    use studypal_harness::embedding::DIM;

    fn insert(tx: &Transaction<'_>, id: &str, created: i64) -> DbResult<()> {
        tx.execute(
            "INSERT INTO memory_items(
                 id,text,type,sources,valid_from,created_at,updated_at,embedding,embed_model
             )
             VALUES (?1,'private','note','[\"turn\"]',0,?2,?2,?3,?4)",
            params![id, created, blob(&[1.; DIM]), crate::embedding::VERSION],
        )?;
        Ok(())
    }

    #[test]
    fn calendar_counts_and_snapshot_are_local_and_respect_removal() {
        let temp = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(temp.path()).unwrap();
        let now = now_ms();
        let cache = &db.projection;
        let stats = || {
            db.store
                .read(|c| statistics(c, temp.path(), now, None))
                .unwrap()
        };
        let points = |time, available| db.store.read(|c| cache.points(c, time, available)).unwrap();
        let empty = stats();
        assert_eq!(empty.growth, [0; 30]);
        assert!(empty.search_ms.is_none());
        assert!(points(now, true).is_empty());
        db.store
            .write_blocking(move |tx| {
                tx.execute_batch(
                    "INSERT INTO projects(id,name,created_at,updated_at) VALUES ('p','Math',1,1);
                 INSERT INTO conversations(id,project_id,title,kind,created_at,updated_at)
                 VALUES ('c','p','Class','live',1,1);
                 INSERT INTO turns(id,conversation_id,seq,started_at) VALUES ('turn','c',1,1);",
                )?;
                insert(tx, "one", 0)?;
                tx.execute("UPDATE vector_dates SET added_at=?", [now])?;
                Ok(())
            })
            .unwrap();
        assert!(points(now, false).is_empty());
        assert_eq!(points(now, true), vec![(0., 0., 0., true)]);
        assert_eq!(stats().growth, [1; 30]);
        db.store.write_blocking(move|tx|{
            insert(tx,"two",now)?;
            insert(tx,"retired",now)?;
            tx.execute("UPDATE memory_items SET status='superseded' WHERE id='retired'",[])?;
            tx.execute("UPDATE memory_items SET status='pinned',valid_to=? WHERE id='two'",[now+10])?;
            tx.execute(
                "INSERT INTO memory_episodes(
                     id,conversation_id,project_id,started_at,ended_at,summary_json,embedding,embed_model
                 )
                 VALUES ('ep','c','p',1,2,'{}',?1,?2)",
                params![blob(&[1.;DIM]),crate::embedding::VERSION],
            )?;
            tx.execute("UPDATE vector_dates SET added_at=CASE id WHEN 'ep' THEN 0 ELSE ? END",[now])?;
            tx.execute("INSERT OR REPLACE INTO settings_kv VALUES ('memory.enabled','false')",[])?;
            Ok(())
        }).unwrap();
        let s = stats();
        assert_eq!(
            (s.items, s.conversations, s.week, s.vectors, s.today),
            (2, 1, 1, 3, 2)
        );
        assert_eq!(s.growth[28..], [1, 2]);
        assert_eq!(s.db_bytes, database_bytes(temp.path()).unwrap());
        let first = points(now, true);
        assert_eq!(first, points(now, true));
        assert_eq!(first.len(), 3);
        let rendered = json!(Points { points: first });
        assert_eq!(rendered["points"][0].as_array().unwrap().len(), 4);
        assert!(!rendered.to_string().contains("private"));
        assert_eq!(points(now + 10, true).len(), 2);
        db.store
            .write_blocking(|tx| {
                tx.execute(
                    "UPDATE memory_items SET status='deleted' WHERE id='one'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(points(now + 11, true).len(), 1);
        db.store
            .write_blocking(|tx| {
                tx.execute_batch("DELETE FROM memory_items; DELETE FROM memory_episodes;")?;
                let n: i64 = tx.query_row("SELECT count(*) FROM vector_dates", [], |r| r.get(0))?;
                assert_eq!(n, 0);
                Ok(())
            })
            .unwrap();
        assert!(points(now + 12, true).is_empty());
        assert_eq!(stats().vectors, 0);
    }

    #[test]
    fn snapshot_5000_vectors() {
        let temp = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(temp.path()).unwrap();
        db.store
            .write_blocking(move |tx| {
                let mut insert = tx.prepare(
                    "INSERT INTO memory_items(
                     id,text,type,sources,valid_from,created_at,updated_at,embedding,embed_model
                 )
                 VALUES (?1,'x','note','[1]',0,1,1,?2,?3)",
                )?;
                for i in 0..5000 {
                    let v = std::array::from_fn(|j| ((i + 3) * (j + 7) % 997) as f32 - 498.);
                    insert.execute(params![
                        format!("id-{i}"),
                        blob(&v),
                        crate::embedding::VERSION
                    ])?;
                }
                Ok(())
            })
            .unwrap();
        db.store
            .read(|c| {
                let now = now_ms();
                let start = Instant::now();
                let stats = statistics(c, temp.path(), now, None)?;
                let stats_time = start.elapsed();
                assert_eq!(stats.vectors, 5000);
                let start = Instant::now();
                let points = db.projection.points(c, now, true)?;
                let cold = start.elapsed();
                assert_eq!(points.len(), 600);
                let start = Instant::now();
                assert_eq!(points, db.projection.points(c, now, true)?);
                let warm = start.elapsed();
                eprintln!(
                    "5000 x {DIM}: statistics={stats_time:?}, cold={cold:?}, cached={warm:?}"
                );
                Ok(())
            })
            .unwrap();
    }
}
