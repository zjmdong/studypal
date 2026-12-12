use super::*;
#[path = "billing.rs"]
mod billing;
use std::{sync::Mutex, time::Duration};
use studypal_harness::{
    agent::context::Context,
    channels::scene::Scene,
    llm::{catalog::*, Purpose, Reasoning},
    testing::{FakeProvider, Script},
};

fn ledger(sel: &Selection, extras: &ExtraBlocks, history: &[AnsweredTurn]) -> Option<Ledger> {
    Context {
        system: "system",
        extras,
        history,
        scene: &Scene::default(),
        question: "Q",
        purpose: Purpose::Chat,
        max_context: CONVERSATION_LIMIT,
    }
    .preview(sel, &TokenEstimator::default(), ANSWER_TOKENS, vec![])
}

pub(super) async fn preflight(
    active: &Active,
    provider: &dyn Provider,
    sel: &Selection,
    history: &[AnsweredTurn],
    current: u64,
    cancel: &CancellationToken,
    notify: Notify,
) -> Plan {
    let mut plan = active.prepare(sel, history, current, cancel).await;
    Reporter {
        active,
        flash: true,
        provider,
        model: &sel.model.id,
        notify,
        cancel,
    }
    .preflight(&mut plan, |extras, turns| ledger(sel, extras, turns))
    .await;
    plan
}

async fn open(dir: &TempDir) -> HistoryDb {
    let path = dir.path().to_owned();
    tokio::task::spawn_blocking(move || HistoryDb::open(&path))
        .await
        .unwrap()
        .unwrap()
}

async fn seed(dir: &TempDir) -> Active {
    let db = open(dir).await;
    let chat = json!({
        "id": "c", "title": "synthetic", "updated": 1,
        "messages": [{"role":"user","text":"Q"}]
    });
    db.import(vec![chat], vec![]).await.unwrap();
    let anchor = db
        .store
        .read(|c| Ok(read_rows(c, "c")?[0].anchor.clone()))
        .unwrap();
    Active {
        store: db.store,
        files: db.files,
        staging: db.staging,
        vectors: db.vectors,
        has_pdf: false,
        revision: 0,
        chat: "c".into(),
        anchor,
        settings: Default::default(),
    }
}

