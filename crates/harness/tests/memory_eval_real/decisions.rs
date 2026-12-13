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
}

// Per-case metering on real provider traffic. Record only usage and error
// codes here. The existing pairs trace captures synthetic memory JSON.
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
        let started = now_ms();
        let flash = req.model == DEFAULT_MODEL;
        let calls = self.calls.clone();
        let i = {
            let mut rows = calls.lock().unwrap();
            rows.push(json!({
                "model":req.model, "purpose":req.purpose, "started_at":started,
                "reasoning":format!("{:?}", req.reasoning),
                "usage":null, "cost_cny_nano":null, "error":null
            }));
            rows.len() - 1
        };
        let stream = self.provider.chat(req, cancel).await.inspect_err(|e| {
            calls.lock().unwrap()[i]["error"] = json!(e.code);
        })?;
        Ok(stream
            .inspect(move |event| match event {
                Ok(StreamEvent::Usage(usage)) => {
                    let mut bill = Bill::default();
                    bill.add(*usage, started, flash, false, "synthetic");
                    let mut rows = calls.lock().unwrap();
                    rows[i]["usage"] = json!(usage);
                    rows[i]["cost_cny_nano"] = json!(bill.totals.map(|pair| pair[0]));
                }
                Err(e) => calls.lock().unwrap()[i]["error"] = json!(e.code),
                _ => {}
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
    Ok(json!({
        "source":source,"old":old,"before":before,"immediate":tool["items"],
        "events":tool["events"],"tool_ms":tool["elapsed_ms"],"completed":tool["completed"],
        "applied":applied,"items":saved,"reply":reply,"probe":probe,
        "trace":memory,"calls":calls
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

// The old holdout is now a development split. Reserve one result per version
// in the same evidence directory for v2. live_evaluation uses create_new.
fn guard_holdout_v2(version: &str, cases: &[Case]) -> Result<()> {
    let path = PathBuf::from(std::env::var("STUDYPAL_DECISION_RESULTS")?);
    let expected = format!("holdout_v2-{version}.jsonl");
    ensure!(path.file_name().and_then(|n| n.to_str()) == Some(expected.as_str()));
    ensure!(!path.try_exists()?, "holdout_v2 result already exists");
    ensure!((1..=60).all(|i| cases.iter().any(|c| c.id == format!("v{i:02}"))));
    if version == "after" {
        let mut pending: std::collections::HashSet<_> = (1..=3)
            .flat_map(|round| cases.iter().map(move |c| (c.id.clone(), round)))
            .collect();
        let baseline = std::fs::read_to_string(path.with_file_name("holdout_v2-before.jsonl"))?;
        for line in baseline.lines() {
            let row: Value = serde_json::from_str(line)?;
            let id = row["case"].as_str().context("missing baseline case")?;
            let round = row["round"].as_u64().context("missing baseline round")?;
            ensure!(
                row["split"] == "holdout_v2"
                    && row["version"] == "before"
                    && row["suite"] == "decisions"
                    && row["model"] == DEFAULT_MODEL
                    && pending.remove(&(id.to_owned(), round)),
                "unexpected holdout_v2 baseline row"
            );
        }
        ensure!(pending.is_empty(), "incomplete holdout_v2 baseline");
    }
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
        _ => anyhow::bail!("unknown decision split"),
    };
    let cases: Vec<Case> = serde_json::from_str(data)?;
    ensure!(cases.len() == count);
    if split == "holdout_v2" {
        guard_holdout_v2(&version, &cases)?;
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
