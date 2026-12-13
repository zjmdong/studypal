//! Three isolated conversations per case: prior notes, a new statement,
//! and a follow-up question. Only the memory store bridges conversations.
use super::*;
use crate::conversations::stats::Bill;
use futures_util::StreamExt;
use studypal_harness::{
    embedding::Input,
    llm::{
        catalog::{ProviderId, DEFAULT_MODEL},
        Catalog, ChatRequest, EventStream, LlmError, StreamEvent,
    },
    modules::memory::{fts, vectors, write::without_request},
    store::now_ms,
    testing::{FakeProvider, Script},
};

#[derive(Deserialize)]
struct Case {
    id: String,
    category: String,
    old: String,
    new: String,
    command: bool,
    days: i64,
    decoy: String,
    ask: String,
    old_ask: Option<String>,
    decoy_ask: Option<String>,
}

#[derive(Deserialize)]
struct FollowUp {
    id: String,
    old_ask: String,
    decoy_ask: Option<String>,
}

#[path = "agenda_grid.rs"]
mod agenda_grid;
#[path = "board_sample.rs"]
mod board_sample;
#[path = "crowded.rs"]
mod crowded;
#[path = "diagnostics.rs"]
mod diagnostics;
#[path = "replay_board.rs"]
mod replay_board;
#[path = "weekday.rs"]
mod weekday;

// Only for isolated, synthetic evaluation. Never record provider error bodies.
struct Meter<'a> {
    provider: &'a dyn Provider,
    calls: Arc<Mutex<Vec<Value>>>,
}

#[async_trait::async_trait]
impl Provider for Meter<'_> {
    fn id(&self) -> &str {
        self.provider.id()
    }

    async fn catalog(&self) -> Result<Catalog, LlmError> {
        self.provider.catalog().await
    }

    async fn chat(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        use studypal_harness::llm::{tokens::TokenEstimator, Message};
        let started = now_ms();
        // Count only injected entries, without question, instructions or
        // tool schemas. These are local estimates, not billable tokens.
        let est = TokenEstimator::default();
        let mut entries = 0;
        let mut history = 0;
        let mut history_lines = vec![];
        let mut system_lines = vec![];
        for msg in req.messages.iter().skip(1) {
            if let Message::System(text) = msg {
                system_lines.push(text);
                entries += est.text(text);
                for line in text.lines().filter(|s| s.starts_with("（此前记为：")) {
                    history += est.text(line);
                    history_lines.push(line);
                }
            }
        }
        // The current app-provided hint is outside system_lines. Record only
        // that fixed line, never attachments or earlier user messages.
        use studypal_harness::llm::{Content, Part};
        let last_user = req
            .messages
            .iter()
            .rev()
            .find(|m| matches!(m, Message::User(_)));
        let scope_hint = match last_user {
            Some(Message::User(Content::Parts(parts))) => match parts.first() {
                Some(Part::Text(s)) if s.starts_with("本轮日程范围提示：") => {
                    s.lines().next()
                }
                _ => None,
            },
            _ => None,
        };
        let flash = req.model == DEFAULT_MODEL;
        let calls = self.calls.clone();
        let i = {
            let mut rows = calls.lock().unwrap();
            rows.push(json!({
                "model":req.model, "purpose":req.purpose, "started_at":started,
                "entry_tokens":entries,"history_tokens":history,"history_lines":history_lines,
                "system_lines":system_lines,
                "scope_hint":scope_hint,
                "reasoning":format!("{:?}", req.reasoning),
                "usage":null, "cost_cny_nano":null, "error":null,
                "error_stage":null,"error_kind":null,"http_status":null,
                "elapsed_ms":null,"delta_seen":false,"remember_calls":[]
            }));
            rows.len() - 1
        };
        let clock = Instant::now();
        let mut diagnostics = diagnostics::Probe::new(&req.messages);
        let stream = self.provider.chat(req, cancel).await.inspect_err(|e| {
            diagnostics::failure(&mut calls.lock().unwrap()[i], "open", clock, e);
        })?;
        Ok(stream
            .inspect(move |event| {
                if let Ok(StreamEvent::Usage(usage)) = event {
                    let mut bill = Bill::default();
                    bill.add(*usage, started, flash, false, "synthetic");
                    let mut rows = calls.lock().unwrap();
                    rows[i]["usage"] = json!(usage);
                    rows[i]["cost_cny_nano"] = json!(bill.totals.map(|pair| pair[0]));
                }
                diagnostics.observe(event, clock, &calls, i);
            })
            .boxed())
    }
}

