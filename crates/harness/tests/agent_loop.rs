use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studypal_harness::agent::events::{Envelope, EventBus, EventSink, TurnEvent, TurnStatus};
use studypal_harness::agent::r#loop::*;
use studypal_harness::channels::output::{Line, ReplyEnd, ReplyProcessor, Sentences};
use studypal_harness::llm::*;
use studypal_harness::registry::executor::Executor;
use studypal_harness::registry::tool::*;
use studypal_harness::testing::*;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Events(Mutex<Vec<TurnEvent>>);
impl EventSink for Events {
    fn send(&self, envelope: &Envelope) {
        self.0.lock().unwrap().push(envelope.event.clone());
    }
}

#[derive(Default, Clone)]
struct Output {
    deltas: Arc<Mutex<Vec<String>>>,
    cancel_on_text: Option<CancellationToken>,
}
impl ReplyProcessor for Output {
    type Item = Line;
    fn push(&mut self, text: &str, _: &mut Vec<Line>) -> anyhow::Result<()> {
        self.deltas.lock().unwrap().push(text.into());
        if let Some(cancel) = &self.cancel_on_text {
            cancel.cancel()
        }
        Ok(())
    }
    fn finish(&mut self, _: ReplyEnd, _: &mut Vec<Line>) -> anyhow::Result<()> {
        Ok(())
    }
}
#[derive(Default)]
struct Log(Vec<Message>);
impl History for Log {
    fn record(&mut self, message: &Message) {
        self.0.push(message.clone())
    }
}

struct TestTool {
    spec: ToolSpec,
    order: Arc<Mutex<Vec<String>>>,
    reads: tokio::sync::Barrier,
    cancel: CancellationToken,
}
#[async_trait]
impl Tool for TestTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    async fn call(&self, ctx: &ToolContext, args: Value) -> ToolResult {
        self.order
            .lock()
            .unwrap()
            .push(format!("start {}", ctx.call_id));
        match args["op"].as_str() {
            Some("wait_read") => {
                self.reads.wait().await;
            }
            Some("cancel") => {
                self.cancel.cancel();
                ctx.cancel.cancelled().await;
            }
            Some("hang") => std::future::pending().await,
            _ => tokio::task::yield_now().await,
        }
        self.order
            .lock()
            .unwrap()
            .push(format!("end {}", ctx.call_id));
        let mut result = ToolResult::ok(format!("result {}", ctx.call_id));
        if args["op"] == "invalid" {
            return ToolResult::error(ToolError::InvalidArgs("invalid".into()));
        }
        if let Some(op @ ("receipt" | "partial" | "denied")) = args["op"].as_str() {
            if op == "denied" {
                result = ToolResult::error(ToolError::Denied("denied".into()));
            }
            result.receipt = Some(ToolReceipt {
                text: format!("local {}", ctx.call_id),
                complete: op != "partial",
            });
        }
        result
    }
}

struct Case {
    fake: FakeProvider,
    executor: Executor,
    tools: Vec<Arc<TestTool>>,
    request: ChatRequest,
    budget: Budget,
    choices: &'static [ToolChoice],
    cancel: CancellationToken,
    history: Log,
    reply: Output,
    sentences: bool,
    events: Arc<Events>,
    order: Arc<Mutex<Vec<String>>>,
}

