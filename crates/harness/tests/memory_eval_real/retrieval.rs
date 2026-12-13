//! Run with STUDYPAL_E5_FIXTURE pointing to the pinned tokenizer and model files.
//! cargo test --locked -p studypal real_memory_retrieval -- --ignored --nocapture
//! The desktop app supplies the native encoder. No external service is contacted.
#[path = "retrieval_pairs.rs"]
mod retrieval_pairs;
use super::{verified, LocalModel, FILES};
use crate::conversations::recall::{EPISODE_BUDGET, EPISODE_LIMIT};
use anyhow::{ensure, Result};
use chrono::NaiveDate;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashSet, path::PathBuf, time::Instant};
use studypal_harness::{
    agent::context::{BOARD_TITLE, CONVERSATION_LIMIT},
    embedding::{Embedder, Input},
    llm::tokens::TokenEstimator,
    modules::memory::{
        fts,
        retrieval::{self, compose, midnight, search, Query},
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
    board_tokens: u64,
    agenda_tokens: u64,
    episode_tokens: u64,
    in_scope: usize,
    complete: usize,
    outside: usize,
}

impl Metrics {
    fn observe(&mut self, expected: &[String], found: &[String], ms: f64, ranked: bool) {
        self.latency.push(ms);
        self.returned += found.len();
        if expected.is_empty() {
            self.negatives += 1;
            self.empty += usize::from(found.is_empty());
            return;
        }
        self.positives += 1;
        let mut correct = 0;
        for (rank, id) in found
            .iter()
            .take(if ranked { 5 } else { found.len() })
            .enumerate()
        {
            if expected.contains(id) {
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
        let mut summary = json!({
            "summary":mode, "positive_trials":self.positives, "negative_trials":self.negatives,
            "mean_results":self.returned as f64/n as f64,
            "median_ms":(self.latency[(n-1)/2]+self.latency[n/2])/2.,
            "p95_ms":self.latency[(n*95).div_ceil(100)-1],
        });
        // Automatic context is in stable board order. Only explicit board
        // searches are ranked and should return no hits for unrelated queries.
        let details = if mode.ends_with("question") {
            json!({
                "recall_all_labels":self.recall/pos, "in_scope_positive_trials":self.in_scope,
                "in_scope_complete":self.complete, "out_of_scope_labels":self.outside,
                "mean_board_tokens":self.board_tokens as f64/n as f64,
                "mean_agenda_tokens":self.agenda_tokens as f64/n as f64,
                "mean_episode_tokens":self.episode_tokens as f64/n as f64,
                "mean_injected_tokens":(self.board_tokens+self.agenda_tokens+self.episode_tokens) as f64/n as f64,
            })
        } else {
            json!({
                "recall_at_5":self.recall/pos, "mrr_at_5":self.rr/pos,
                "precision_at_5":self.precision/pos,
                "unrelated_empty":self.empty as f64/self.negatives as f64,
            })
        };
        summary
            .as_object_mut()
            .unwrap()
            .extend(details.as_object().unwrap().clone());
        println!("{summary}");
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
    // Automatic context for a fresh chat vs unscoped, explicit board search.
    // Time includes encoding and retrieval but excludes diagnostics.
    let est = TokenEstimator::default();
    let limit = u64::from(CONVERSATION_LIMIT);
    for mode in ["question", "board"] {
        let metrics = if mode == "question" {
            &mut *question
        } else {
            &mut *board
        };
        for trial in 1..=3 {
            for c in cases.iter().filter(|c| c.split != "calibration") {
                let split = &c.split;
                let automatic = mode == "question";
                let (text, project) = if automatic {
                    (compose(&c.text, "", &[]), c.project.as_str())
                } else {
                    (c.text.clone(), "")
                };
                let start = Instant::now();
                let vector = model.encode(Input::Query, &text)?;
                let q = Query {
                    text: &text,
                    vector: Some(&vector),
                    project,
                    now,
                    local_context: automatic,
                    ..Default::default()
                };
                let (board, hits) = store.read(|conn| {
                    if automatic {
                        let board = retrieval::board(
                            conn,
                            index,
                            &Query {
                                text: &c.text,
                                budget: (limit * 8 / 100).saturating_sub(est.text(BOARD_TITLE)),
                                ..q
                            },
                        )?;
                        let episodes = retrieval::episodes(
                            conn,
                            index,
                            &Query {
                                limit: EPISODE_LIMIT,
                                budget: EPISODE_BUDGET.min(limit / 100),
                                ..q
                            },
                        )?;
                        Ok((Some(board), episodes))
                    } else {
                        Ok((
                            None,
                            search(
                                conn,
                                index,
                                &Query {
                                    limit: 100,
                                    budget: u64::MAX,
                                    ..q
                                },
                            )?,
                        ))
                    }
                })?;
                let ms = start.elapsed().as_secs_f64() * 1000.;
                let mut ids = vec![];
                let (mut board_tokens, mut agenda_tokens, mut episode_tokens) = (0, 0, 0);
                let mut outside: Vec<&String> = vec![];
                if let Some(board) = board {
                    // Independent check against fixture ownership. The frozen
                    // labels include cross-project questions that remain valid
                    // for explicit search but must not leak into a fresh chat.
                    let visible = store.read(|conn| {
                        let mut stmt = conn
                            .prepare("SELECT id FROM memory_items WHERE scope IN ('global', ?1)")?;
                        let rows = stmt
                            .query_map([format!("project:{project}")], |r| r.get::<_, String>(0))?;
                        Ok(rows.collect::<rusqlite::Result<HashSet<_>>>()?)
                    })?;
                    let mut block = BOARD_TITLE.to_string();
                    for entry in board.entries {
                        block.push('\n');
                        block.push_str(&entry.text);
                        ids.push(entry.id);
                    }
                    ensure!(
                        !board.overflow
                            && ids.len() == visible.len()
                            && visible.iter().all(|id| ids.contains(id))
                    );
                    outside.extend(c.relevant.iter().filter(|id| !visible.contains(*id)));
                    metrics.outside += outside.len();
                    if outside.len() < c.relevant.len() {
                        metrics.in_scope += 1;
                        metrics.complete += usize::from(
                            c.relevant
                                .iter()
                                .all(|id| !visible.contains(id) || ids.contains(id)),
                        );
                    }
                    if !ids.is_empty() {
                        board_tokens = est.text(&block);
                    }
                    episode_tokens = hits.iter().map(|h| est.text(&h.context_line())).sum();
                    agenda_tokens = board.agenda.as_deref().map_or(0, |s| est.text(s));
                    metrics.agenda_tokens += agenda_tokens;
                    metrics.board_tokens += board_tokens;
                    metrics.episode_tokens += episode_tokens;
                }
                let board_count = ids.len();
                ids.extend(hits.iter().map(|h| h.id.clone()));
                metrics.observe(&c.relevant, &ids, ms, !automatic);
                let lexical = store.read(|conn| Ok(fts::search(conn, &text)?))?;
                println!(
                    "{}",
                    json!({
                        "split":split,"board_tokens":board_tokens,"agenda_tokens":agenda_tokens,"episode_tokens":episode_tokens,
                        "board_count":board_count,"outside":outside,"mode":mode,"trial":trial,"query":c.text,"project":project,
                        "expected":c.relevant,"hits":ids,"ms":ms,
                        "lexical":lexical,"nearest":index.nearest(&vector,50),
                    })
                );
            }
        }
    }
    Ok(())
}
