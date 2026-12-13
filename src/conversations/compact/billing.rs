use super::*;
use studypal_harness::{
    agent::{
        devlog::DevLog,
        events::{EventBus, TurnEvent},
    },
    llm::{ErrorCode, FinishReason},
};

#[tokio::test]
async fn billed_failure_and_checkpoint_match_provider_and_developer_totals() {
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    active
        .store
        .write(|tx| {
            tx.execute(
                "UPDATE turns SET input_tokens=100,cached_tokens=10,output_tokens=20,
                 thinking_tokens=3,cost_cny=170200,cost_usd=25530",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let (sel, history) = sample();
    let fake = FakeProvider::with([
        Script::new()
            .usage(24, 4, 1)
            .error(ErrorCode::Network, "private text ignored"),
        Script::new()
            .text(
                &json!({
                    "goal":{"seq":1,"text":"x"}, "student_state":{"seq":1,"text":"y"},
                    "resolved":[],"open":[],"attempts":[],"quotes":[],"refs":[]
                })
                .to_string(),
            )
            .usage(80, 10, 5)
            .done(FinishReason::Stop),
    ]);
    let log = DevLog::default();
    log.set_enabled(true);
    let rec = Arc::new(log.recorder(&[]).unwrap());
    let bus = EventBus::new(10, vec![rec.clone()]);
    let mut turn = bus.start_turn("c", "tutor", "model");
    turn.emit(TurnEvent::Usage {
        input: 100,
        cached: 10,
        output: 20,
    });
    let cancel = CancellationToken::new();
    let reporter = Reporter {
        active: &active,
        provider: &fake,
        model: &sel.model.id,
        flash: true,
        notify: Arc::new(|_, _| {}),
        cancel: &cancel,
    };
    for _ in 0..2 {
        let plan = active.prepare(&sel, &history, 1, &cancel).await;
        let context = ledger(&sel, &plan.extras, &plan.history).unwrap();
        reporter
            .background(
                plan.background(&active, &context, 0).unwrap(),
                Some(rec.clone()),
                turn.id().into(),
            )
            .await;
    }
    let saved = log.record(turn.id()).unwrap();
    assert_eq!(saved.errors.len(), 1);
    assert!(saved.errors[0]["message"]
        .as_str()
        .unwrap()
        .contains("network"));
    assert!(!serde_json::to_string(&saved)
        .unwrap()
        .contains("private text"));
    assert_eq!(saved.compactions[1]["failed"], false);
    let recorded = saved.usage.unwrap();
    assert_eq!(recorded["background"].as_array().unwrap().len(), 2);
    active
        .store
        .read(|c| {
            assert!(stats::usage(c, "other", false)?.is_null());
            for en in [false, true] {
                let total = stats::usage(c, "c", en)?;
                assert_eq!(total["turns"], 1);
                assert_eq!(total["answer"]["input"], 100);
                assert_eq!(total["background"]["input"], 104);
                assert_eq!(total["input"], 204);
                assert_eq!(total["cache_hit"], 24);
                assert_eq!(total["output"], 26);
                assert_eq!(total["input"], recorded["input"]);
                assert_eq!(total["cache_hit"], recorded["cached"]);
                assert_eq!(total["output"], recorded["output"]);
                let cost = |r: &Value| r["cost"]["amount"].as_f64().unwrap();
                assert!(
                    (cost(&total) - cost(&total["answer"]) - cost(&total["background"])).abs()
                        < 1e-12
                );
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn before_send_counts_invalid_json_and_skips_unknown_prices() {
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    let (sel, history) = sample();
    let fake = FakeProvider::with([Script::new()
        .text("bad")
        .usage(32, 11, 7)
        .done(FinishReason::Stop)]);
    let cancel = CancellationToken::new();
    let mut plan = active.prepare(&sel, &history, 3000, &cancel).await;
    Reporter {
        active: &active,
        provider: &fake,
        model: &sel.model.id,
        flash: false,
        notify: Arc::new(|_, _| {}),
        cancel: &cancel,
    }
    .preflight(&mut plan, |extras, history| ledger(&sel, extras, history))
    .await;
    assert_eq!(plan.failure, Some("invalid_json"));
    let total = active.store.read(|c| stats::usage(c, "c", false)).unwrap();
    assert_eq!(total["input"], 32);
    assert_eq!(total["background"]["output"], 7);
    assert!(total["answer"].is_null());
    assert!(total.get("cost").is_none());
}