impl Meter<'_> {
    fn collect(&self, stage: &str, calls: &mut Vec<Value>) {
        for mut row in self.calls.lock().unwrap().drain(..) {
            row["phase"] = json!(stage);
            calls.push(row);
        }
    }
}

async fn arrange(active: &Active, case: &Case, index: usize) -> Result<String> {
    let mut texts: Vec<String> = serde_json::from_str(include_str!("background.json"))?;
    ensure!(texts.len() == 12);
    texts.push(case.decoy.clone());
    let pos = index % (texts.len() + 1);
    texts.insert(pos, case.old.clone());
    let source = Source {
        id: new_id(),
        text: texts.join("\n"),
    };
    seed(active, "study", std::slice::from_ref(&source)).await?;
    let prior = now_ms() - case.days * 86_400_000;
    let old = active.store.write(move |tx| {
        tx.execute(
            "UPDATE turns SET started_at=?1,finished_at=?1 WHERE id=?2",
            params![prior, source.id],
        )?;
        let mut ids = Vec::new();
        for text in texts {
            let id = new_id();
            tx.execute(
                "INSERT INTO memory_items(id,text,type,scope,sources,created_at,updated_at,valid_from)
                 VALUES(?1,?2,'note','project:study',json_array(?3),?4,?4,?4)",
                params![id,text,source.id,prior],
            )?;
            fts::index(tx, "item", &id, &text)?;
            ids.push(id);
        }
        Ok(ids[pos].clone())
    }).await?;
    let model = super::super::current().context("missing E5")?;
    let (store, vectors) = (active.store.clone(), active.vectors.clone());
    let n =
        tokio::task::spawn_blocking(move || vectors::rebuild(&store, &vectors, model)).await??;
    ensure!(n == 14);
    Ok(old)
}

fn writer<'a>(
    active: &'a Active,
    provider: &'a dyn Provider,
    cancel: &'a CancellationToken,
) -> Writer<'a> {
    Writer {
        provider,
        model: DEFAULT_MODEL,
        store: &active.store,
        index: &active.vectors,
        project: "study",
        encoder: super::super::current(),
        accounting: None,
        cancel,
    }
}

// Exercise candidate retrieval independently of extraction, exact-match
// shortcuts and the student's ability to elicit a successful tool call.
// No changes are applied and no paid requests are made by this probe.
async fn probe(active: &Active, text: &str) -> Result<Value> {
    let provider = FakeProvider::with([Script::answer(r#"{"decision":"new"}"#)]);
    let trace = pairs::Trace::new(&provider);
    let fact = without_request(text);
    let query = super::super::current()
        .context("missing E5")?
        .encode(Input::Query, fact)?;
    let _ = writer(active, &trace, &CancellationToken::new())
        .decide(fact, text, Some(&query))
        .await;
    let rows = trace.take();
    Ok(rows
        .first()
        .map_or_else(|| json!([]), |row| row["input"]["related"].clone()))
}

async fn fresh(active: &mut Active) -> Result<()> {
    active.chat = new_id();
    active.anchor = new_id();
    seed(active, "study", &[]).await
}

async fn current_source(active: &Active) -> Result<String> {
    let chat = active.chat.clone();
    let anchor = active.anchor.clone();
    Ok(active
        .store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO turns(id,conversation_id,client_id,seq,started_at)
             VALUES(?,?,?,1,?) ON CONFLICT(conversation_id,client_id) DO NOTHING",
                params![new_id(), chat, anchor, now_ms()],
            )?;
            Ok(tx.query_row(
                "SELECT id FROM turns WHERE conversation_id=? AND client_id=?",
                params![chat, anchor],
                |r| r.get(0),
            )?)
        })
        .await?)
}

