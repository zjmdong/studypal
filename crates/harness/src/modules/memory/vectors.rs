//! Keep normalized vectors contiguous. Only hit ids cross the search boundary.
use crate::{
    embedding::{normalize, Embedder, Input, Vector, DIM},
    store::{Result, Store},
};
use rusqlite::{params, Connection};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

const SEARCH_WINDOW: usize = 20;

pub fn blob(v: &Vector) -> Vec<u8> {
    v.iter().flat_map(|n| n.to_le_bytes()).collect()
}
pub fn decode(bytes: &[u8]) -> Option<Vector> {
    if bytes.len() != DIM * 4 {
        return None;
    }
    let mut result = [0.; DIM];
    for (slot, b) in result.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *slot = f32::from_le_bytes(*b);
    }
    normalize(&mut result).ok()?;
    Some(result)
}

#[inline]
pub fn cosine(a: &Vector, b: &Vector) -> f32 {
    let mut lanes = [0.; 16];
    for (x, y) in a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0) {
        for j in 0..16 {
            lanes[j] += x[j] * y[j];
        }
    }
    lanes.iter().sum()
}

#[derive(Default)]
pub struct Flat {
    ids: Vec<String>,
    positions: std::collections::HashMap<String, usize>,
    data: Vec<Vector>,
    // A lookup holds a shared index lock. Never promote it to a write lock
    // just to append timing data. Keep only durations, never query text.
    searches: Mutex<VecDeque<Duration>>,
}
pub type Index = Arc<RwLock<Flat>>;

impl Flat {
    pub fn load(c: &Connection, version: &str) -> Result<Self> {
        let mut index = Self::default();
        let mut stmt = c.prepare(
            "SELECT id, embedding FROM memory_items
             WHERE status IN ('active', 'pinned') AND embed_model = ?1
             UNION ALL
             SELECT id, embedding
             FROM memory_episodes
             WHERE embed_model = ?1",
        )?;
        let mut rows = stmt.query([version])?;
        while let Some(row) = rows.next()? {
            if let Some(v) = row.get::<_, Option<Vec<u8>>>(1)?.and_then(|v| decode(&v)) {
                let id: String = row.get(0)?;
                index.positions.insert(id.clone(), index.ids.len());
                index.ids.push(id);
                index.data.push(v);
            }
        }
        Ok(index)
    }
    pub(super) fn record_search(&self, elapsed: Duration) {
        let mut samples = self.searches.lock().unwrap_or_else(|p| p.into_inner());
        if samples.len() == SEARCH_WINDOW {
            samples.pop_front();
        }
        samples.push_back(elapsed);
    }

    /// Median of the most recent completed lookups on this index, in milliseconds.
    /// Sort a local copy so readers never hold the timing lock while computing it.
    pub fn search_ms(&self) -> Option<f64> {
        let mut samples: Vec<_> = self
            .searches
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .copied()
            .collect();
        if samples.is_empty() {
            return None;
        }
        samples.sort_unstable();
        let lower = samples[(samples.len() - 1) / 2].as_secs_f64();
        let upper = samples[samples.len() / 2].as_secs_f64();
        Some((lower + upper) * 500.0)
    }

    pub fn upsert(&mut self, id: String, v: Option<Vector>) {
        if let Some(i) = self.positions.remove(&id) {
            self.ids.swap_remove(i);
            self.data.swap_remove(i);
            if i < self.ids.len() {
                self.positions.insert(self.ids[i].clone(), i);
            }
        }
        if let Some(mut unit) = v {
            if normalize(&mut unit).is_ok() {
                self.positions.insert(id.clone(), self.ids.len());
                self.ids.push(id);
                self.data.push(unit);
            }
        }
    }
    pub fn nearest(&self, q: &Vector, k: usize) -> Vec<(String, f32)> {
        self.nearest_in(q, k, 0..self.data.len())
    }

    // Select the eligible channel before ranking. Unrelated projects,
    // episodes and mandatory items cannot consume its candidate slots.
    pub(super) fn nearest_among<'a>(
        &self,
        q: &Vector,
        k: usize,
        ids: impl Iterator<Item = &'a str>,
    ) -> Vec<(String, f32)> {
        self.nearest_in(q, k, ids.filter_map(|id| self.positions.get(id).copied()))
    }

    fn nearest_in(
        &self,
        q: &Vector,
        k: usize,
        positions: impl Iterator<Item = usize>,
    ) -> Vec<(String, f32)> {
        let mut unit = *q;
        if k == 0 || normalize(&mut unit).is_err() {
            return vec![];
        }
        let mut scores: Vec<_> = positions
            .map(|i| (i, cosine(&unit, &self.data[i])))
            .collect();
        let cmp =
            |a: &(usize, f32), b: &(usize, f32)| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0));
        if scores.len() > k {
            scores.select_nth_unstable_by(k, cmp);
            scores.truncate(k);
        }
        scores.sort_unstable_by(cmp);
        scores
            .into_iter()
            .map(|(i, s)| (self.ids[i].clone(), s))
            .collect()
    }
}

