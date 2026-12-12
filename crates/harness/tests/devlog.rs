use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::sync::Arc;
use studypal_harness::{
    agent::{
        context::{Context, ExtraBlocks},
        devlog::DevLog,
        events::*,
    },
    channels::scene::Scene,
    llm::{catalog::*, tokens::TokenEstimator, *},
    testing::{FakeProvider, Script},
};

#[tokio::test]
async fn retains_only_safe_request_data_ledger_events_and_timings() {
    let secret = "fixture-opaque-credential";
    let log = DevLog::default();
    log.set_enabled(true);
    let rec = Arc::new(log.recorder(&[secret]).unwrap());
    let bus = EventBus::new(32, vec![rec.clone()]);
    let mut turn = bus.start_turn("demo", "tutor", secret);
    let sel = select_for_settings(
        &ChatSettings::default(),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.extend(120_u32.to_be_bytes());
    png.extend(90_u32.to_be_bytes());
    png.extend([42; 128]);
    let url = format!("data:image/png;base64,{}", STANDARD.encode(png));
    let mut built = Context {
        system: secret,
        extras: &ExtraBlocks::default(),
        history: &[],
        scene: &Scene {
            page: Some(url.clone()),
            ..Default::default()
        },
        question: "test",
        purpose: Purpose::Chat,
        max_context: 32_000,
    }
    .assemble(&sel, &TokenEstimator::default())
    .unwrap();
    built.request.messages.push(Message::Assistant {
        reasoning_content: String::new(),
        content: None,
        tool_calls: vec![ToolCall {
            id: "id".into(),
            name: "test".into(),
            arguments: format!(r#"{{"api_key":"{secret}"}}"#),
        }],
    });
    built.request.messages.push(Message::Tool {
        call_id: "id".into(),
        content: format!("Authorization: Bearer {secret}"),
    });
    rec.ledger(turn.id(), &built.ledger);
    let fake = FakeProvider::with([Script::answer("ok")]);
    let provider = rec.provider(turn.id(), &fake);
    drop(
        provider
            .chat(built.request, Default::default())
            .await
            .unwrap(),
    );
    drop(provider);
    turn.emit(TurnEvent::Text {
        delta: secret.into(),
    });
    turn.emit(TurnEvent::ToolStarted {
        call_id: "id".into(),
        name: "test".into(),
        args_preview: secret.into(),
    });
    turn.emit(TurnEvent::ToolFinished {
        call_id: "id".into(),
        ok: true,
        error: None,
        summary: secret.into(),
        card: Some(Card {
            kind: "demo".into(),
            data: json!({"key":"never-export-this"}),
        }),
    });
    turn.emit(TurnEvent::Compacted {
        from_seq: 1,
        to_seq: 2,
    });
    turn.emit(TurnEvent::Usage {
        input: 9,
        cached: 2,
        output: 4,
    });
    turn.fail(ErrorCode::Internal, secret);
    let records = log.records();
    let record = &records[0];
    assert_eq!(record.turn_id, turn.id());
    assert!(record.total_ms >= record.first_ms && record.first_ms.is_some());
    assert_eq!(record.status, Some(TurnStatus::Failed));
    assert_eq!(record.ledgers[0]["blocks"].as_array().unwrap().len(), 7);
    assert_eq!(record.tools.len(), 2);
    assert_eq!(record.compactions.len(), 1);
    assert_eq!(record.usage.as_ref().unwrap()["output"], 4);
    assert_eq!(record.errors[0]["code"], "internal");
    let part = &record.requests[0][1]["content"][1];
    assert_eq!(part["dimensions"], json!([120, 90]));
    assert!(part["preview"].as_str().unwrap().len() <= 44);
    let exported = serde_json::to_string_pretty(&log.record(turn.id()).unwrap()).unwrap();
    for forbidden in [secret, "never-export-this", &url, "Authorization: Bearer"] {
        assert!(!exported.contains(forbidden));
    }
    assert_eq!(
        fake.requests()[0].messages[0],
        Message::System(secret.into())
    );
    assert_eq!(
        serde_json::from_str::<Value>(&exported).unwrap()["requests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn disabled_and_evicted_turns_cannot_reappear() {
    let log = DevLog::default();
    assert!(log.recorder(&[]).is_none());
    log.set_enabled(true);
    let rec = Arc::new(log.recorder(&[]).unwrap());
    let bus = EventBus::new(1, vec![rec]);
    let mut first = bus.start_turn("c", "first", "fake");
    for _ in 0..50 {
        bus.start_turn("c", "other", "fake")
            .finish(TurnStatus::Completed);
    }
    first.finish(TurnStatus::Completed);
    assert_eq!(log.records().len(), 50);
    assert!(log.records().iter().all(|r| r.turn_id != first.id()));
    log.set_enabled(false);
    bus.start_turn("c", "disabled", "fake").cancel();
    assert!(log.records().is_empty() && log.recorder(&[]).is_none());
    log.set_enabled(true);
    bus.start_turn("c", "old sink", "fake").cancel();
    assert!(log.records().is_empty());
}
