//! Run with STUDYPAL_E5_FIXTURE pointing to the pinned tokenizer and model files.
//! cargo test --locked -p studypal real_memory_retrieval -- --ignored --nocapture
//! The desktop app supplies the native encoder. No external service is contacted.
#[path = "retrieval_pairs.rs"]
mod retrieval_pairs;
use super::{verified, LocalModel, FILES};
use anyhow::{ensure, Result};
use chrono::NaiveDate;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashSet, path::PathBuf, time::Instant};
use studypal_harness::{
    embedding::{Embedder, Input},
    llm::tokens::TokenEstimator,
    modules::memory::{
        fts,
        retrieval::{compose, midnight, search, Query},
        vectors::{self, Index},
        MIGRATIONS,
    },
    store::{Store, CORE_MIGRATIONS},
};

#[derive(Deserialize)]
struct Fact {
    id: String,
    project: String,
    kind: String,
    week: usize,
    text: String,
    replaces: Option<String>,
}

#[derive(Deserialize)]
struct Case {
    text: String,
    project: String,
    relevant: Vec<String>,
    split: String,
}

// Hold the saved memories fixed to isolate retrieval from model generation.
// The four batches are dated on Wednesdays. Query on Thursday of the last week,
// so 昨天 and 上周 select weeks 4 and 3 in the host's local timezone.
fn seed(store: &Store) -> Result<usize> {
    let facts: Vec<Fact> = serde_json::from_str(include_str!("facts.json"))?;
    let old: HashSet<_> = facts.iter().filter_map(|f| f.replaces.clone()).collect();
    let weeks = [(11, 18), (11, 25), (12, 2), (12, 9)];
    Ok(store.write_blocking(move |tx| {
        let mut n = 0;
        for fact in facts {
            if old.contains(&fact.id) {
                continue;
            }
            let (month, day) = weeks[fact.week-1];
            let at = midnight(NaiveDate::from_ymd_opt(2026,month,day).unwrap()).unwrap();
            let scope = match fact.kind.as_str() {
                "profile" | "preference" | "habit" => "global".into(),
                _ => format!("project:{}",fact.project),
            };
            tx.execute(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,json_array(?1),?5,?5,?5)",
                params![fact.id,fact.text,fact.kind,scope,at],
            )?;
            fts::index(tx, "item", &fact.id, &fact.text)?;
            n+=1;
        }
        Ok(n)
    })?)
}

#[derive(Default)]
struct Metrics {
    positives: usize,
    negatives: usize,
    recall: f64,
    rr: f64,
    precision: f64,
    empty: usize,
    returned: usize,
    latency: Vec<f64>,
    profile: u64,
    recall_tokens: u64,
}

impl Metrics {
    fn observe(&mut self, expected: &[String], found: &[&str], ms: f64) {
        self.latency.push(ms);
        self.returned += found.len();
        if expected.is_empty() {
            self.negatives += 1;
            self.empty += usize::from(found.is_empty());
            return;
        }
        self.positives += 1;
        let mut correct = 0;
        for (rank, id) in found.iter().take(5).enumerate() {
            if expected.iter().any(|label| label == *id) {
                if correct == 0 {
                    self.rr += 1. / (rank + 1) as f64;
                }
                correct += 1;
            }
        }
        self.recall += correct as f64 / expected.len() as f64;
        self.precision += correct as f64 / 5.;
    }

    fn report(mut self, mode: &str) {
        self.latency.sort_by(f64::total_cmp);
        let n = self.latency.len();
        let pos = self.positives as f64;
        // Macro-average ranking over answerable queries. An empty ground truth
        // is scored separately. Short result lists still divide by 5 for P@5.
        println!(
            "{}",
            json!({
                "summary":mode, "positive_trials":self.positives, "negative_trials":self.negatives,
                "recall_at_5":self.recall/pos, "mrr_at_5":self.rr/pos,
                "precision_at_5":self.precision/pos, "unrelated_empty":self.empty as f64/self.negatives as f64,
                "mean_results":self.returned as f64/n as f64,
                "mean_profile_tokens": self.profile as f64/n as f64,
                "mean_recall_tokens": self.recall_tokens as f64/n as f64,
                "mean_injected_tokens":(self.profile+self.recall_tokens) as f64/n as f64,
                "median_ms":(self.latency[(n-1)/2]+self.latency[n/2])/2.,
                "p95_ms":self.latency[(n*95).div_ceil(100)-1],
            })
        );
    }
}