/// Run on a background thread. A concurrent edit must win over an older encoding.
pub fn rebuild(store: &Store, index: &Index, model: &dyn Embedder) -> anyhow::Result<usize> {
    let version = model.version();
    struct Pending {
        id: String,
        text: String,
        episode: bool,
    }
    let pending = store.read(|c| {
        let mut q = c.prepare(
            "SELECT id, text, 0 FROM memory_items
             WHERE embedding IS NULL OR embed_model IS NOT ?1
             UNION ALL
             SELECT id, summary_json, 1 FROM memory_episodes
             WHERE embedding IS NULL OR embed_model IS NOT ?1",
        )?;
        let rows = q.query_map([version], |r| {
            Ok(Pending {
                id: r.get(0)?,
                text: r.get(1)?,
                episode: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let mut count = 0;
    for Pending { id, text, episode } in pending {
        if !store.read(|c| Ok(super::write::enabled(c)?))? {
            break;
        }
        // Keep the original JSON for the optimistic update below. The vector
        // must encode the same plain text as the initial episode write.
        let passage;
        let input = if episode {
            let Ok(summary) = serde_json::from_str::<super::episodes::Episode>(&text) else {
                continue;
            };
            passage = summary.embedding_text();
            &passage
        } else {
            &text
        };
        let mut v = model.encode(Input::Passage, input)?;
        normalize(&mut v)?;
        let version = version.to_string();
        let key = id.clone();
        let updated = store.write_blocking(move |tx| {
            if !super::write::enabled(tx)? {
                return Ok(None);
            }
            let sql = if episode {
                "UPDATE memory_episodes SET embedding=?, embed_model=?
                 WHERE id=? AND summary_json=?"
            } else {
                "UPDATE memory_items SET embedding=?, embed_model=?
                 WHERE id=? AND text=?"
            };
            if tx.execute(sql, params![blob(&v), version, id, text])? == 0 {
                return Ok(None);
            }
            Ok(Some(
                episode
                    || tx.query_row(
                        "SELECT status IN ('active','pinned')
                         FROM memory_items
                         WHERE id=?",
                        [id],
                        |r| r.get(0),
                    )?,
            ))
        })?;
        if let Some(visible) = updated {
            index
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .upsert(key, visible.then_some(v));
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Model(&'static str);
    impl Embedder for Model {
        fn version(&self) -> &str {
            self.0
        }
        fn encode(&self, _: Input, _: &str) -> anyhow::Result<Vector> {
            Ok([1.; DIM])
        }
    }

    #[test]
    fn search_median_is_fractional_bounded_and_local_to_the_index() {
        let index = Flat::default();
        assert_eq!(index.search_ms(), None);
        let check = |ms: f64| {
            assert!((index.search_ms().unwrap() - ms).abs() < 1e-9);
        };
        index.record_search(Duration::from_micros(125));
        check(0.125);
        index.record_search(Duration::from_micros(250));
        check(0.1875);
        index.record_search(Duration::from_secs(1));
        check(0.25);
        // The last 20 samples evict all three initial values. Reading the
        // median must not reorder the history used to evict the oldest.
        for n in (1..=20).rev() {
            index.record_search(Duration::from_millis(n));
        }
        check(10.5);
        index.record_search(Duration::ZERO);
        check(9.5);
        assert_eq!(Flat::default().search_ms(), None);
        assert_eq!(index.searches.lock().unwrap().len(), SEARCH_WINDOW);
    }

    #[test]
    fn reloads_only_current_embeddings_and_refreshes_on_change() {
        let (_dir, store) = super::super::database();
        store
            .write_blocking(|tx| {
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,sources,valid_from,
                     created_at,updated_at)
                     VALUES('one','代数','goal','[1]',1,1,1)",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let index = Index::default();
        let toggle = |enabled: bool| {
            store
                .write_blocking(move |tx| {
                    tx.execute(
                        "INSERT OR REPLACE INTO settings_kv VALUES ('memory.enabled', ?)",
                        [enabled.to_string()],
                    )?;
                    Ok(())
                })
                .unwrap();
        };
        toggle(false);
        assert_eq!(rebuild(&store, &index, &Model("1")).unwrap(), 0);
        assert!(index.read().unwrap().ids.is_empty());
        toggle(true);
        assert_eq!(rebuild(&store, &index, &Model("1")).unwrap(), 1);
        assert_eq!(rebuild(&store, &index, &Model("1")).unwrap(), 0);
        let load = |m: &str| store.read(|c| Flat::load(c, m)).unwrap();
        assert_eq!(load("1").nearest(&[1.; DIM], 10)[0].0, "one");
        assert!(load("2").data.is_empty());
        assert_eq!(rebuild(&store, &index, &Model("2")).unwrap(), 1);
        assert!(load("1").data.is_empty());
        assert_eq!(load("2").ids.len(), 1);
        assert!(decode(&[0; 10]).is_none());
        assert!(decode(&[0; DIM * 4]).is_none());
    }

    #[test]
    #[ignore = "run on a release build to measure local latency"]
    fn bench_50k() {
        let mut flat = Flat::default();
        let mut seed = 4_u32;
        for i in 0..50_000 {
            let mut vector = std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed as i32 as f32
            });
            normalize(&mut vector).unwrap();
            flat.data.push(vector);
            flat.ids.push(i.to_string());
        }
        let mut samples = vec![];
        for i in 0..41 {
            let now = std::time::Instant::now();
            let hits = flat.nearest(&flat.data[i * 100], 50);
            let us = now.elapsed().as_micros();
            assert_eq!(hits[0].0, (i * 100).to_string());
            if i > 0 {
                samples.push(us);
            }
        }
        samples.sort();
        println!(
            "50k x 384 top50, us p50={} p95={} max={}",
            samples[20], samples[37], samples[39]
        );
    }
}
