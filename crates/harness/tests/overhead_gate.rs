//! CI gate (H-14b): the harness may add at most `OVERHEAD_LIMIT` (20 ms, median) between a
//! student's question arriving and the chat request going out. Measured through the full
//! turn runner with the tutor capability and a live question as the app sends it: the
//! tutor's prompt, the last five turns, the page and a photo, against a fake provider.

use serde_json::json;
use std::sync::Arc;
use studypal_harness::{
    agent::{context::AnsweredTurn, events::EventBus},
    channels::scene::Scene,
    llm::{
        catalog::{select_for_settings, ChatSettings},
        tokens::TokenEstimator,
        Purpose,
    },
    modules::tutor,
    registry::{capability::Kind, executor::Executor, tool::MemoryResults},
    runtime::turn::{TurnInput, TurnRunner},
    testing::{measure, FakeProvider, Script, OVERHEAD_LIMIT},
};
use tokio_util::sync::CancellationToken;

const ANSWER: &str =
    r#"{"sentences":[{"display":"因为要把系数化成 1。","speech":"因为要把系数化成一。"}]}"#;

/// A small JPEG-sized picture, as the camera sends a page.
fn picture(seed: u8) -> String {
    use base64::Engine;
    let bytes: Vec<u8> = (0..48 * 1024)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect();
    format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

#[tokio::test]
async fn the_harness_adds_at_most_20ms_before_the_request() {
    let capability = tutor::capability();
    let settings = ChatSettings {
        url: "https://api.deepseek.com".into(),
        model: String::new(),
    };
    let selection = select_for_settings(&settings, Purpose::Chat, capability.model).unwrap();
    let system = tutor::system_prompt(tutor::DEFAULT_STYLE, &["小派".into()], "");
    let scene: Scene = serde_json::from_value(json!({
        "page_id": 3,
        "page": picture(1),
        "roi": picture(2),
    }))
    .unwrap();
    let history: Vec<AnsweredTurn> = (0..5)
        .map(|seq| AnsweredTurn {
            replay: vec![],
            seq,
            page_id: 3,
            question: format!("第 {seq} 步为什么这样做？"),
            answer: "因为要先把常数项移到等号右边，再合并同类项。".repeat(4),
            attachments: Vec::new(),
        })
        .collect();
    let (bus, executor, estimator) = (
        EventBus::default(),
        Executor::new(),
        TokenEstimator::default(),
    );
    let shared = (
        &capability,
        &selection,
        &system,
        &scene,
        &history,
        &bus,
        &executor,
        &estimator,
    );
    let overhead = measure(
        50,
        || FakeProvider::with([Script::answer(ANSWER)]),
        |fake, _| async move {
            let (capability, selection, system, scene, history, bus, executor, estimator) = shared;
            let runner = TurnRunner {
                provider: &fake,
                selection,
                executor,
                results: Arc::new(MemoryResults::default()),
                bus,
                estimator,
                speech: None,
            };
            let input = TurnInput {
                conversation_id: "live-1",
                kind: Kind::Live,
                system,
                history,
                scene,
                question: "小派，这道题第二步为什么要两边同时除以 3？",
            };
            runner
                .run(capability, input, CancellationToken::new())
                .await;
        },
    )
    .await
    .unwrap();
    eprintln!("harness overhead: {overhead:?}");
    assert!(
        overhead.within(OVERHEAD_LIMIT),
        "median {:?} is over {:?}",
        overhead.median,
        OVERHEAD_LIMIT
    );
}
