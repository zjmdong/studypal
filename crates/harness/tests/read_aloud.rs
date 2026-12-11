//! The `read_aloud` tool (H-15) against a local mock speech service: argument checks,
//! its place in the speech queue behind the answer, cancelling, slow reading where the
//! service cannot, and offering it only where JSON mode and tools work together.

mod mock_http;

use base64::{engine::general_purpose::STANDARD, Engine};
use mock_http::{endpoint, Reply, Server};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studypal_harness::channels::endpoint::{Endpoint, Provider};
use studypal_harness::channels::speech::{SpeechQueue, Spoken, Synthesizer};
use studypal_harness::llm::catalog::{select_for_settings, ChatSettings, ModelNeed};
use studypal_harness::llm::provider::Provider as _;
use studypal_harness::llm::types::{
    ChatRequest, Message, Purpose, ResponseFormat, ToolCall, ToolChoice, Wire,
};
use studypal_harness::registry::executor::Executor;
use studypal_harness::registry::read_aloud::{self, ReadAloud, MAX_CHARS};
use studypal_harness::registry::tool::{MemoryResults, ToolContext, ToolError, ToolResult};
use studypal_harness::testing::{FakeProvider, Script};
use tokio_util::sync::CancellationToken;

type Heard = Arc<Mutex<Vec<(&'static str, usize)>>>;

/// A queue speaking through `ep`, the tool reading into it, and what was heard: each
/// piece of audio tagged with who said it.
fn setup(ep: Endpoint) -> (Arc<SpeechQueue>, Executor, Heard) {
    let speech = Arc::new(SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        ep,
        "",
    )));
    let heard: Heard = Arc::default();
    let sink = heard.clone();
    let tool = ReadAloud::new(
        speech.clone(),
        Arc::new(move |chunk| sink.lock().unwrap().push(("tool", chunk.len()))),
    );
    let mut executor = Executor::new();
    executor.register(Arc::new(tool)).unwrap();
    (speech, executor, heard)
}

fn context(cancel: &CancellationToken) -> ToolContext {
    ToolContext::new(
        "conv-1",
        "turn-1",
        Arc::new(|_| {}),
        cancel.clone(),
        Arc::new(MemoryResults::default()),
    )
}

async fn call(executor: &Executor, cancel: &CancellationToken, args: Value) -> ToolResult {
    let call = ToolCall {
        id: "call-1".into(),
        name: "read_aloud".into(),
        arguments: args.to_string(),
    };
    executor.run(&context(cancel), &call).await
}

fn pcm() -> Reply {
    Reply::ok("audio/pcm", vec![vec![1, 2, 3, 4]; 3])
}