impl Case {
    fn new(scripts: impl IntoIterator<Item = Script>) -> Self {
        let cancel = CancellationToken::new();
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut executor = Executor::new();
        let mut tools = Vec::new();
        for (name, perm) in [("read", Permission::Read), ("write", Permission::Write)] {
            let tool = Arc::new(TestTool {
                spec: ToolSpec::new(name, "fixture", json!({"type":"object"}), perm),
                order: order.clone(),
                reads: tokio::sync::Barrier::new(2),
                cancel: cancel.clone(),
            });
            executor.register(tool.clone()).unwrap();
            tools.push(tool);
        }
        let request = ChatRequest {
            tools: executor.schemas(&["read", "write"]),
            model: "fake".into(),
            messages: vec![Message::User(Content::Text("question".into()))],
            tool_choice: ToolChoice::Auto,
            response_format: Some(ResponseFormat::JsonObject),
            max_output: Some(8192),
            reasoning: Reasoning::Off,
            purpose: Purpose::Live,
            request_id: new_request_id(),
        };
        Self {
            fake: FakeProvider::with(scripts),
            tools,
            executor,
            order,
            cancel,
            request,
            budget: Budget::default(),
            choices: &[ToolChoice::Auto, ToolChoice::None],
            reply: Output::default(),
            sentences: false,
            history: Log::default(),
            events: Arc::default(),
        }
    }
    fn tool_failure(&self, id: &str, expected: &str) {
        let events = self.events.0.lock().unwrap();
        let starts = events
            .iter()
            .filter(|e| matches!(e, TurnEvent::ToolStarted { call_id, .. } if call_id == id));
        let ends = events.iter().filter_map(|e| match e {
            TurnEvent::ToolFinished { call_id, error, .. } if call_id == id => {
                Some(error.as_ref().unwrap().code)
            }
            _ => None,
        });
        assert_eq!(starts.count(), 1);
        assert_eq!(ends.collect::<Vec<_>>(), [expected]);
    }

    async fn run(&mut self, status: TurnStatus) -> Duration {
        let turn = EventBus::new(64, vec![self.events.clone()]).start_turn("conv", "tutor", "fake");
        let allowed: Vec<_> = self.tools.iter().map(|tool| tool.spec()).collect();
        let mut agent = AgentLoop {
            accounting: None,
            provider: &self.fake,
            executor: &self.executor,
            allowed: &allowed,
            results: Arc::new(MemoryResults::default()),
            reply: &mut || {
                if self.sentences {
                    Box::new(Sentences::new(true))
                } else {
                    Box::new(self.reply.clone())
                }
            },
            history: &mut self.history,
            budget: self.budget,
            tool_choices: self.choices,
            next_request: append_messages,
        };
        let request = self.request.clone();
        let probe = Probe::start();
        fn sendable<F: std::future::Future + Send>(future: F) -> F {
            future
        }
        assert_eq!(
            sendable(agent.run(request, turn, self.cancel.clone())).await,
            status
        );
        let elapsed = probe.until_first_call(&self.fake).unwrap();
        let events = self.events.0.lock().unwrap();
        assert!(matches!(events.first(), Some(TurnEvent::Started { .. })));
        assert_eq!(events.last(), Some(&TurnEvent::Finished { status }));
        assert_eq!(events.iter().filter(|e| e.is_finished()).count(), 1);
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, TurnEvent::Usage { .. }))
                .count(),
            1
        );
        elapsed
    }
}