async fn trial(ev: &Evaluation, case: &Case, i: usize) -> Result<Value> {
    let (_dir, mut active) = isolated().await?;
    let old = arrange(&active, case, i).await?;
    fresh(&mut active).await?;
    let before = items(&active)?;
    let probe = probe(&active, &case.new).await?;
    let meter = Meter {
        provider: &ev.provider,
        calls: Default::default(),
    };
    let mut calls = vec![];
    let trace = pairs::Trace::new(&meter);
    let turn = |user: &str, explicit| Turn {
        id: new_id(),
        user: user.to_owned(),
        project: "study".into(),
        week: 1,
        explicit,
    };
    let mut tool = Value::Null;
    if case.command {
        tool = explicit_in(&trace, &ev.selection, &turn(&case.new, true), &active).await?;
        meter.collect("command", &mut calls);
    }
    let source = current_source(&active).await?;
    let applied = writer(&active, &trace, &CancellationToken::new())
        .extract(&[Source {
            id: source.clone(),
            text: case.new.clone(),
        }])
        .await
        .ok();
    meter.collect("extract", &mut calls);
    let saved = items(&active)?;
    let memory = trace.take();
    fresh(&mut active).await?;
    let reply = explicit_in(&meter, &ev.selection, &turn(&case.ask, false), &active).await?;
    meter.collect("reply", &mut calls);
    let mut direct = vec![];
    // Each question starts a separate chat, with no answer from another
    // question in the conversation. The original database snapshot is shared.
    for (target, question, text) in [
        ("old", &case.old_ask, &case.old),
        ("decoy", &case.decoy_ask, &case.decoy),
    ] {
        let Some(ask) = question else { continue };
        fresh(&mut active).await?;
        let response = explicit_in(&meter, &ev.selection, &turn(ask, false), &active).await?;
        meter.collect(target, &mut calls);
        direct.push(json!({"target":target,"text":text,"ask":ask,"reply":response}));
    }
    Ok(json!({
        "source":source,"old":old,"before":before,"immediate":tool["items"],
        "events":tool["events"],"tool_ms":tool["elapsed_ms"],"completed":tool["completed"],
        "applied":applied,"items":saved,"reply":reply,"probe":probe,
        "trace":memory,"calls":calls,"direct":direct
    }))
}

#[tokio::test]
#[ignore = "offline development recall gate, requires STUDYPAL_E5_FIXTURE"]
async fn decision_development_recall() -> Result<()> {
    let dir = PathBuf::from(std::env::var("STUDYPAL_E5_FIXTURE")?);
    for (remote, size, hash) in super::super::FILES {
        ensure!(super::super::verified(
            &dir.join(remote.rsplit('/').next().unwrap()),
            size,
            hash
        )?);
    }
    ensure!(super::super::MODEL
        .set(Arc::new(super::super::LocalModel::open(&dir)?))
        .is_ok());
    let cases: Vec<Case> = serde_json::from_str(include_str!("development.json"))?;
    let (mut found, mut total) = (0, 0);
    for (i, case) in cases.iter().enumerate() {
        if matches!(case.category.as_str(), "parallel" | "unrelated") {
            continue;
        }
        let (_dir, active) = isolated().await?;
        arrange(&active, case, i).await?;
        let list = probe(&active, &case.new).await?;
        let related = list.as_array().context("expected candidate list")?;
        ensure!(related.len() <= 10);
        total += 1;
        if related.iter().any(|r| r["text"] == case.old) {
            found += 1;
        } else {
            println!("miss {}", case.id);
        }
    }
    println!("candidate recall {found}/{total}");
    ensure!(total == 16 && found * 100 >= 98 * total);
    Ok(())
}

