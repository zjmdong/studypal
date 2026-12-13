//! The tool framework (H-09).

use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studypal_harness::agent::events::{Card, TurnEvent};
use studypal_harness::llm::types::{
    new_request_id, ChatRequest, Purpose, Reasoning, ToolCall, ToolChoice, Wire,
};
use studypal_harness::registry::executor::{Executor, RegisterError};
use studypal_harness::registry::schema::{openai_tool, tool_schema, ArgsValidator, SpecError};
use studypal_harness::registry::tool::{
    MemoryResults, Permission, ResultStore, Tool, ToolContext, ToolError, ToolResult, ToolSpec,
    DEFAULT_RESULT_LIMIT,
};
use tokio_util::sync::CancellationToken;

/// A tool whose behaviour is a closure, counting its calls.
struct Fake {
    spec: ToolSpec,
    calls: AtomicUsize,
    run: Box<dyn Fn(Value) -> futures_util::future::BoxFuture<'static, ToolResult> + Send + Sync>,
}

#[async_trait]
impl Tool for Fake {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    async fn call(&self, _ctx: &ToolContext, args: Value) -> ToolResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.run)(args).await
    }
}

fn fake<F, Fut>(spec: ToolSpec, run: F) -> Arc<Fake>
where
    F: Fn(Value) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ToolResult> + Send + 'static,
{
    Arc::new(Fake {
        spec,
        calls: AtomicUsize::new(0),
        run: Box::new(move |args| Box::pin(run(args))),
    })
}

fn text_params() -> Value {
    json!({
        "type": "object",
        "properties": {
            "text": {"type": "string", "minLength": 1},
            "times": {"type": "integer", "minimum": 1, "maximum": 3}
        },
        "required": ["text"],
        "additionalProperties": false
    })
}

fn echo() -> Arc<Fake> {
    fake(
        ToolSpec::new("echo", "Repeats the text.", text_params(), Permission::Read),
        |args| async move { ToolResult::ok(args["text"].as_str().unwrap_or_default()) },
    )
}

struct Harness {
    ctx: ToolContext,
    events: Arc<Mutex<Vec<TurnEvent>>>,
    results: Arc<MemoryResults>,
    cancel: CancellationToken,
}

fn harness() -> Harness {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let results = Arc::new(MemoryResults::default());
    let cancel = CancellationToken::new();
    let ctx = ToolContext::new(
        "conv-1",
        "turn-1",
        Arc::new(move |e| sink.lock().unwrap().push(e)),
        cancel.clone(),
        results.clone(),
    );
    Harness {
        ctx,
        events,
        results,
        cancel,
    }
}

fn call(name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: "call-1".into(),
        name: name.into(),
        arguments: arguments.into(),
    }
}

fn executor(tools: &[Arc<Fake>]) -> Executor {
    let mut ex = Executor::new();
    for t in tools {
        ex.register(t.clone()).unwrap();
    }
    ex
}

fn error_kind(result: &ToolResult) -> &'static str {
    result.error.as_ref().map_or("ok", ToolError::kind)
}