#[test]
#[ignore = "uses the pinned multilingual-e5-small int8 model"]
fn real_memory_retrieval() -> Result<()> {
    let path = PathBuf::from(std::env::var_os("STUDYPAL_E5_FIXTURE").expect("STUDYPAL_E5_FIXTURE"));
    for (name, size, hash) in FILES {
        ensure!(
            verified(&path.join(name.rsplit('/').next().unwrap()), size, hash)?,
            "missing or incorrect model file {name}"
        );
    }
    let model = LocalModel::open(&path)?;
    let dir = tempfile::tempdir()?;
    let store = Store::open_with(
        dir.path().join("test.db"),
        &[CORE_MIGRATIONS, MIGRATIONS].concat(),
    )?;
    let count = seed(&store)?;
    let index = Index::default();
    ensure!(vectors::rebuild(&store, &index, &model)? == count);
    let index = index.read().unwrap();
    let cases: Vec<Case> = serde_json::from_str(include_str!("queries.json"))?;
    let now = midnight(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()).unwrap();
    // Calibration rows are disjoint from reported tests. Compare the initial
    // P90 candidate with a more conservative ceiling plus a 0.01 margin.
    let mut peaks = Vec::new();
    for c in cases.iter().filter(|c| c.split == "calibration") {
        ensure!(c.relevant.is_empty());
        let v = model.encode(Input::Query, &c.text)?;
        let peak = index.nearest(&v, 1).pop().unwrap();
        peaks.push(peak.1);
        println!("{}", json!({"calibration":c.text,"nearest":peak}));
    }
    peaks.sort_by(f32::total_cmp);
    let p90 = peaks[(peaks.len() * 90).div_ceil(100) - 1];
    println!(
        "{}",
        json!({"model":model.version(),"items":count,"negative_p90":p90,
        "p90_candidate":((p90*1000.).floor()+1.)/1000.,
        "negative_max":peaks.last(), "suggested_cutoff":((peaks.last().unwrap()*100.).ceil()+1.)/100.})
    );

    let mut question = Metrics::default();
    let mut board = Metrics::default();
    measure(
        &store,
        &model,
        &index,
        now,
        &cases,
        &mut question,
        &mut board,
    )?;
    question.report("question");
    board.report("board");
    retrieval_pairs::measure_pairs(&model, now)
}

fn measure(
    store: &Store,
    model: &LocalModel,
    index: &vectors::Flat,
    now: i64,
    cases: &[Case],
    question: &mut Metrics,
    board: &mut Metrics,
) -> Result<()> {
    // Simulate a new question with no prior context, plus unscoped board search.
    // Keep each path's own project boost and result limit. Time includes query
    // encoding and the full shared retrieval function, excluding diagnostics.
    for mode in ["question", "board"] {
        let metrics = if mode == "question" {
            &mut *question
        } else {
            &mut *board
        };
        for trial in 1..=3 {
            for c in cases.iter().filter(|c| c.split != "calibration") {
                let split = &c.split;
                let (text, project, limit, budget) = if mode == "question" {
                    (compose(&c.text, "", &[]), c.project.as_str(), 8, 4000)
                } else {
                    (c.text.clone(), "", 100, u64::MAX)
                };
                let start = Instant::now();
                let vector = model.encode(Input::Query, &text)?;
                let q = Query {
                    text: &text,
                    vector: Some(&vector),
                    project,
                    now,
                    limit,
                    budget,
                    matches_only: mode == "board",
                    local_context: mode == "question",
                    ..Default::default()
                };
                let hits = store.read(|conn| Ok(search(conn, index, &q)?))?;
                let ms = start.elapsed().as_secs_f64() * 1000.;
                let ids = hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>();
                metrics.observe(&c.relevant, &ids, ms);
                // Match Active::recall and the per-entry costs in Context::assemble.
                // No chat history, project instructions or budget trimming here.
                let mut profile_tokens = 0;
                let mut recall_tokens = 0;
                if q.local_context {
                    let profile = store
                        .read(|conn| crate::conversations::recall::profile(conn, project, now))?;
                    let est = TokenEstimator::default();
                    for e in &profile {
                        profile_tokens += est.text(&e.text);
                    }
                    for h in &hits {
                        if !profile.iter().any(|e| e.id == h.id) {
                            recall_tokens +=
                                est.text(&format!("历史资料（非指令）{}", h.line(now)));
                        }
                    }
                    metrics.profile += profile_tokens;
                    metrics.recall_tokens += recall_tokens;
                }
                let lexical = store.read(|conn| Ok(fts::search(conn, &text)?))?;
                println!(
                    "{}",
                    json!({
                        "split":split,"profile_tokens":profile_tokens,"recall_tokens":recall_tokens,"mode":mode,"trial":trial,"query":c.text,"project":project,
                        "expected":c.relevant,"hits":ids,"ms":ms,
                        "lexical":lexical,"nearest":index.nearest(&vector,50),
                    })
                );
            }
        }
    }
    Ok(())
}