/// Waits until the server has seen `n` requests.
async fn requests(server: &Server, n: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while server.seen().len() < n {
        assert!(
            Instant::now() < deadline,
            "only {} requests",
            server.seen().len()
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits until the queue is idle: a plain `say` gets its turn only after everything
/// queued before it.
async fn drained(speech: &SpeechQueue) {
    let never = CancellationToken::new();
    let _ = tokio::time::timeout(
        Duration::from_secs(5),
        speech.say("", &never, |_| {}), // its own failure (empty audio) does not matter
    )
    .await
    .expect("queue never drained");
}

#[tokio::test]
async fn bad_arguments_are_refused_before_anything_is_read() {
    let server = Server::start(pcm()).await;
    let (_, executor, heard) = setup(endpoint(&server, None, "", "tts-1"));
    let cancel = CancellationToken::new();
    let long = "字".repeat(MAX_CHARS + 1);
    for args in [
        json!({}),
        json!({"text": ""}),
        json!({"text": "  \n "}),
        json!({"text": long}),
        json!({"text": "apple", "language": "fr"}),
        json!({"text": "apple", "pace": "fast"}),
        json!({"text": "apple", "volume": 3}),
        json!({"text": 42}),
    ] {
        let result = call(&executor, &cancel, args.clone()).await;
        assert!(
            matches!(result.error, Some(ToolError::InvalidArgs(_))),
            "{args}: {result:?}"
        );
    }
    let at_limit = call(&executor, &cancel, json!({"text": "字".repeat(MAX_CHARS)})).await;
    assert_eq!(at_limit.content, format!("已排队朗读 {MAX_CHARS} 字"));
    requests(&server, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        server.seen().len(),
        1,
        "only the valid call reached the service"
    );
    assert!(!heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reading_waits_for_the_answer_already_queued() {
    // Each reply takes about 300 ms to stream.
    let server = Server::start(Reply {
        pause: Duration::from_millis(100),
        ..pcm()
    })
    .await;
    let (speech, executor, heard) = setup(endpoint(&server, None, "", "tts-1"));
    let cancel = CancellationToken::new();
    // The answer's first sentence is speaking and its second is queued.
    let mut sentences = Vec::new();
    for text in ["第一句。", "第二句。"] {
        let (speech, heard, cancel) = (speech.clone(), heard.clone(), cancel.clone());
        sentences.push(tokio::spawn(async move {
            speech
                .say(text, &cancel, |c| {
                    heard.lock().unwrap().push(("answer", c.len()))
                })
                .await
        }));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    requests(&server, 1).await;
    let started = Instant::now();
    let result = call(&executor, &cancel, json!({"text": "apple banana"})).await;
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(result.content, "已排队朗读 11 字");
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "the tool does not wait for the reading"
    );
    for sentence in sentences {
        assert_eq!(
            sentence.await.unwrap().unwrap(),
            Spoken::Done,
            "not interrupted"
        );
    }
    drained(&speech).await;
    let texts: Vec<String> = server
        .seen()
        .iter()
        .take(3)
        .map(|s| s.body["input"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(texts, ["第一句。", "第二句。", "apple banana"]);
    let who: Vec<&str> = heard.lock().unwrap().iter().map(|(w, _)| *w).collect();
    assert_eq!(who, [["answer"; 6].as_slice(), &["tool"; 3]].concat());
}

#[tokio::test]
async fn cancelling_stops_the_reading_at_once() {
    let endless = Reply {
        pause: Duration::from_millis(10),
        endless: true,
        ..pcm()
    };
    let server = Server::start(endless).await;
    let (speech, executor, heard) = setup(endpoint(&server, None, "", "tts-1"));

    // While reading.
    let cancel = CancellationToken::new();
    call(
        &executor,
        &cancel,
        json!({"text": "slowly now", "pace": "slow"}),
    )
    .await;
    requests(&server, 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    cancel.cancel();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = heard.lock().unwrap().len();
    assert!(after > 0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        heard.lock().unwrap().len(),
        after,
        "audio went on after cancelling"
    );

    // While still waiting behind an answer sentence: the place is given up, nothing is
    // requested for it, and the queue moves on past it.
    let answer = CancellationToken::new();
    let first = {
        let (speech, answer) = (speech.clone(), answer.clone());
        tokio::spawn(async move { speech.say("回答", &answer, |_| {}).await })
    };
    requests(&server, 2).await;
    let turn = CancellationToken::new();
    call(&executor, &turn, json!({"text": "never read"})).await;
    turn.cancel();
    answer.cancel();
    assert_eq!(first.await.unwrap().unwrap(), Spoken::Cancelled);
    let next = CancellationToken::new();
    let later = {
        let (speech, next) = (speech.clone(), next.clone());
        tokio::spawn(async move { speech.say("下一句", &next, |_| {}).await })
    };
    requests(&server, 3).await;
    next.cancel();
    later.await.unwrap().unwrap();
    let texts: Vec<String> = server
        .seen()
        .iter()
        .map(|s| s.body["input"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(texts, ["slowly now", "回答", "下一句"]);
}

#[tokio::test]
async fn slow_reading_where_the_service_allows_it() {
    // OpenAI-compatible and SiliconFlow take a speed.
    for provider in [None, Some(Provider::Siliconflow)] {
        let server = Server::start(pcm()).await;
        let (speech, executor, _) = setup(endpoint(&server, provider, "", "tts-1"));
        let cancel = CancellationToken::new();
        let slow = call(
            &executor,
            &cancel,
            json!({"text": "dictation", "pace": "slow"}),
        )
        .await;
        assert_eq!(slow.content, "已排队朗读 9 字（慢速）");
        let normal = call(&executor, &cancel, json!({"text": "dictation"})).await;
        assert_eq!(normal.content, "已排队朗读 9 字");
        drained(&speech).await;
        let seen = server.seen();
        assert_eq!(seen[0].body["speed"], json!(0.75), "{provider:?}");
        assert!(seen[1].body.get("speed").is_none(), "{provider:?}");
    }

    // DeepSeek documents no speed: normal pace, and the model is told so.
    let server = Server::start(pcm()).await;
    let (speech, executor, _) = setup(endpoint(&server, Some(Provider::Deepseek), "/v1", "m"));
    let cancel = CancellationToken::new();
    let slow = call(
        &executor,
        &cancel,
        json!({"text": "听写：苹果", "pace": "slow"}),
    )
    .await;
    assert!(slow.is_ok());
    assert_eq!(
        slow.content,
        "已排队朗读 5 字。当前语音服务不支持调节语速，按正常语速朗读"
    );
    drained(&speech).await;
    let body = &server.seen()[0].body;
    assert_eq!(
        body,
        &json!({"text": "听写：苹果", "format": "pcm", "voice_id": "stella"})
    );
}

#[tokio::test]
async fn the_answer_is_spoken_exactly_as_before() {
    // The tool's options never leak into the answer's sentences: same body as 0.2.0.
    let server = Server::start(pcm()).await;
    let (speech, executor, _) = setup(endpoint(&server, Some(Provider::Siliconflow), "", "m"));
    let cancel = CancellationToken::new();
    call(
        &executor,
        &cancel,
        json!({"text": "slow", "pace": "slow", "language": "en"}),
    )
    .await;
    speech.say("回答", &cancel, |_| {}).await.unwrap();
    assert_eq!(
        server.seen()[1].body,
        json!({"model": "m", "input": "回答", "voice": "m:alex", "response_format": "pcm", "sample_rate": 24000})
    );
}

#[tokio::test]
async fn bailian_is_told_the_language() {
    let audio = STANDARD.encode([0u8; 8]);
    let event = json!({"output": {"audio": {"data": audio}, "finish_reason": "stop"}});
    let sse = format!("data: {event}\n\n");
    let server = Server::start(Reply::ok("text/event-stream", vec![sse.into_bytes()])).await;
    let (speech, executor, _) = setup(endpoint(
        &server,
        Some(Provider::Bailian),
        "/api/v1",
        "qwen-tts",
    ));
    let cancel = CancellationToken::new();
    for args in [
        json!({"text": "apple"}),
        json!({"text": "苹果"}),
        json!({"text": "apple 苹果", "language": "en"}),
    ] {
        assert!(call(&executor, &cancel, args).await.is_ok());
    }
    speech.say("回答", &cancel, |_| {}).await.unwrap();
    let languages: Vec<Value> = server
        .seen()
        .iter()
        .map(|s| s.body["input"]["language_type"].clone())
        .collect();
    assert_eq!(languages, ["English", "Chinese", "English", "Auto"]);
}

fn live_request(tools: &[&str], executor: &Executor) -> ChatRequest {
    ChatRequest {
        model: "m".into(),
        messages: vec![Message::System("json".into())],
        tools: executor.schemas(tools),
        tool_choice: ToolChoice::Auto,
        response_format: Some(ResponseFormat::JsonObject),
        max_output: Some(8192),
        reasoning: Default::default(),
        purpose: Purpose::Live,
        request_id: Default::default(),
    }
}

#[tokio::test]
async fn offered_only_where_json_mode_and_tools_work_together() {
    let server = Server::start(pcm()).await;
    let (_, executor, _) = setup(endpoint(&server, None, "", "m"));
    let fake = FakeProvider::with([Script::answer("{}"), Script::answer("{}")]);
    for (url, offered) in [
        ("", true),
        ("https://api.deepseek.com", true),
        ("https://open.bigmodel.cn/api/paas/v4", false),
        ("https://api.siliconflow.cn/v1", false),
        ("https://dashscope.aliyuncs.com/compatible-mode/v1", false),
        ("https://ark.cn-beijing.volces.com/api/v3", false),
        ("https://llm.example.test/v1", false),
    ] {
        let settings = ChatSettings {
            url: url.into(),
            model: "m".into(),
        };
        let selection =
            select_for_settings(&settings, Purpose::Live, ModelNeed::default()).unwrap();
        let tools = read_aloud::offered(&selection);
        assert_eq!(tools == ["read_aloud"], offered, "{url}");
        assert_eq!(tools.is_empty(), !offered, "{url}");
        let body = live_request(tools, &executor).body(&Wire::default());
        assert_eq!(body.get("tools").is_some(), offered, "{url}");
        assert_eq!(body.get("tool_choice").is_some(), offered, "{url}");
        if offered {
            assert_eq!(body["tools"][0]["function"]["name"], "read_aloud");
            assert_eq!(body["response_format"], json!({"type": "json_object"}));
        }
    }
    // Through a provider: the request it gets carries the tool only where offered.
    let deepseek = select_for_settings(
        &ChatSettings::default(),
        Purpose::Live,
        ModelNeed::default(),
    )
    .unwrap();
    let zhipu = select_for_settings(
        &ChatSettings {
            url: "https://open.bigmodel.cn/api/paas/v4".into(),
            model: "glm".into(),
        },
        Purpose::Live,
        ModelNeed::default(),
    )
    .unwrap();
    for selection in [&deepseek, &zhipu] {
        let request = live_request(read_aloud::offered(selection), &executor);
        drop(fake.chat(request, CancellationToken::new()).await.unwrap());
    }
    let sent = fake.requests();
    assert_eq!(sent[0].tools.len(), 1);
    assert_eq!(sent[0].tools[0].name, "read_aloud");
    assert!(sent[1].tools.is_empty());
}

#[test]
fn the_description_says_when_not_to_use_it() {
    let speech = Arc::new(SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        Endpoint::default(),
        "",
    )));
    let tool = ReadAloud::new(speech, Arc::new(|_| {}));
    use studypal_harness::registry::tool::{Permission, Tool};
    let spec = tool.spec();
    assert_eq!(spec.permission, Permission::Read);
    for words in [
        "朗读",
        "听写",
        "跟读",
        "必须调用它才会真的读出来",
        "不要用它朗读你的回答",
        "不要再写要读的原文",
        "只显示、不再朗读",
        "全部放进 text",
    ] {
        assert!(spec.description.contains(words), "{words}");
    }
}

#[tokio::test]
async fn waiting_for_the_queue_to_be_idle() {
    let server = Server::start(Reply {
        pause: Duration::from_millis(100),
        ..pcm()
    })
    .await;
    let (speech, executor, _) = setup(endpoint(&server, None, "", "tts-1"));
    let never = CancellationToken::new();
    call(&executor, &never, json!({"text": "one passage"})).await;
    let started = Instant::now();
    speech.wait_idle(&never).await;
    assert!(
        started.elapsed() >= Duration::from_millis(250),
        "waited for the reading"
    );
    assert_eq!(server.seen().len(), 1, "waiting speaks nothing itself");
    // Idle already: returns at once. Cancelled: returns at once even while busy.
    let started = Instant::now();
    speech.wait_idle(&never).await;
    call(&executor, &never, json!({"text": "another"})).await;
    let stop = CancellationToken::new();
    stop.cancel();
    speech.wait_idle(&stop).await;
    assert!(started.elapsed() < Duration::from_millis(100));
    drained(&speech).await;
}

#[tokio::test]
async fn calling_it_quiets_the_rest_of_the_answer() {
    let server = Server::start(pcm()).await;
    let speech = Arc::new(SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        endpoint(&server, None, "", "tts-1"),
        "",
    )));
    let answer = CancellationToken::new();
    let tool = ReadAloud::new(speech.clone(), Arc::new(|_| {})).quieting(answer.clone());
    let mut executor = Executor::new();
    executor.register(Arc::new(tool)).unwrap();
    let never = CancellationToken::new();
    // A rejected call reads nothing and leaves the answer spoken.
    let rejected = call(&executor, &never, json!({"text": " "})).await;
    assert!(rejected.error.is_some());
    assert!(!answer.is_cancelled());
    call(&executor, &never, json!({"text": "apple"})).await;
    assert!(
        answer.is_cancelled(),
        "the answer is only shown from now on"
    );
    // The passage itself still reads: it does not follow the answer's mute.
    speech.wait_idle(&never).await;
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn a_failed_reading_is_reported_without_its_text() {
    let mut reply = Reply::ok("text/plain", vec![b"fixture response body".to_vec()]);
    reply.status = 401;
    let server = Server::start(reply).await;
    let speech = Arc::new(SpeechQueue::new(Synthesizer::new(
        reqwest::Client::new(),
        endpoint(&server, None, "", "tts-1"),
        "",
    )));
    let reports: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = reports.clone();
    let tool = ReadAloud::new(speech.clone(), Arc::new(|_| {})).on_failure(Arc::new(
        move |error: &str| sink.lock().unwrap().push(error.to_owned()),
    ));
    let mut executor = Executor::new();
    executor.register(Arc::new(tool)).unwrap();
    let never = CancellationToken::new();
    let result = call(&executor, &never, json!({"text": "secret passage"})).await;
    assert!(result.error.is_none(), "the call itself was queued");
    speech.wait_idle(&never).await;
    {
        let reports = reports.lock().unwrap();
        assert_eq!(*reports, ["语音合成返回 HTTP 401"]);
        assert!(!reports[0].contains("secret"));
    }
    // A cancelled reading is not a failure.
    let stop = CancellationToken::new();
    stop.cancel();
    let tool = ReadAloud::new(speech.clone(), Arc::new(|_| {}))
        .on_failure(Arc::new(|error: &str| panic!("reported {error}")));
    let mut executor = Executor::new();
    executor.register(Arc::new(tool)).unwrap();
    call(&executor, &stop, json!({"text": "never read"})).await;
    speech.wait_idle(&never).await;
}