#[tokio::test]
async fn a_good_call_runs_and_is_reported() {
    let tool = echo();
    let ex = executor(std::slice::from_ref(&tool));
    let h = harness();
    let result = ex.run(&h.ctx, &call("echo", r#"{"text":"你好"}"#)).await;
    assert_eq!(result, ToolResult::ok("你好"));
    assert_eq!(tool.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        *h.events.lock().unwrap(),
        [
            TurnEvent::ToolStarted {
                call_id: "call-1".into(),
                name: "echo".into(),
                args_preview: "{}".into(),
            },
            TurnEvent::ToolFinished {
                call_id: "call-1".into(),
                ok: true,
                error: None,
                summary: "已完成".into(),
                card: None,
            },
        ]
    );
}

#[tokio::test]
async fn invalid_arguments_go_back_to_the_model_without_running() {
    let tool = echo();
    let ex = executor(std::slice::from_ref(&tool));
    let h = harness();
    let cases = [
        ("not json", "不是合法的 JSON"),
        (r#"{"times":2}"#, "text"),
        (r#"{"text":""}"#, "/text"),
        (r#"{"text":"a","times":9}"#, "/times"),
        (r#"{"text":"a","extra":1}"#, "extra"),
        (r#"["text"]"#, "参数不符合要求"),
        ("", "text"),
    ];
    for (args, mentions) in cases {
        let result = ex.run(&h.ctx, &call("echo", args)).await;
        assert_eq!(error_kind(&result), "invalid_args", "{args}");
        assert!(
            result.content.contains(mentions),
            "{args}: {}",
            result.content
        );
        assert!(result.content.starts_with("工具出错（invalid_args）"));
    }
    assert_eq!(tool.calls.load(Ordering::SeqCst), 0, "never ran");
    let finished = h
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, TurnEvent::ToolFinished { ok: false, .. }))
        .count();
    assert_eq!(finished, cases.len());
}

#[tokio::test]
async fn empty_arguments_count_as_an_empty_object() {
    let tool = fake(
        ToolSpec::new(
            "now",
            "The time.",
            json!({"type": "object", "properties": {}}),
            Permission::Read,
        ),
        |_| async { ToolResult::ok("12:00") },
    );
    let ex = executor(&[tool]);
    let result = ex.run(&harness().ctx, &call("now", "  ")).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn an_unknown_tool_is_not_found() {
    let ex = executor(&[echo()]);
    let result = ex
        .run(&harness().ctx, &call("delete_everything", "{}"))
        .await;
    assert_eq!(error_kind(&result), "not_found");
    assert!(result.content.contains("delete_everything"));
}

#[tokio::test]
async fn a_slow_tool_times_out() {
    let mut spec = ToolSpec::new("slow", "Slow.", text_params(), Permission::Read);
    spec.timeout = Duration::from_millis(50);
    let tool = fake(spec, |_| async {
        tokio::time::sleep(Duration::from_secs(30)).await;
        ToolResult::ok("late")
    });
    let ex = executor(&[tool]);
    let started = Instant::now();
    let result = ex
        .run(&harness().ctx, &call("slow", r#"{"text":"x"}"#))
        .await;
    assert_eq!(error_kind(&result), "timeout");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn cancelling_the_turn_stops_a_running_tool() {
    let tool = fake(
        ToolSpec::new("wait", "Waits.", text_params(), Permission::Read),
        |_| std::future::pending::<ToolResult>(),
    );
    let ex = executor(std::slice::from_ref(&tool));
    let h = harness();
    let cancel = h.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        cancel.cancel();
    });
    let result = ex.run(&h.ctx, &call("wait", r#"{"text":"x"}"#)).await;
    assert_eq!(error_kind(&result), "cancelled");
    assert_eq!(tool.calls.load(Ordering::SeqCst), 1);

    // A tool is not started at all once the turn is cancelled.
    let again = ex.run(&h.ctx, &call("wait", r#"{"text":"x"}"#)).await;
    assert_eq!(error_kind(&again), "cancelled");
    assert_eq!(tool.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn external_tools_need_permission() {
    let tool = fake(
        ToolSpec::new(
            "web_search",
            "Searches the web.",
            text_params(),
            Permission::External,
        ),
        |_| async { ToolResult::ok("found") },
    );
    let mut ex = executor(std::slice::from_ref(&tool));
    let h = harness();
    let args = r#"{"text":"牛顿第二定律"}"#;
    let denied = ex.run(&h.ctx, &call("web_search", args)).await;
    assert_eq!(error_kind(&denied), "denied");
    assert_eq!(tool.calls.load(Ordering::SeqCst), 0);

    ex.allow_external("web_search");
    assert!(ex.run(&h.ctx, &call("web_search", args)).await.is_ok());
    ex.forbid_external("web_search");
    assert_eq!(
        error_kind(&ex.run(&h.ctx, &call("web_search", args)).await),
        "denied"
    );
    assert_eq!(tool.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failures_and_panics_become_errors() {
    let failing = fake(
        ToolSpec::new("fails", "Fails.", text_params(), Permission::Read),
        |_| async { ToolResult::error(ToolError::NotFound("没有这道错题".into())) },
    );
    let panicking = fake(
        ToolSpec::new("panics", "Panics.", text_params(), Permission::Read),
        |_| async { panic!("bug") },
    );
    let ex = executor(&[failing, panicking]);
    let h = harness();
    let args = r#"{"text":"x"}"#;
    let failed = ex.run(&h.ctx, &call("fails", args)).await;
    assert_eq!(error_kind(&failed), "not_found");
    assert!(failed.content.contains("没有这道错题"));
    let panicked = ex.run(&h.ctx, &call("panics", args)).await;
    assert_eq!(error_kind(&panicked), "failed");
    // The executor still works afterwards.
    assert_eq!(
        error_kind(&ex.run(&h.ctx, &call("fails", args)).await),
        "not_found"
    );
}

#[tokio::test]
async fn a_long_result_is_cut_and_the_whole_can_be_fetched_by_id() {
    let mut spec = ToolSpec::new("long", "Long.", text_params(), Permission::Read);
    spec.result_limit = 100;
    let full: String = "第".repeat(150) + &"x".repeat(150);
    let whole = full.clone();
    let tool = fake(spec, move |_| {
        let whole = whole.clone();
        async move { ToolResult::ok(whole) }
    });
    let ex = executor(&[tool]);
    let h = harness();
    let result = ex.run(&h.ctx, &call("long", r#"{"text":"x"}"#)).await;
    assert!(result.is_ok());
    assert_eq!(result.content.chars().count(), 100, "{}", result.content);
    let id = result
        .content
        .rsplit("完整结果编号：")
        .next()
        .unwrap()
        .trim_end_matches('）');
    assert_eq!(id, "result-call-1");
    assert!(full.starts_with(result.content.split('\n').next().unwrap()));
    assert_eq!(h.results.load(id).await.unwrap(), Some(full));

    assert_eq!(
        DEFAULT_RESULT_LIMIT, 4000,
        "the default from harness.md §6.1"
    );
}

#[tokio::test]
async fn a_result_store_failure_still_cuts_the_result() {
    struct Broken;
    #[async_trait]
    impl ResultStore for Broken {
        async fn save(
            &self,
            _: &studypal_harness::registry::tool::CallInfo,
            _: &str,
        ) -> anyhow::Result<String> {
            anyhow::bail!("disk full")
        }
        async fn load(&self, _: &str) -> anyhow::Result<Option<String>> {
            Ok(None)
        }
    }
    let mut spec = ToolSpec::new("long", "Long.", text_params(), Permission::Read);
    spec.result_limit = 50;
    let tool = fake(spec, |_| async { ToolResult::ok("y".repeat(500)) });
    let ex = executor(&[tool]);
    let ctx = ToolContext::new(
        "c",
        "t",
        Arc::new(|_| {}),
        CancellationToken::new(),
        Arc::new(Broken),
    );
    let result = ex.run(&ctx, &call("long", r#"{"text":"x"}"#)).await;
    assert_eq!(result.content.chars().count(), 50);
    assert!(result.content.ends_with("（结果过长，已截断）"));
}

/// A write tool keeping notes, undoable by index.
struct Notes {
    spec: ToolSpec,
    notes: Mutex<Vec<Option<String>>>,
}

#[async_trait]
impl Tool for Notes {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    async fn call(&self, _ctx: &ToolContext, args: Value) -> ToolResult {
        let mut notes = self.notes.lock().unwrap();
        notes.push(Some(args["text"].as_str().unwrap().to_owned()));
        ToolResult {
            content: "已记下".into(),
            receipt: None,
            images: vec![],
            card: Some(Card {
                kind: "note".into(),
                data: json!({"text": args["text"]}),
            }),
            undo_token: Some((notes.len() - 1).to_string()),
            error: None,
        }
    }
    async fn undo(&self, _ctx: &ToolContext, token: &str) -> anyhow::Result<()> {
        let i: usize = token.parse()?;
        let mut notes = self.notes.lock().unwrap();
        let slot = notes
            .get_mut(i)
            .ok_or_else(|| anyhow::anyhow!("no note {i}"))?;
        anyhow::ensure!(slot.take().is_some(), "already undone");
        Ok(())
    }
}

fn notes(undo: bool) -> Arc<Notes> {
    let mut spec = ToolSpec::new("add_note", "Adds a note.", text_params(), Permission::Write);
    spec.undo = undo;
    Arc::new(Notes {
        spec,
        notes: Mutex::new(Vec::new()),
    })
}

#[tokio::test]
async fn a_write_shows_a_card_and_can_be_undone() {
    let tool = notes(true);
    let mut ex = Executor::new();
    ex.register(tool.clone()).unwrap();
    let h = harness();
    let result = ex
        .run(&h.ctx, &call("add_note", r#"{"text":"配方法"}"#))
        .await;
    assert!(result.is_ok());
    let token = result.undo_token.clone().expect("undo token");
    let card = result.card.clone().expect("card");
    assert!(h.events.lock().unwrap().iter().any(|e| matches!(
        e,
        TurnEvent::ToolFinished { card: Some(c), .. } if *c == card
    )));
    assert_eq!(tool.notes.lock().unwrap()[0].as_deref(), Some("配方法"));

    ex.undo(&h.ctx, "add_note", &token).await.unwrap();
    assert_eq!(tool.notes.lock().unwrap()[0], None);
    let twice = ex.undo(&h.ctx, "add_note", &token).await.unwrap_err();
    assert_eq!(twice.kind(), "failed");
    assert!(twice.message().contains("already undone"));
    assert_eq!(
        ex.undo(&h.ctx, "nope", "0").await.unwrap_err().kind(),
        "not_found"
    );
}

#[tokio::test]
async fn a_tool_without_undo_cannot_be_undone() {
    let tool = notes(false);
    let mut ex = Executor::new();
    ex.register(tool.clone()).unwrap();
    let h = harness();
    let result = ex.run(&h.ctx, &call("add_note", r#"{"text":"a"}"#)).await;
    assert_eq!(result.undo_token, None, "no token is handed out");
    let error = ex.undo(&h.ctx, "add_note", "0").await.unwrap_err();
    assert_eq!(error.kind(), "denied");
    assert_eq!(tool.notes.lock().unwrap()[0].as_deref(), Some("a"));
}

#[test]
fn bad_specs_and_duplicates_are_refused() {
    let mut ex = Executor::new();
    ex.register(echo()).unwrap();
    assert_eq!(
        ex.register(echo()).unwrap_err(),
        RegisterError::Duplicate("echo".into())
    );
    let bad = |name: &'static str, params: Value| {
        ArgsValidator::new(&ToolSpec::new(name, "", params, Permission::Read)).unwrap_err()
    };
    assert!(matches!(bad("Echo", text_params()), SpecError::BadName(_)));
    assert!(matches!(
        bad("read-aloud", text_params()),
        SpecError::BadName(_)
    ));
    assert!(matches!(
        bad("x", json!({"type": "string"})),
        SpecError::NotAnObject(_)
    ));
    assert!(matches!(
        bad(
            "x",
            json!({"type": "object", "properties": {"a": {"type": "nope"}}})
        ),
        SpecError::BadSchema { .. }
    ));
    let mut spec = ToolSpec::new("x", "", text_params(), Permission::Read);
    spec.result_limit = 0;
    assert!(matches!(
        ArgsValidator::new(&spec),
        Err(SpecError::NoRoom(_))
    ));
}

#[test]
fn tools_become_openai_definitions_as_requests_send_them() {
    let tool = echo();
    let spec = tool.spec();
    let def = openai_tool(spec);
    assert_eq!(
        def,
        json!({"type": "function", "function": {
            "name": "echo", "description": "Repeats the text.", "parameters": text_params()}})
    );
    let mut ex = Executor::new();
    ex.register(tool.clone()).unwrap();
    let schemas = ex.schemas(&["echo", "missing"]);
    assert_eq!(schemas, [tool_schema(spec)]);
    let request = ChatRequest {
        model: "m".into(),
        messages: Vec::new(),
        tools: schemas,
        tool_choice: ToolChoice::Auto,
        response_format: None,
        max_output: None,
        reasoning: Reasoning::Default,
        purpose: Purpose::Live,
        request_id: new_request_id(),
    };
    assert_eq!(request.body(&Wire::default())["tools"][0], def);
}

#[tokio::test]
async fn previews_omit_untrusted_arguments_and_result_contents() {
    let ex = executor(&[echo()]);
    let h = harness();
    let long = "长".repeat(500);
    ex.run(&h.ctx, &call("echo", &format!(r#"{{"text":"{long}"}}"#)))
        .await;
    let events = h.events.lock().unwrap();
    let TurnEvent::ToolStarted { args_preview, .. } = &events[0] else {
        panic!()
    };
    assert_eq!(args_preview, "{}");
    let TurnEvent::ToolFinished { summary, .. } = &events[1] else {
        panic!()
    };
    assert_eq!(summary, "已完成");
}

#[tokio::test]
async fn pdf_failures_have_codes_and_numeric_params() {
    use studypal_harness::pdf::{PageSource, ReadPdf};
    struct Lecture;

    #[async_trait]
    impl PageSource for Lecture {
        async fn read(&self, id: &str, pages: &[u32], _: bool) -> Result<Vec<String>, ToolError> {
            if id != "lecture" {
                return Err(ToolError::FileMissing);
            }
            if let Some(&page) = pages.iter().find(|&&p| p > 86) {
                return Err(ToolError::PageOutOfRange { page, total: 86 });
            }
            Ok(vec!["private lesson".to_owned(); pages.len()])
        }
    }
    let mut ex = Executor::new();
    ex.register(Arc::new(ReadPdf::new(Arc::new(Lecture))))
        .unwrap();
    for (id, range, mode, code, params) in [
        (
            "lecture",
            "92",
            "text",
            "page_out_of_range",
            json!({"page":92, "total":86}),
        ),
        (
            "lecture",
            "1-5",
            "image",
            "too_many_pages",
            json!({"max":4}),
        ),
        (
            "lecture",
            "1-21",
            "text",
            "too_many_pages",
            json!({"max":20}),
        ),
        ("lecture", "3-2", "text", "bad_pages", json!({})),
        ("lecture", "0", "image", "bad_pages", json!({})),
        ("gone", "1", "image", "file_missing", json!({})),
    ] {
        let h = harness();
        let args = json!({"attachment_id": id, "pages": range, "mode": mode});
        let result = ex.run(&h.ctx, &call("read_pdf", &args.to_string())).await;
        assert!(!result.is_ok());
        let events = h.events.lock().unwrap();
        let TurnEvent::ToolStarted { args_preview, .. } = &events[0] else {
            panic!()
        };
        assert_eq!(serde_json::from_str::<Value>(args_preview).unwrap(), args);
        let finished = json!(&events[1]);
        assert_eq!(finished["error"]["code"], code);
        assert_eq!(finished["error"]["params"], params);
        assert_eq!(finished["summary"], finished["error"]["message"]);
        if code == "page_out_of_range" {
            assert_eq!(finished["summary"], "这份讲义只有 86 页，没有第 92 页。");
        }
    }
}

#[tokio::test]
async fn tool_events_never_echo_internal_failures_or_sensitive_queries() {
    let spec = ToolSpec::new(
        "search_memory",
        "search",
        json!({"type":"object"}),
        Permission::Read,
    );
    let tool = fake(spec, |_| async {
        let private = r"超时 第 99 页 sk-test https://example.invalid C:\private\notes";
        ToolResult::error(ToolError::Failed(private.into()))
    });
    let ex = executor(&[tool]);
    for query in [
        "sk-test",
        "https://example.invalid",
        "C:\\private",
        "/home/student",
        "Bearer private",
        "data:image/jpeg;base64,AAAA",
    ] {
        let h = harness();
        let args = json!({"query": query, "extra": "secret"});
        let result = ex
            .run(&h.ctx, &call("search_memory", &args.to_string()))
            .await;
        assert_eq!(
            result.content,
            "工具出错（failed）：工具未能完成，请稍后重试。"
        );
        let events = json!(&*h.events.lock().unwrap());
        assert_eq!(events[0]["args_preview"], "{}");
        assert_eq!(events[1]["error"]["code"], "failed");
        let data = events.to_string();
        for forbidden in [
            "sk-test",
            "example.invalid",
            "private",
            "secret",
            "99",
            "超时",
            query,
        ] {
            assert!(!data.contains(forbidden));
        }
    }

    let h = harness();
    let args = json!({"query": "长".repeat(100), "extra": "private"});
    ex.run(&h.ctx, &call("search_memory", &args.to_string()))
        .await;
    let events = h.events.lock().unwrap();
    let TurnEvent::ToolStarted { args_preview, .. } = &events[0] else {
        panic!()
    };
    let preview: Value = serde_json::from_str(args_preview).unwrap();
    assert_eq!(preview, json!({"query":"长".repeat(80)}));
}
