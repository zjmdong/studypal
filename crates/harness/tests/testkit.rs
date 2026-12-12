//! The test kit itself (H-17): FakeProvider and the overhead measurement.

use futures_util::StreamExt;
use std::time::{Duration, Instant};
use studypal_harness::llm::error::{ErrorCode, LlmError};
use studypal_harness::llm::provider::Provider;
use studypal_harness::llm::stream::ToolCallAssembler;
use studypal_harness::llm::types::{
    new_request_id, ChatRequest, Content, FinishReason, Message, Purpose, Reasoning, StreamEvent,
    ToolChoice, Usage,
};
use studypal_harness::testing::{measure, FakeProvider, Overhead, Probe, Script, OVERHEAD_LIMIT};
use tokio_util::sync::CancellationToken;

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        messages: vec![Message::User(Content::Text("你好".into()))],
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        response_format: None,
        max_output: Some(8192),
        reasoning: Reasoning::Default,
        purpose: Purpose::Chat,
        request_id: new_request_id(),
    }
}

async fn collect(
    fake: &FakeProvider,
    req: ChatRequest,
    cancel: CancellationToken,
) -> Result<Vec<Result<StreamEvent, LlmError>>, LlmError> {
    let stream = fake.chat(req, cancel).await?;
    Ok(stream.collect().await)
}

#[tokio::test]
async fn a_script_plays_text_usage_and_the_finish_reason() {
    let fake = FakeProvider::with([Script::new()
        .text("你")
        .text("好")
        .usage(10, 4, 2)
        .done(FinishReason::Stop)]);
    let events = collect(&fake, request("m"), CancellationToken::new())
        .await
        .unwrap();
    let events: Vec<_> = events.into_iter().map(Result::unwrap).collect();
    assert_eq!(
        events,
        [
            StreamEvent::Text("你".into()),
            StreamEvent::Text("好".into()),
            StreamEvent::Usage(Usage {
                input_tokens: 10,
                reasoning: 0,
                cache_miss: None,
                cached_tokens: 4,
                output_tokens: 2
            }),
            StreamEvent::Done {
                finish: FinishReason::Stop
            },
        ]
    );
}