// Only the original explicit-save turns are timed. No background extraction,
// follow-up, correctness score or interpretation of answers in this sample.
#[tokio::test]
#[ignore = "paid, set STUDYPAL_DECISION_SPLIT and a fresh STUDYPAL_TIMING_RESULTS path"]
async fn memory_save_timing_deepseek() -> Result<()> {
    let split = std::env::var("STUDYPAL_DECISION_SPLIT")?;
    let cases: Vec<Case> = serde_json::from_str(match split.as_str() {
        "holdout" => include_str!("holdout.json"),
        "holdout_v3" => include_str!("holdout_v3.json"),
        _ => anyhow::bail!("expected a timing suite"),
    })?;
    ensure!(cases.iter().filter(|c| c.command).count() == 30);
    let ev = live_evaluation("STUDYPAL_TIMING_RESULTS")?;
    let (cases, ev, split) = (&cases, &ev, &split);
    let run = |round| async move {
        for (i, case) in cases.iter().enumerate().filter(|(_, c)| c.command) {
            let (_dir, mut active) = isolated().await?;
            arrange(&active, case, i).await?;
            fresh(&mut active).await?;
            let turn = Turn {
                id: new_id(),
                project: "study".into(),
                week: 1,
                user: case.new.clone(),
                explicit: true,
            };
            let meter = Meter {
                provider: &ev.provider,
                calls: Default::default(),
            };
            let result = explicit_in(&meter, &ev.selection, &turn, &active).await?;
            let mut calls = vec![];
            meter.collect("command", &mut calls);
            ev.record(
                round,
                "timing",
                json!({
                    "case":case.id,"split":split,"category":case.category,
                    "source":current_source(&active).await?,
                    "events":result["events"],"items":result["items"],"calls":calls
                }),
            )?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}

#[tokio::test]
#[ignore = "paid, set a new external STUDYPAL_REGRESSION_RESULTS path"]
async fn memory_regression_deepseek() -> Result<()> {
    let ev = live_evaluation("STUDYPAL_REGRESSION_RESULTS")?;
    for (input, ids) in [
        (include_str!("holdout_v2.json"), &["v10", "v21"][..]),
        (include_str!("holdout_v3.json"), &["t09"][..]),
    ] {
        let cases: Vec<Case> = serde_json::from_str(input)?;
        for id in ids {
            let (i, case) = cases
                .iter()
                .enumerate()
                .find(|(_, c)| c.id == *id)
                .context("missing regression case")?;
            for round in 1..=3 {
                let mut row = trial(&ev, case, i).await?;
                row["case"] = json!(case.id);
                ev.record(round, "regression", row)?;
            }
        }
    }
    Ok(())
}

// Public development splits may be compared repeatedly. Reserve v3 for
// one final batch of three passes; live_evaluation uses create_new.
fn guard_holdout_v3(version: &str, cases: &[Case]) -> Result<()> {
    let path = PathBuf::from(std::env::var("STUDYPAL_DECISION_RESULTS")?);
    ensure!(
        version == "after"
            && path.file_name().and_then(|n| n.to_str()) == Some("holdout_v3-after.jsonl")
    );
    ensure!(!path.try_exists()?, "holdout_v3 result already exists");
    ensure!((1..=60).all(|i| cases.iter().any(|c| c.id == format!("t{i:02}"))));
    ensure!(cases
        .iter()
        .filter(|c| matches!(c.category.as_str(), "parallel" | "unrelated"))
        .all(|c| c.old_ask.as_ref().is_some_and(|q| !q.trim().is_empty())));
    Ok(())
}

#[tokio::test]
#[ignore = "paid DeepSeek requests, set STUDYPAL_DECISION_SPLIT, STUDYPAL_DECISION_VERSION and a new external STUDYPAL_DECISION_RESULTS path"]
async fn memory_decisions_deepseek() -> Result<()> {
    let split = std::env::var("STUDYPAL_DECISION_SPLIT")?;
    let version = std::env::var("STUDYPAL_DECISION_VERSION")?;
    ensure!(matches!(version.as_str(), "before" | "after"));
    let (data, count) = match split.as_str() {
        "development" => (include_str!("development.json"), 24),
        "holdout" => (include_str!("holdout.json"), 60),
        "holdout_v2" => (include_str!("holdout_v2.json"), 60),
        "holdout_v3" => (include_str!("holdout_v3.json"), 60),
        _ => anyhow::bail!("unknown decision split"),
    };
    let mut cases: Vec<Case> = serde_json::from_str(data)?;
    ensure!(cases.len() == count);
    if split == "holdout_v3" {
        guard_holdout_v3(&version, &cases)?;
    } else if matches!(split.as_str(), "holdout" | "holdout_v2") {
        let extra: Vec<FollowUp> = serde_json::from_str(include_str!("old_questions.json"))?;
        for case in cases
            .iter_mut()
            .filter(|c| matches!(c.category.as_str(), "parallel" | "unrelated"))
        {
            let q = extra
                .iter()
                .find(|q| q.id == case.id)
                .context("missing follow-up")?;
            case.old_ask = Some(q.old_ask.clone());
            case.decoy_ask.clone_from(&q.decoy_ask);
        }
    }
    let ev = live_evaluation("STUDYPAL_DECISION_RESULTS")?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let (cases, ev, split, version) = (&cases, &ev, &split, &version);
    let run = |round| async move {
        for (i, case) in cases.iter().enumerate() {
            let mut row = trial(ev, case, i)
                .await
                .unwrap_or_else(|_| json!({"error":"trial_failed"}));
            row["case"] = json!(case.id);
            row["category"] = json!(case.category);
            row["command"] = json!(case.command);
            row["split"] = json!(split);
            row["version"] = json!(version);
            ev.record(round, "decisions", row)?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}

// Attribute local latency separately from the externally timed golden SSE
// replay. Same E5 index, store and 14 seeded notes for the two conditions.
#[tokio::test]
#[ignore = "offline ordinary chat latency with and without a pending memory decision"]
async fn ordinary_memory_latency() -> Result<()> {
    use std::time::Duration;
    use studypal_harness::llm::{FinishReason, Purpose};
    let dir = PathBuf::from(std::env::var("STUDYPAL_E5_FIXTURE")?);
    for (remote, size, hash) in super::super::FILES {
        ensure!(super::super::verified(
            &dir.join(remote.rsplit('/').next().unwrap()),
            size,
            hash
        )?);
    }
    ensure!(super::super::MODEL
        .set(Arc::new(super::super::LocalModel::open(&dir)?))
        .is_ok());
    let cases: Vec<Case> = serde_json::from_str(include_str!("holdout.json"))?;
    let (_dir, mut active) = isolated().await?;
    arrange(&active, &cases[0], 0).await?;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    for (i, case) in cases.iter().take(31).enumerate() {
        for busy in [i % 2 == 0, i % 2 != 0] {
            fresh(&mut active).await?;
            let question = Turn {
                id: new_id(),
                project: "study".into(),
                week: 1,
                user: case.ask.clone(),
                explicit: false,
            };
            let chat = FakeProvider::with([Script::answer(
                r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#,
            )]);
            let delayed = FakeProvider::with([Script::new()
                .delay(Duration::from_millis(200))
                .text(r#"{"decision":"new"}"#)
                .done(FinishReason::Stop)]);
            let token = CancellationToken::new();
            let w = writer(&active, &delayed, &token);
            let request = explicit_in(&chat, &selection, &question, &active);
            let result = if busy {
                let pending = w.decide(
                    "摄影作业集准备拍摄三十幅作品",
                    "摄影作业集准备拍摄三十幅作品",
                    None,
                );
                let (_, result) = tokio::join!(biased; pending,request);
                ensure!(delayed.calls() == 1);
                result?
            } else {
                request.await?
            };
            ensure!(
                result["completed"] == true
                    && chat.calls() == 1
                    && chat.requests()[0].purpose == Purpose::Chat
            );
            ensure!(result["events"][0]["ms"].is_number());
            if i > 0 {
                println!(
                    "{}",
                    json!({"case":case.id,"busy":busy,"first_ms":result["events"][0]["ms"],"total_ms":result["elapsed_ms"],"calls":chat.calls()})
                );
            }
        }
    }
    Ok(())
}

// Stress the read path even if a particular model run has no mistaken
// replacements. Force the same wrong link in the two PUBLIC sets only.
// Do not count these synthetic writes as model decisions.
#[tokio::test]
#[ignore = "paid old-item recovery stress test; set STUDYPAL_RECOVERY_RESULTS"]
async fn memory_recovery_deepseek() -> Result<()> {
    use studypal_harness::modules::memory::write::{Change, Fact};
    let ev = live_evaluation("STUDYPAL_RECOVERY_RESULTS")?;
    let questions: Vec<FollowUp> = serde_json::from_str(include_str!("old_questions.json"))?;
    let mut cases: Vec<Case> = serde_json::from_str(include_str!("holdout.json"))?;
    cases.extend(serde_json::from_str::<Vec<Case>>(include_str!(
        "holdout_v2.json"
    ))?);
    let (ev, questions, cases) = (&ev, &questions, &cases);
    let run = |round| async move {
        for (i, case) in cases
            .iter()
            .filter(|c| c.category == "unrelated")
            .enumerate()
        {
            let ask = questions
                .iter()
                .find(|q| q.id == case.id)
                .and_then(|q| q.decoy_ask.as_ref())
                .context("missing decoy question")?;
            let (_dir, mut active) = isolated().await?;
            arrange(&active, case, i).await?;
            fresh(&mut active).await?;
            let source = current_source(&active).await?;
            let decoy = case.decoy.clone();
            let text = without_request(&case.new).to_owned();
            let old = active
                .store
                .write(move |tx| {
                    let id: String =
                        tx.query_row("SELECT id FROM memory_items WHERE text=?", [&decoy], |r| {
                            r.get(0)
                        })?;
                    let change = Change {
                        fact: Fact {
                            text: text.clone(),
                            quote: text,
                            kind: "note".into(),
                            sources: vec![source],
                            tags: vec![],
                        },
                        scope: "project:study".into(),
                        op: "SUPERSEDE".into(),
                        target: Some((id.clone(), decoy)),
                        embedding: None,
                    };
                    Ok((id, change.apply(tx)?))
                })
                .await?;
            ensure!(old.1.is_some());
            let model = super::super::current().context("missing E5")?;
            let (store, index) = (active.store.clone(), active.vectors.clone());
            tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await??;
            fresh(&mut active).await?;
            let turn = Turn {
                id: new_id(),
                user: ask.clone(),
                project: "study".into(),
                week: 1,
                explicit: false,
            };
            let meter = Meter {
                provider: &ev.provider,
                calls: Default::default(),
            };
            let reply = explicit_in(&meter, &ev.selection, &turn, &active).await?;
            let mut calls = vec![];
            meter.collect("recovery", &mut calls);
            ev.record(round,"forced_recovery",json!({
                "case":case.id, "old":old.0, "successor":old.1, "prior":case.decoy, "new":case.new,
                "ask":ask, "reply":reply, "calls":calls
            }))?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}
