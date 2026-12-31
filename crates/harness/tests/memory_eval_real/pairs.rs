//! Paired, isolated trials of the shipped tool and deferred writer. The model
//! sees student text and ordinary history, never the expected operation or IDs
//! identifying which item should change. Record only synthetic memory traffic.
use super::*;
use futures_util::StreamExt;
use studypal_harness::{
    embedding::Input,
    llm::{Catalog, ChatRequest, EventStream, FinishReason, LlmError, Purpose, StreamEvent},
    modules::memory::write::{extracted_update, key, Change, Fact},
    store::now_ms,
};

#[derive(Default)]
struct TraceCall {
    input: Value,
    output: String,
    complete: bool,
}

// A single trial issues its memory calls serially. Join a relation proposal
// only to the immediately following verification of that exact pair. A
// positive answer is not proof of a commit: the locked recheck can veto it.
fn trace_check(input: &Value, proposal: &Value, next: Option<&TraceCall>) -> Value {
    let target = input["related"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["id"] == proposal["target"]));
    let check = next.filter(|call| {
        target.is_some_and(|r| r["text"] == call.input["old"])
            && input["candidate"] == call.input["fact"]
            && input["statement"] == call.input["statement"]
    });
    let answer = check.and_then(|call| {
        if call.complete && proposal["decision"] == "update" && call.input.get("check").is_none() {
            let v: Value = serde_json::from_str(&call.output).ok()?;
            if v.get("relation").is_some() {
                return extracted_update(v, call.input["statement"].as_str()?);
            }
        }
        serde_json::from_str::<Value>(&call.output)
            .ok()
            .filter(|v| {
                call.complete
                    && v.as_object().is_some_and(|o| {
                        o.len() == 1
                            || (o.len() == 2
                                && proposal["decision"] == "update"
                                && call.input.get("check").is_none()
                                && v["subjects"].as_array().is_some_and(|a| {
                                    a.len() == 2
                                        && a.iter().all(|s| {
                                            s.as_str().is_some_and(|text| !key(text).is_empty())
                                        })
                                }))
                    })
            })
            .and_then(|v| v["yes"].as_bool())
    });
    if proposal["decision"] == "same" {
        return json!({"asked":check.is_some(),"answer":answer});
    }
    let kind = match check {
        None => "not_asked",
        Some(call) if call.input["check"] == "previous_slot_cancelled" => "previous_slot_cancelled",
        Some(_) => "standard",
    };
    json!({"reason":proposal["reason"], "check":kind, "answer":answer})
}

pub(super) struct Trace<'a> {
    inner: &'a dyn Provider,
    rows: Arc<Mutex<Vec<TraceCall>>>,
}
impl<'a> Trace<'a> {
    pub(super) fn new(inner: &'a dyn Provider) -> Self {
        Self {
            inner,
            rows: Default::default(),
        }
    }
    pub(super) fn take(&self) -> Vec<Value> {
        let rows = std::mem::take(&mut *self.rows.lock().unwrap());
        rows.iter()
            .enumerate()
            .map(|(i, call)| {
                let reply = serde_json::from_str::<Value>(&call.output).unwrap_or_default();
                let mut row = json!({"input":call.input,"output":reply,"complete":call.complete});
                let field = match reply["decision"].as_str() {
                    Some("update") => "replacement",
                    Some("same") => "merge_check",
                    _ => return row,
                };
                row[field] = trace_check(&call.input, &reply, rows.get(i + 1));
                row
            })
            .collect()
    }
}
#[async_trait::async_trait]
impl Provider for Trace<'_> {
    fn id(&self) -> &str {
        self.inner.id()
    }
    async fn catalog(&self) -> Result<Catalog, LlmError> {
        self.inner.catalog().await
    }
    async fn chat(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        use studypal_harness::llm::{Content, Message, Part};
        if let (Purpose::Memory, Some(Message::User(Content::Parts(parts)))) =
            (req.purpose, req.messages.last())
        {
            if let [Part::Text(text)] = parts.as_slice() {
                let i = {
                    let mut rows = self.rows.lock().unwrap();
                    let i = rows.len();
                    rows.push(TraceCall {
                        input: serde_json::from_str(text).unwrap_or_default(),
                        ..Default::default()
                    });
                    i
                };
                let rows = self.rows.clone();
                return Ok(self
                    .inner
                    .chat(req, cancel)
                    .await?
                    .inspect_ok(move |event| match event {
                        StreamEvent::Text(part) => rows.lock().unwrap()[i].output.push_str(part),
                        StreamEvent::Done {
                            finish: FinishReason::Stop,
                        } => {
                            rows.lock().unwrap()[i].complete = true;
                        }
                        _ => {}
                    })
                    .boxed());
            }
        }
        self.inner.chat(req, cancel).await
    }
}