#[tokio::test]
async fn only_a_complete_first_receipt_can_finish_a_turn() {
    let call = |op: &str| Script::call("a", "write", &json!({"op":op}).to_string());
    let pair = Script::new()
        .tool_call(0, "a", "write", &[r#"{"op":"receipt"}"#])
        .tool_call(1, "b", "write", &[r#"{"op":"receipt"}"#])
        .done(FinishReason::ToolCalls);
    for (script, direct, expected) in [
        (call("receipt"), true, vec!["local a"]),
        (call("receipt"), false, vec!["local a", "answer"]),
        (call("partial"), true, vec!["local a", "answer"]),
        (call("denied"), true, vec!["answer"]),
        (pair, true, vec!["local a", "local b", "answer"]),
    ] {
        let mut c = Case::new([
            script,
            Script::answer(r#"{"sentences":[{"display":"answer","speech":"answer"}]}"#),
        ]);
        c.sentences = true;
        c.choices = &[ToolChoice::Auto, ToolChoice::Required];
        if direct {
            c.executor.require_first("write");
        }
        c.run(TurnStatus::Completed).await;
        let events = c.events.0.lock().unwrap();
        let spoken: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Sentence { display, speech } => {
                    assert_eq!(display, speech);
                    Some(display.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(spoken, expected);
        assert_eq!(
            c.fake.calls(),
            if expected.ends_with(&["answer"]) {
                2
            } else {
                1
            }
        );
        assert!(c
            .fake
            .requests()
            .iter()
            .all(|r| r.messages.iter().all(
                |m| !matches!(m, Message::Tool { content, .. } if content.contains("local "))
            )));
    }
}

#[tokio::test]
async fn a_required_call_is_asked_for_again_when_the_model_only_talks() {
    let talk = || Script::answer(r#"{"sentences":[{"display":"记住了","speech":"记住了"}]}"#);
    let receipt = || Script::call("a", "write", r#"{"op":"receipt"}"#);
    for (scripts, reasoning, status, calls) in [
        (
            vec![talk(), receipt()],
            Reasoning::Off,
            TurnStatus::Completed,
            2,
        ),
        (
            vec![receipt()],
            Reasoning::Effort(Effort::High),
            TurnStatus::Completed,
            1,
        ),
        (vec![talk(), talk()], Reasoning::Off, TurnStatus::Failed, 2),
    ] {
        let mut c = Case::new(scripts);
        c.sentences = true;
        c.request.reasoning = reasoning;
        c.choices = &[ToolChoice::Auto, ToolChoice::Required];
        c.executor.require_first_always("write");
        c.run(status).await;
        assert_eq!(c.fake.calls(), calls);
        let requests = c.fake.requests();
        assert!(requests
            .iter()
            .all(|r| r.tool_choice == ToolChoice::Required));
        // A promise without the call never reaches the student.
        let events = c.events.0.lock().unwrap();
        assert!(!events
            .iter()
            .any(|e| matches!(e, TurnEvent::Sentence { display, .. } if display == "记住了")));
    }
}

#[tokio::test]
async fn a_corrected_first_receipt_can_finish_only_after_argument_rejections() {
    let call = |id, name, op| Script::call(id, name, &json!({"op":op}).to_string());
    let pair = Script::new()
        .tool_call(0, "a", "write", &[r#"{"op":"invalid"}"#])
        .tool_call(1, "b", "write", &[r#"{"op":"invalid"}"#])
        .done(FinishReason::ToolCalls);
    for (prefix, complete) in [
        (vec![call("a", "write", "invalid")], true),
        (vec![call("a", "write", "denied")], false),
        (vec![call("a", "write", "partial")], false),
        (vec![call("a", "write", "ok")], false),
        (vec![pair], false),
        (
            vec![call("a", "write", "invalid"), call("b", "read", "invalid")],
            false,
        ),
        (
            vec![call("a", "write", "ok"), call("b", "write", "invalid")],
            false,
        ),
    ] {
        let count = prefix.len();
        let mut c = Case::new(prefix.into_iter().chain([
            call("corrected", "write", "receipt"),
            Script::answer(r#"{"sentences":[{"display":"answer","speech":"answer"}]}"#),
        ]));
        c.sentences = true;
        c.budget.tool_rounds = 4;
        c.choices = &[ToolChoice::Auto, ToolChoice::Required];
        c.executor.require_first("write");
        c.run(TurnStatus::Completed).await;
        assert_eq!(c.fake.calls(), count + 1 + usize::from(!complete));
        let events = c.events.0.lock().unwrap();
        assert_eq!(
            events.iter().filter(|e| matches!(e, TurnEvent::Sentence { display, .. } if display == "local corrected")).count(),
            1
        );
    }
}

#[tokio::test]
async fn sentence_parser_starts_fresh_after_tools_and_handles_length_limit() {
    let mut c = Case::new([
        Script::call("a", "read", "{}"),
        Script::new()
            .text(r#"{"sentences":[{"display":"第一句","speech":"第一句"},"#)
            .text(r#"{"display":"未完成"#)
            .done(FinishReason::Length),
    ]);
    c.sentences = true;
    c.run(TurnStatus::Completed).await;
    let events = c.events.0.lock().unwrap();
    let lines: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Sentence { display, .. } => Some(display.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "第一句");
    assert!(lines[1].contains("太长"));
}

#[tokio::test]
async fn sentence_parser_errors_reach_the_student_verbatim() {
    let partial = r#"{"sentences":[{"display":"还没写完"#;
    for (script, attempts, code, message) in [
        (
            Script::answer(r#"{"sentences":[{"display":"","speech":"朗读"}]}"#),
            2,
            ErrorCode::Internal,
            "模型返回空句",
        ),
        (
            Script::answer(partial),
            2,
            ErrorCode::Internal,
            "模型未返回完整的字幕与朗读稿",
        ),
        (
            Script::new().text(partial).done(FinishReason::Length),
            1,
            ErrorCode::Internal,
            "回答太长，超出了单次回答的长度上限，请把问题拆开问",
        ),
        (
            Script::new().text(partial),
            1,
            ErrorCode::Network,
            "回答连接提前结束，请重试",
        ),
        (
            Script::new()
                .text(partial)
                .error(ErrorCode::Network, "private transport detail"),
            1,
            ErrorCode::Network,
            "回答连接提前结束，请重试",
        ),
    ] {
        let mut c = Case::new([script.clone(), script]);
        c.sentences = true;
        c.run(TurnStatus::Failed).await;
        assert_eq!(c.fake.calls(), attempts);
        let events = c.events.0.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, TurnEvent::Error { .. }))
                .count(),
            1
        );
        assert_eq!(
            events[events.len() - 2],
            TurnEvent::Error {
                code,
                message: message.into()
            }
        );
    }
}

#[tokio::test]
async fn malformed_followup_retries_only_the_answer_without_replaying_the_write() {
    let answer = r#"{"sentences":[{"display":"好","speech":"好"}]}"#;
    let mut c = Case::new([
        Script::call("save", "write", "{}"),
        Script::new()
            .text(r#"{"sentences":[{"display":"bad","speech":""}]}"#)
            .usage(7, 3, 5)
            .done(FinishReason::Stop),
        Script::new()
            .text(answer)
            .usage(15, 8, 3)
            .done(FinishReason::Stop),
    ]);
    c.sentences = true;
    c.budget.tool_rounds = 1;
    c.run(TurnStatus::Completed).await;
    assert_eq!(*c.order.lock().unwrap(), ["start save", "end save"]);
    let mut requests = c.fake.requests();
    assert_eq!(requests.len(), 3);
    assert_ne!(requests[1].request_id, requests[2].request_id);
    requests[2].request_id = requests[1].request_id;
    // A model that skipped JSON mode for its tools must use it now.
    assert_eq!(
        requests[2].response_format,
        Some(ResponseFormat::JsonStrict)
    );
    requests[2].response_format = requests[1].response_format;
    assert_eq!(requests[1], requests[2]);
    assert_eq!(requests[2].tool_choice, ToolChoice::None);
    assert!(
        matches!(&c.history.0[..],[Message::Assistant{..},Message::Tool{..},Message::Assistant{content:Some(s),..}] if s==answer)
    );
    assert!(c.events.0.lock().unwrap().contains(&TurnEvent::Usage {
        input: 22,
        cached: 11,
        output: 8
    }));
}

#[tokio::test]
async fn a_format_retry_after_tools_must_not_repeat_a_write_even_with_a_new_call_id() {
    for (rounds, second_id) in [(20, "save"), (20, "another"), (1, "another"), (2, "mixed")] {
        let repeated = if second_id == "mixed" {
            Script::new()
                .text(r#"{"sentences":[{"display":"好","speech":"好"}]}"#)
                .tool_call(0, second_id, "write", &["{}"])
                .done(FinishReason::ToolCalls)
        } else {
            Script::call(second_id, "write", "{}")
        };
        let mut c = Case::new([
            Script::call("save", "write", "{}"),
            Script::answer("{"),
            repeated,
        ]);
        c.sentences = true;
        c.budget.tool_rounds = rounds;
        c.run(TurnStatus::Failed).await;
        assert_eq!(c.fake.calls(), 3);
        assert_eq!(*c.order.lock().unwrap(), ["start save", "end save"]);
        let events = c.events.0.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, TurnEvent::Sentence { .. })),
            second_id == "mixed"
        );
        assert!(events.contains(&TurnEvent::Error {
            code: ErrorCode::Internal,
            message: "模型未返回完整的字幕与朗读稿".into(),
        }));
    }
}

#[tokio::test]
async fn a_sentence_in_this_or_a_previous_tool_round_blocks_format_retry() {
    let first = r#"{"sentences":[{"display":"第一句","speech":"第一句"},"#;
    for scripts in [
        vec![Script::answer(first)],
        vec![
            Script::new()
                .text(first)
                .tool_call(0, "a", "read", &["{}"])
                .done(FinishReason::ToolCalls),
            Script::answer("{"),
        ],
    ] {
        let count = scripts.len();
        let mut c = Case::new(scripts);
        c.sentences = true;
        c.run(TurnStatus::Failed).await;
        assert_eq!(c.fake.calls(), count);
        assert_eq!(
            c.events
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, TurnEvent::Sentence { .. }))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn cancellation_while_waiting_for_a_bad_line_usage_trailer_does_not_retry() {
    let mut c = Case::new([Script::new()
        .text(r#"{"sentences":[{"display":"bad","speech":""}]}"#)
        .delay(Duration::from_secs(60))
        .done(FinishReason::Stop)]);
    c.sentences = true;
    let cancel = c.cancel.clone();
    let fake = c.fake.clone();
    let stop = async move {
        while fake.calls() == 0 {
            tokio::task::yield_now().await;
        }
        cancel.cancel();
    };
    tokio::join!(c.run(TurnStatus::Cancelled), stop);
    assert_eq!(c.fake.calls(), 1);
}

#[tokio::test]
async fn direct_answer_starts_immediately_and_streams_text() {
    let mut samples = vec![];
    for _ in 0..50 {
        let mut c = Case::new([Script::new().text("a").text("b").done(FinishReason::Stop)]);
        c.request.tools.clear();
        samples.push(c.run(TurnStatus::Completed).await);
        assert_eq!(c.fake.requests(), [c.request]);
        assert_eq!(*c.reply.deltas.lock().unwrap(), ["a", "b"]);
        assert!(matches!(
            c.events.0.lock().unwrap().as_slice(),
            [
                TurnEvent::Started { .. },
                TurnEvent::Text { .. },
                TurnEvent::Text { .. },
                TurnEvent::Usage { .. },
                TurnEvent::Finished { .. }
            ]
        ));
    }
    let overhead = Overhead::of(&samples).unwrap();
    println!("input to chat: {overhead:?}");
    assert!(overhead.within(OVERHEAD_LIMIT));
}

#[tokio::test]
async fn a_tool_round_appends_messages_and_accumulates_usage() {
    let mut c = Case::new([
        Script::new()
            .text("checking")
            .tool_call(0, "a", "read", &["{", "}"])
            .usage(7, 3, 5)
            .done(FinishReason::ToolCalls),
        Script::new()
            .text("answer")
            .usage(15, 8, 3)
            .done(FinishReason::Stop),
    ]);
    c.run(TurnStatus::Completed).await;
    let requests = c.fake.requests();
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].request_id, requests[1].request_id);
    assert_eq!(requests[1].messages[1..], c.history.0[..2]);
    assert!(
        matches!(&requests[1].messages[1], Message::Assistant{content:Some(t),tool_calls,..} if t=="checking" && tool_calls[0].arguments=="{}")
    );
    assert!(
        matches!(&requests[1].messages[2], Message::Tool{call_id,content} if call_id=="a" && content=="result a")
    );
    assert_eq!(requests[1].tool_choice, ToolChoice::Auto);
    assert!(c.events.0.lock().unwrap().contains(&TurnEvent::Usage {
        input: 22,
        cached: 11,
        output: 8
    }));
}

#[tokio::test]
async fn two_tool_rounds_then_exactly_one_final_request_for_both_presets() {
    for none in [true, false] {
        let mut c = Case::new([
            Script::call("a", "read", "{}"),
            Script::call("b", "write", "{}"),
            Script::answer("done"),
        ]);
        if !none {
            c.choices = &[ToolChoice::Auto];
        }
        c.run(TurnStatus::Completed).await;
        let requests = c.fake.requests();
        assert_eq!(requests.len(), 3);
        let body = requests[2].body(&Wire::default());
        assert_eq!(body["max_tokens"], 8192);
        assert_eq!(
            body["messages"][5]["content"],
            "请根据已有信息作答，不要再调用工具"
        );
        if none {
            assert_eq!(body["tool_choice"], "none");
        } else {
            assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
        }
    }
}

#[tokio::test]
async fn time_limit_stops_a_tool_and_leaves_the_final_answer_unlimited() {
    let mut c = Case::new([
        Script::call("a", "read", r#"{"op":"hang"}"#),
        Script::new()
            .delay(Duration::from_millis(80))
            .text("long answer")
            .done(FinishReason::Stop),
    ]);
    c.budget.tool_time = Duration::from_millis(30);
    c.run(TurnStatus::Completed).await;
    assert!(matches!(&c.history.0[1], Message::Tool{content,..} if content.contains("timeout")));
    c.tool_failure("a", "timeout");
    assert_eq!(*c.reply.deltas.lock().unwrap(), ["long answer"]);
    assert_eq!(c.fake.requests()[1].tool_choice, ToolChoice::None);
}

#[tokio::test]
async fn ordinary_answer_with_tools_offered_can_outlive_tool_time() {
    let mut c = Case::new([Script::new()
        .delay(Duration::from_millis(40))
        .text("done")
        .done(FinishReason::Stop)]);
    c.budget.tool_time = Duration::from_millis(10);
    c.run(TurnStatus::Completed).await;
    assert_eq!(c.fake.calls(), 1);
}

#[tokio::test]
async fn tool_errors_go_back_to_model_and_unoffered_tools_never_run() {
    let mut c = Case::new([
        Script::new()
            .tool_call(0, "a", "read", &["bad"])
            .tool_call(1, "b", "write", &["{}"])
            .done(FinishReason::ToolCalls),
        Script::answer("answer"),
    ]);
    c.request.tools.retain(|s| s.name == "read");
    c.run(TurnStatus::Completed).await;
    assert!(
        matches!(&c.fake.requests()[1].messages[2], Message::Tool{content,..} if content.contains("invalid_args"))
    );
    assert!(
        matches!(&c.fake.requests()[1].messages[3], Message::Tool{content,..} if content.contains("denied"))
    );
    c.tool_failure("a", "failed");
    c.tool_failure("b", "denied");
    assert!(c.order.lock().unwrap().is_empty());
}

#[tokio::test]
async fn model_failure_before_or_during_stream_fails_the_turn() {
    for script in [
        Script::refuse(ErrorCode::Network, "private fixture text"),
        Script::new()
            .text("partial")
            .error(ErrorCode::Network, "private fixture text"),
    ] {
        let mut c = Case::new([script]);
        c.run(TurnStatus::Failed).await;
        let events = c.events.0.lock().unwrap();
        assert!(
            matches!(&events[events.len()-2], TurnEvent::Error{code:ErrorCode::Network,message} if !message.contains("fixture"))
        );
    }

    // An unfinished sentence document must not mask an explicit provider error.
    for code in [ErrorCode::Internal, ErrorCode::Timeout] {
        let failure = Script::new()
            .text("partial")
            .error(code, "private provider detail");
        for scripts in [vec![failure.clone()], vec![Script::answer("{"), failure]] {
            let count = scripts.len();
            let mut c = Case::new(scripts);
            c.sentences = true;
            c.run(TurnStatus::Failed).await;
            assert_eq!(c.fake.calls(), count);
            let events = c.events.0.lock().unwrap();
            assert_eq!(
                events[events.len() - 2],
                TurnEvent::Error {
                    code,
                    message: code.user_message(Language::Chinese).into(),
                }
            );
        }
    }
}

#[tokio::test]
async fn cancel_in_model_stream_or_tool_saves_generated_messages() {
    let mut c = Case::new([Script::new()
        .text("partial")
        .delay(Duration::from_secs(60))
        .text("late")]);
    c.reply.cancel_on_text = Some(c.cancel.clone());
    c.run(TurnStatus::Cancelled).await;
    assert!(matches!(&c.history.0[..],[Message::Assistant{content:Some(t),..}] if t=="partial"));
    let mut c = Case::new([Script::new()
        .tool_call(0, "a", "write", &["{}"])
        .tool_call(1, "b", "read", &[r#"{"op":"cancel"}"#])
        .done(FinishReason::ToolCalls)]);
    c.run(TurnStatus::Cancelled).await;
    assert_eq!(c.fake.calls(), 1);
    c.tool_failure("b", "cancelled");
    assert!(matches!(&c.history.0[1], Message::Tool{content,..} if content=="result a"));
}

#[tokio::test]
async fn parallel_reads_join_in_model_order_and_writes_are_barriers() {
    let mut c = Case::new([
        Script::new()
            .tool_call(0, "a", "read", &[r#"{"op":"wait_read"}"#])
            .tool_call(1, "b", "read", &[r#"{"op":"wait_read"}"#])
            .tool_call(2, "c", "write", &["{}"])
            .tool_call(3, "d", "write", &["{}"])
            .done(FinishReason::ToolCalls),
        Script::answer("ok"),
    ]);
    tokio::time::timeout(Duration::from_secs(3), c.run(TurnStatus::Completed))
        .await
        .unwrap();
    let order = c.order.lock().unwrap();
    assert_eq!(&order[..2], ["start a", "start b"]);
    assert_eq!(&order[4..], ["start c", "end c", "start d", "end d"]);
    let ids: Vec<_> = c
        .history
        .0
        .iter()
        .filter_map(|m| match m {
            Message::Tool { call_id, .. } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["a", "b", "c", "d"]);
}

#[tokio::test]
async fn private_reasoning_survives_tool_rounds_but_never_becomes_a_caption() {
    use studypal_harness::llm::{Effort, ReasoningField, Wire};
    for purpose in [Purpose::Live, Purpose::Chat] {
        for level in [Effort::Low, Effort::High, Effort::Max] {
            let mut c = Case::new([
                Script::new()
                    .reasoning("private")
                    .tool_call(0, "r", "read", &["{}"])
                    .done(FinishReason::ToolCalls),
                Script::new()
                    .reasoning("second")
                    .text(r#"{"sentences":[{"display":"完成","speech":"完成"}]}"#)
                    .done(FinishReason::Stop),
            ]);
            c.sentences = true;
            c.request.reasoning = Reasoning::Effort(level);
            c.request.purpose = purpose;
            c.run(TurnStatus::Completed).await;
            let wire = Wire {
                reasoning: ReasoningField::Thinking,
                ..Default::default()
            };
            let mut sent = c.fake.requests().pop().unwrap();
            let body = sent.body(&wire);
            assert_eq!(body["reasoning_effort"], json!(level));
            assert_eq!(body["messages"][1]["reasoning_content"], "private");
            assert_eq!(body["response_format"]["type"], "json_object");
            assert_eq!(
                sent.reasoning.output(8192),
                if level == Effort::Max { 131072 } else { 65536 }
            );
            sent.tools.clear();
            assert!(sent.body(&wire)["messages"][1]
                .get("reasoning_content")
                .is_none());
            let events = c.events.0.lock().unwrap();
            assert_eq!(
                events
                    .iter()
                    .filter(|e| matches!(e, TurnEvent::ReasoningDone { .. }))
                    .count(),
                2
            );
            assert!(events.iter().any(|e|matches!(e,TurnEvent::Sentence{display,speech} if display=="完成" && speech=="完成")));
            assert!(!events
                .iter()
                .any(|e| matches!(e,TurnEvent::Text{delta} if delta.contains("private"))));
        }
    }
}