fn sample() -> (Selection, Vec<AnsweredTurn>) {
    let mut sel = select_for_settings(
        &ChatSettings::default(),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap();
    sel.model.context_window = 20480;
    sel.reasoning = Reasoning::Off;
    let scene = Scene::default();
    let turns = (1..=30)
        .map(|seq| AnsweredTurn::from_scene(seq, "题".repeat(300), "A".into(), &scene))
        .collect();
    (sel, turns)
}

fn answer() -> Script {
    let data = json!({
        "goal": {"seq":1, "text":"导数"},
        "student_state":{"seq":2, "text":"复习"},
        "open":[], "resolved":[], "attempts":[], "quotes":[], "refs":[]
    });
    Script::answer(&data.to_string())
}

#[derive(Clone, Default)]
struct Events {
    entries: Arc<Mutex<Vec<Value>>>,
}

impl Events {
    fn notify(&self) -> Notify {
        let log = self.clone();
        Arc::new(move |name, payload| {
            assert!(matches!(name, "compaction" | "compaction_context"));
            log.entries.lock().unwrap().push(payload);
        })
    }
    fn check(&self, trigger: &str, success: bool) {
        let e = self.entries.lock().unwrap();
        assert_eq!(e.len(), if success { 3 } else { 2 });
        assert_eq!(e[0]["state"], "started");
        assert_eq!(e[0]["trigger"], trigger);
        assert_eq!(e[0]["id"], e[1]["id"]);
        assert_eq!(e[0]["conversation_id"], "c");
        assert!(e[0]["turns"].as_u64().unwrap() > 0);
        assert!(e[0].get("after").is_none() && e[0].get("ms").is_none());
        assert!(e[1]["ms"].is_u64());
        if success {
            assert_eq!(e[1]["state"], "finished");
            assert_eq!(e[1]["after"], e[2]["used"]);
            assert!(e[1]["after"].as_u64().unwrap() < e[0]["before"].as_u64().unwrap());
            assert_eq!(e[2]["parts"].as_array().unwrap().len(), 7);
        } else {
            assert_eq!(e[1]["state"], "failed");
            assert!(e[1].get("after").is_none());
        }
    }
}

#[tokio::test]
async fn summary_before_send_and_in_background_refresh_context_and_survive_restart() {
    for trigger in ["before_send", "background"] {
        let dir = tempfile::tempdir().unwrap();
        let active = seed(&dir).await;
        let (sel, history) = sample();
        let fake = FakeProvider::with([answer()]);
        let log = Events::default();
        let cancel = CancellationToken::new();
        let current = if trigger == "before_send" { 3000 } else { 1 };
        let plan = preflight(
            &active,
            &fake,
            &sel,
            &history,
            current,
            &cancel,
            log.notify(),
        )
        .await;
        let context = ledger(&sel, &plan.extras, &plan.history).unwrap();
        if trigger == "background" {
            assert!(plan.outcome.is_none());
            assert!(context.total() * 10 >= plan.limit * 7);
            assert!(log.entries.lock().unwrap().is_empty());
            Reporter {
                active: &active,
                flash: true,
                provider: &fake,
                model: &sel.model.id,
                notify: log.notify(),
                cancel: &cancel,
            }
            .background(
                plan.background(&active, &context, 0).unwrap(),
                None,
                "turn".into(),
            )
            .await;
        } else {
            assert!(!plan.outcome.unwrap().1);
            assert_eq!(log.entries.lock().unwrap()[2], context.snapshot("c"));
        }
        log.check(trigger, true);
        let anchor = active.anchor.clone();
        drop(active);
        let again = open(&dir).await;
        again
            .store
            .read(|c| {
                let saved = progress::completed(c, "c")?;
                let events = log.entries.lock().unwrap();
                assert_eq!(saved.len(), 1);
                assert_eq!(saved[0]["after_turn"], anchor);
                assert_eq!(saved[0]["id"], events[0]["id"]);
                assert!(progress::completed(c, "other")?.is_empty());
                let context: String = c.query_row(
                    "SELECT context_json FROM turns WHERE client_id = ?",
                    [anchor],
                    |r| r.get(0),
                )?;
                assert_eq!(serde_json::from_str::<Value>(&context).unwrap(), events[2]);
                Ok(())
            })
            .unwrap();
    }
}

#[tokio::test]
async fn five_replies_share_a_slow_summary_and_before_send_uses_its_checkpoint() {
    use crate::tutor_turn::{run, TutorTurn};
    use studypal_harness::{agent::events::TurnStatus, registry::capability::Kind};
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    let (sel, mut history) = sample();
    let mut slow = Script::new().delay(Duration::from_millis(5));
    slow.steps.extend(answer().steps);
    let fake = FakeProvider::with([slow]);
    let cancel = CancellationToken::new();
    let log = Events::default();
    let reporter = Reporter {
        active: &active,
        provider: &fake,
        model: &sel.model.id,
        flash: true,
        notify: log.notify(),
        cancel: &cancel,
    };
    let plan = active.prepare(&sel, &history, 1, &cancel).await;
    let context = ledger(&sel, &plan.extras, &plan.history).unwrap();
    let job = plan.background(&active, &context, 0).unwrap();
    // Poll only until the request starts. Keep the response suspended for all
    // five turns without relying on elapsed time or scheduler speed.
    let mut running = std::pin::pin!(reporter.background(job, None, "first".into()));
    tokio::select! {
        biased;
        _ = async { while fake.calls() == 0 { tokio::task::yield_now().await; } } => {}
        _ = &mut running => panic!("completed before receiving a reply"),
    }
    let mut other = active.clone();
    other.chat = "other".into();
    assert!(Flight::claim(&other).is_ok());
    for seq in 31..=35 {
        history.push(AnsweredTurn::from_scene(
            seq,
            "再讲讲".into(),
            "好".into(),
            &Scene::default(),
        ));
        let next = active.plan(&fake, &sel, &history, 1, &cancel).await;
        assert!(next.outcome.is_none());
        let usage = ledger(&sel, &next.extras, &next.history).unwrap();
        assert!(usage.total() * 10 >= next.limit * 7);
        assert!(next.background(&active, &usage, 0).is_none());
    }
    let stale = active.prepare(&sel, &history, 1, &cancel).await;
    let mut waiting = std::pin::pin!(active.plan(&fake, &sel, &history, 3000, &cancel));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut waiting)
            .await
            .is_err()
    );
    assert_eq!(fake.calls(), 1);
    running.await;
    let fresh = waiting.await;
    assert!(fresh.outcome.is_none());
    assert_eq!(fresh.extras.checkpoint.len(), 1);
    assert!(fresh.history.first().unwrap().seq > 1);
    assert_eq!(fresh.history.last().unwrap().seq, 35);
    // One more answer started before the checkpoint but completed after it.
    let usage = ledger(&sel, &stale.extras, &stale.history).unwrap();
    reporter
        .background(
            stale.background(&active, &usage, 0).unwrap(),
            None,
            "late".into(),
        )
        .await;
    log.check("background", true);
    assert_eq!(fake.calls(), 1);
    for kind in [Kind::Text, Kind::Live] {
        let options = crate::options::Options {
            turn: Some(Active {
                anchor: new_id(),
                ..active.clone()
            }),
            ..Default::default()
        };
        fake.push(Script::answer(
            r#"{"sentences":[{"display":"好","speech":"好"}]}"#,
        ));
        let result = run(
            &fake,
            &sel,
            TutorTurn {
                options: &options,
                kind,
                conversation: &active.chat,
                question: "继续",
                scene: &Scene::default(),
                history: &history,
                voice: None,
                started: std::time::Instant::now(),
                offset_ms: 0,
            },
            Arc::new(|_, _| {}),
            None,
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(result.status, TurnStatus::Completed);
    }
    assert_eq!(
        fake.requests()
            .iter()
            .filter(|r| r.purpose == Purpose::Compact)
            .count(),
        1
    );
}