#[tokio::test]
async fn tool_call_fragments_assemble_into_calls() {
    let fake = FakeProvider::with([Script::new()
        .tool_call(
            0,
            "call_a",
            "read_aloud",
            &[r#"{"te"#, r#"xt":"#, r#""a"}"#],
        )
        .tool_call(1, "call_b", "read_aloud", &[r#"{"text":"b"}"#])
        .done(FinishReason::ToolCalls)]);
    let mut assembler = ToolCallAssembler::default();
    for event in collect(&fake, request("m"), CancellationToken::new())
        .await
        .unwrap()
    {
        assembler.push(&event.unwrap());
    }
    let calls = assembler.finish().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].id, "call_a");
    assert_eq!(calls[0].arguments, r#"{"text":"a"}"#);
    assert_eq!(calls[1].name, "read_aloud");
}

#[tokio::test]
async fn several_calls_play_their_scripts_in_order_and_are_recorded() {
    let fake = FakeProvider::with([
        Script::call("call_1", "read_aloud", r#"{"text":"x"}"#),
        Script::answer("读完了。"),
    ]);
    let first = collect(&fake, request("first"), CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(
        first.last(),
        Some(Ok(StreamEvent::Done {
            finish: FinishReason::ToolCalls
        }))
    ));
    let second = collect(&fake, request("second"), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(second[0], Ok(StreamEvent::Text("读完了。".into())));
    let models: Vec<_> = fake.requests().into_iter().map(|r| r.model).collect();
    assert_eq!(models, ["first", "second"]);
    assert_eq!((fake.calls(), fake.remaining()), (2, 0));

    // A call with no script left is an error, and is still recorded.
    let extra = fake.chat(request("third"), CancellationToken::new()).await;
    assert_eq!(extra.err().map(|e| e.code), Some(ErrorCode::Internal));
    assert_eq!(fake.calls(), 3);
}

#[tokio::test]
async fn errors_come_before_or_during_the_stream() {
    let fake = FakeProvider::with([
        Script::refuse(ErrorCode::RateLimited, "slow down"),
        Script::new()
            .text("一半")
            .error(ErrorCode::Network, "connection reset")
            .text("never sent"),
    ]);
    let refused = fake.chat(request("m"), CancellationToken::new()).await;
    assert_eq!(refused.err().map(|e| e.code), Some(ErrorCode::RateLimited));
    let events = collect(&fake, request("m"), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(events.len(), 2, "the stream ends at the error");
    assert_eq!(events[0], Ok(StreamEvent::Text("一半".into())));
    assert_eq!(events[1].as_ref().unwrap_err().code, ErrorCode::Network);
}

#[tokio::test]
async fn delays_happen_between_steps() {
    let fake = FakeProvider::with([Script::new()
        .text_pieces(&["a", "b", "c"], Duration::from_millis(20))
        .done(FinishReason::Stop)]);
    let started = Instant::now();
    let mut stream = fake
        .chat(request("m"), CancellationToken::new())
        .await
        .unwrap();
    let mut times = Vec::new();
    while let Some(event) = stream.next().await {
        if let Ok(StreamEvent::Text(_)) = event {
            times.push(started.elapsed());
        }
    }
    assert_eq!(times.len(), 3);
    assert!(times[0] >= Duration::from_millis(20));
    assert!(times[2] >= Duration::from_millis(60), "{times:?}");
}

#[tokio::test]
async fn cancelling_ends_the_stream_even_during_a_delay() {
    let fake = FakeProvider::with([Script::new()
        .text("开始")
        .delay(Duration::from_secs(30))
        .text("太晚了")
        .done(FinishReason::Stop)]);
    let cancel = CancellationToken::new();
    let mut stream = fake.chat(request("m"), cancel.clone()).await.unwrap();
    assert_eq!(
        stream.next().await,
        Some(Ok(StreamEvent::Text("开始".into())))
    );
    let stopper = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        stopper.cancel();
    });
    let started = Instant::now();
    let next = stream.next().await.unwrap();
    assert_eq!(next.unwrap_err().code, ErrorCode::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(stream.next().await, None);

    // Already cancelled: chat() refuses at once.
    fake.push(Script::answer("x"));
    let refused = fake.chat(request("m"), cancel).await;
    assert_eq!(refused.err().map(|e| e.code), Some(ErrorCode::Cancelled));
}

#[tokio::test]
async fn the_probe_measures_input_to_the_first_call() {
    let fake = FakeProvider::with([Script::answer("a"), Script::answer("b")]);
    let probe = Probe::start();
    assert_eq!(probe.until_first_call(&fake), None);
    tokio::time::sleep(Duration::from_millis(15)).await;
    let _ = fake.chat(request("m"), CancellationToken::new()).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let _ = fake.chat(request("m"), CancellationToken::new()).await;
    let first = probe.until_first_call(&fake).unwrap();
    let second = probe.input_at().elapsed();
    assert!(first >= Duration::from_millis(15), "{first:?}");
    assert!(
        first + Duration::from_millis(100) < second,
        "the first call counts, not the last: {first:?} vs {second:?}"
    );

    // Calls before the probe started do not count.
    let later = Probe::start();
    assert_eq!(later.until_first_call(&fake), None);
}

#[tokio::test]
async fn measuring_a_turn_reports_median_p95_and_max() {
    // A stand-in for the turn flow: some preparation, then the model call.
    let overhead = measure(
        10,
        || FakeProvider::with([Script::answer("好")]),
        |fake, _probe| async move {
            tokio::time::sleep(Duration::from_millis(2)).await;
            let stream = fake
                .chat(request("m"), CancellationToken::new())
                .await
                .unwrap();
            let _: Vec<_> = stream.collect().await;
        },
    )
    .await
    .unwrap();
    assert_eq!(overhead.runs, 10);
    assert!(overhead.median >= Duration::from_millis(2));
    assert!(overhead.median <= overhead.p95 && overhead.p95 <= overhead.max);
    assert!(overhead.within(OVERHEAD_LIMIT), "{overhead:?}");
    assert!(!overhead.within(Duration::from_millis(1)));

    let never = measure(1, FakeProvider::new, |_, _| async {}).await;
    assert!(never.unwrap_err().contains("never called"));
}

#[test]
fn summaries_pick_the_right_samples() {
    let ms = Duration::from_millis;
    let samples: Vec<_> = (1..=20).map(ms).collect();
    let o = Overhead::of(&samples).unwrap();
    assert_eq!((o.runs, o.max), (20, ms(20)));
    assert_eq!(o.median, ms(11));
    assert_eq!(o.p95, ms(19));
    assert_eq!(Overhead::of(&[]), None);
    assert_eq!(Overhead::of(&[ms(3)]).unwrap().p95, ms(3));
}