#[derive(Deserialize)]
struct Pair {
    id: String,
    old: String,
    new: String,
    decoy: String,
    days: i64,
    mode: String,
}

async fn arrange(active: &Active, pair: &Pair) -> Result<String> {
    let model = super::super::current().context("missing E5")?;
    let mut texts = vec![
        pair.old.as_str(),
        pair.decoy.as_str(),
        "我喜欢用彩笔标出容易漏写的单位。",
        "我每周三晚上练习英文书法。",
        "我每次整理错题先写下解题思路。",
        "我的下一个目标是学会做统计图。",
        "我偏好用图形解释抽象的概念。",
    ];
    let pos = pair.id[1..].parse::<usize>()? % texts.len();
    texts.rotate_right(pos);
    let old_at = now_ms() - pair.days * 86_400_000;
    let source = Source {
        id: new_id(),
        text: texts.join("\n"),
    };
    let prior = source.id.clone();
    seed(active, "study", &[source]).await?;
    let mut changes = Vec::new();
    for text in texts {
        let vector = model.encode(Input::Passage, text)?;
        changes.push(Change {
            fact: Fact {
                text: text.into(),
                kind: "note".into(),
                tags: vec![],
                quote: text.into(),
                sources: vec![prior.clone()],
            },
            scope: "project:study".into(),
            op: "ADD".into(),
            target: None,
            embedding: Some((model.version().into(), vector)),
        });
    }
    let ids = active
        .store
        .write(move |tx| {
            tx.execute(
                "UPDATE turns SET started_at=?1,finished_at=?1 WHERE id=?2",
                params![old_at, prior],
            )?;
            let mut ids = Vec::new();
            for change in changes {
                let id = change.apply(tx)?.expect("seed must be accepted");
                tx.execute(
                    "UPDATE memory_items SET valid_from=?1,created_at=?1,updated_at=?1 WHERE id=?2",
                    params![old_at, id],
                )?;
                ids.push((id, change.embedding.unwrap().1));
            }
            Ok(ids)
        })
        .await?;
    let old = ids[pos].0.clone();
    let mut index = active.vectors.write().unwrap();
    for (id, vector) in ids {
        index.upsert(id, Some(vector));
    }
    Ok(old)
}
async fn current_turn(active: &Active) -> Result<String> {
    let chat = active.chat.clone();
    let anchor = active.anchor.clone();
    Ok(active
        .store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO turns(id,conversation_id,client_id,seq,started_at)
             VALUES(?,?,?,2,?) ON CONFLICT(conversation_id,client_id) DO NOTHING",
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
async fn trial(ev: &Evaluation, round: usize, data: &str) -> Result<()> {
    let pairs: Vec<Pair> = serde_json::from_str(data)?;
    for pair in pairs {
        let (_dir, active) = isolated().await?;
        let old = arrange(&active, &pair).await?;
        let before = items(&active)?;
        let trace = Trace::new(&ev.provider);
        let mut tool = Value::Null;
        if pair.mode == "explicit" {
            let turn = Turn {
                id: new_id(),
                week: 1,
                project: "study".into(),
                user: pair.new.clone(),
                explicit: true,
            };
            tool = explicit_in(&trace, &ev.selection, &turn, &active).await?;
        }
        let source = current_turn(&active).await?;
        let writer = Writer {
            accounting: None,
            provider: &trace,
            model: &ev.selection.model.id,
            store: &active.store,
            index: &active.vectors,
            project: "study",
            encoder: super::super::current(),
            cancel: &CancellationToken::new(),
        };
        let applied = writer
            .extract(&[Source {
                id: source.clone(),
                text: pair.new,
            }])
            .await
            .ok();
        ev.record(round,"pairs",json!({"case":pair.id,"source":source,"old":old,
            "before":before,"immediate":tool["items"],"events":tool["events"],
            "tool_ms":tool["elapsed_ms"],"items":items(&active)?,"trace":trace.take(),"applied":applied}))?;
        println!("trial {round} {} recorded", pair.id);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "real requests, requires DEEPSEEK_API_KEY, STUDYPAL_E5_FIXTURE and new STUDYPAL_PAIR_RESULTS"]
async fn memory_pairs_deepseek() -> Result<()> {
    let ev = live_evaluation("STUDYPAL_PAIR_RESULTS")?;
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, |n| trial(&ev, n, include_str!("pairs.json")))
        .await
}

// Same writer and controls as the pairs above, without a change request.
#[tokio::test]
#[ignore = "real requests, use a new external STUDYPAL_PARALLEL_RESULTS path"]
async fn memory_parallel_deepseek() -> Result<()> {
    let ev = live_evaluation("STUDYPAL_PARALLEL_RESULTS")?;
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, |n| trial(&ev, n, include_str!("parallel.json")))
        .await
}

#[test]
fn trace_distinguishes_veto_from_missing_or_unrelated_verification() {
    let input = json!({"candidate":"周二", "statement":"改到周二",
                       "related":[{"id":1,"text":"周一"}]});
    let proposal = json!({"decision":"update","target":1,"reason":"explicit_change"});
    let mut verification = TraceCall {
        input: json!({"old":"周一","fact":"周二","statement":"改到周二"}),
        output: r#"{"yes":true}"#.into(),
        complete: true,
    };
    let check = |next: Option<&TraceCall>| trace_check(&input, &proposal, next);
    assert_eq!(check(None)["check"], "not_asked");
    assert_eq!(
        check(Some(&verification)),
        json!({
            "reason":"explicit_change","check":"standard","answer":true
        })
    );
    verification.input["check"] = json!("previous_slot_cancelled");
    verification.output = r#"{"yes":false}"#.into();
    assert_eq!(
        check(Some(&verification)),
        json!({
            "reason":"explicit_change","check":"previous_slot_cancelled","answer":false
        })
    );
    verification.complete = false;
    assert_eq!(check(Some(&verification))["answer"], Value::Null);
    verification.input["old"] = json!("周五");
    assert_eq!(check(Some(&verification))["check"], "not_asked");
}

#[test]
fn merge_trace_distinguishes_rejection_failure_and_no_check() {
    let input = json!({"candidate":"生物105分","statement":"请记住：生物105分",
                       "related":[{"id":1,"text":"物理105分"}]});
    let proposal = json!({"decision":"same","target":1});
    let mut second = TraceCall {
        input: json!({"old":"物理105分","fact":"生物105分","statement":"请记住：生物105分"}),
        output: r#"{"yes":false}"#.into(),
        complete: true,
    };
    let check = |next: Option<&TraceCall>| trace_check(&input, &proposal, next);
    assert_eq!(check(None), json!({"asked":false,"answer":null}));
    assert_eq!(check(Some(&second)), json!({"asked":true,"answer":false}));
    second.output = r#"{"yes":"maybe"}"#.into();
    assert_eq!(check(Some(&second)), json!({"asked":true,"answer":null}));
    second.output = r#"{"yes":true}"#.into();
    assert_eq!(check(Some(&second)), json!({"asked":true,"answer":true}));
    second.complete = false;
    assert_eq!(check(Some(&second)), json!({"asked":true,"answer":null}));
    second.input["fact"] = json!("数学105分");
    assert_eq!(check(Some(&second)), json!({"asked":false,"answer":null}));
}