#[tokio::test]
async fn waiting_on_a_failed_summary_does_not_charge_or_report_it_twice() {
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    let (sel, history) = sample();
    let fake = FakeProvider::new();
    let cancel = CancellationToken::new();
    let first = Flight::claim(&active).unwrap();
    let mut waiting = std::pin::pin!(active.plan(&fake, &sel, &history, 3000, &cancel));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut waiting)
            .await
            .is_err()
    );
    drop(first); // No checkpoint was saved.
    let plan = waiting.await;
    assert!(plan.outcome.is_none() && plan.usage.is_none());
    assert_eq!(fake.calls(), 0);
    assert!(plan.history.len() < history.len());
    let old = ledger(&sel, &ExtraBlocks::default(), &history).unwrap();
    assert!(plan.background(&active, &old, 0).is_none());
    assert!(Flight::claim(&active).is_ok());
}

#[tokio::test]
async fn abort_or_cancel_during_summary_always_closes_the_notice() {
    for abort in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let active = seed(&dir).await;
        let (sel, history) = sample();
        let fake = FakeProvider::with([Script::new().delay(Duration::from_secs(60))]);
        let log = Events::default();
        let cancel = CancellationToken::new();
        {
            let future = preflight(&active, &fake, &sel, &history, 3000, &cancel, log.notify());
            tokio::pin!(future);
            tokio::select! {
                _ = &mut future => panic!("unexpected completion"),
                _ = async {
                    while log.entries.lock().unwrap().is_empty() { tokio::task::yield_now().await; }
                } => {}
            }
            if !abort {
                cancel.cancel();
                future.await;
            }
        }
        log.check("before_send", false);
        assert!(Flight::claim(&active).is_ok());
        assert!(active
            .store
            .read(|c| progress::completed(c, "c"))
            .unwrap()
            .is_empty());
    }
}

#[tokio::test]
async fn failed_summary_and_omission_replay_only_completed_events() {
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    let (sel, history) = sample();
    let fake = FakeProvider::with([Script::answer("{}")]);
    let cancel = CancellationToken::new();
    let log = Events::default();
    preflight(
        &active,
        &fake,
        &sel,
        &history[..2],
        3000,
        &cancel,
        log.notify(),
    )
    .await;
    assert!(log.entries.lock().unwrap().is_empty());
    preflight(&active, &fake, &sel, &history, 3000, &cancel, log.notify()).await;
    log.check("before_send", false);
    let after = ledger(&sel, &ExtraBlocks::default(), &history[10..]).unwrap();
    for success in [false, true] {
        let log = Events::default();
        let omitted = progress::Omissions::new(&active, log.notify());
        omitted.start(10, after.total() + 1000);
        omitted.finish(success.then(|| after.snapshot("c")));
        omitted.flush().await;
        log.check("emergency", success);
    }
    let saved = active.store.read(|c| progress::completed(c, "c")).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["kind"], "omitted");
    assert_eq!(saved[0]["after_turn"], active.anchor);
}

#[tokio::test]
async fn deleted_conversation_or_racing_checkpoint_cannot_claim_a_second_success() {
    let dir = tempfile::tempdir().unwrap();
    let active = seed(&dir).await;
    let (sel, history) = sample();
    let context = ledger(&sel, &ExtraBlocks::default(), &history).unwrap();
    for (delete, expected) in [(false, true), (false, false), (true, false)] {
        let log = Events::default();
        let progress =
            Destination::new(&active, log.notify()).start("background", 3, context.total());
        if delete {
            active
                .store
                .write(|tx| {
                    tx.execute(
                        "UPDATE conversations SET deleted = 1 WHERE client_id = 'c'",
                        [],
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        let to = if delete { 5 } else { 3 };
        let after = context.after_summary(to, &entry(to, "{}"), &TokenEstimator::default());
        let saved = progress
            .commit(
                after.snapshot("c"),
                Some(Checkpoint {
                    to,
                    text: "{}".into(),
                }),
                None,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(saved, expected);
        log.check("background", expected);
    }
    active
        .store
        .read(|c| {
            assert!(progress::completed(c, "c")?.is_empty());
            for sql in [
                "SELECT count(*) FROM compaction_notices",
                "SELECT count(*) FROM checkpoints",
            ] {
                assert_eq!(c.query_row(sql, [], |r| r.get::<_, i64>(0))?, 1);
            }
            Ok(())
        })
        .unwrap();
}
