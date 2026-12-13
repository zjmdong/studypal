//! The turn event bus (H-07).

use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studypal_harness::agent::events::{
    Card, Envelope, EventBus, EventSink, Received, TurnEvent, TurnStatus,
};
use studypal_harness::llm::error::ErrorCode;

/// A sink that keeps everything, like the app's bridge would see it.
#[derive(Default)]
struct Recorder(Mutex<Vec<Envelope>>);

impl EventSink for Recorder {
    fn send(&self, envelope: &Envelope) {
        self.0.lock().unwrap().push(envelope.clone());
    }
}

impl Recorder {
    fn events(&self) -> Vec<TurnEvent> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.event.clone())
            .collect()
    }
}

fn bus_with_sink(capacity: usize) -> (EventBus, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let bus = EventBus::new(capacity, vec![recorder.clone() as Arc<dyn EventSink>]);
    (bus, recorder)
}

fn sentence(n: usize) -> TurnEvent {
    TurnEvent::Sentence {
        display: format!("第{n}句"),
        speech: format!("第{n}句"),
    }
}

async fn next(sub: &mut studypal_harness::agent::events::Subscriber) -> Envelope {
    match tokio::time::timeout(Duration::from_secs(5), sub.recv()).await {
        Ok(Some(Received::Event(e))) => e,
        other => panic!("expected an event, got {other:?}"),
    }
}

#[tokio::test]
async fn a_turn_sends_its_whole_sequence_in_order() {
    let (bus, recorder) = bus_with_sink(64);
    let mut sub = bus.subscribe();
    let mut turn = bus.start_turn("conv-1", "tutor.live", "deepseek-flash");
    let card = Card {
        kind: "mistake".into(),
        data: json!({"id": 1}),
    };
    let body = [
        TurnEvent::Text {
            delta: "第一".into(),
        },
        sentence(1),
        TurnEvent::ToolStarted {
            call_id: "c1".into(),
            name: "read_aloud".into(),
            args_preview: "{\"text\":\"…\"}".into(),
        },
        TurnEvent::ToolFinished {
            call_id: "c1".into(),
            ok: true,
            error: None,
            summary: "已朗读".into(),
            card: Some(card),
        },
        TurnEvent::Compacted {
            from_seq: 1,
            to_seq: 8,
        },
        TurnEvent::Usage {
            input: 1200,
            cached: 1024,
            output: 80,
        },
    ];
    for event in body.clone() {
        assert!(turn.emit(event));
    }
    turn.finish(TurnStatus::Completed);
    let turn_id = turn.id().to_owned();
    drop(turn);

    let mut want = vec![TurnEvent::Started {
        capability: "tutor.live".into(),
        model: "deepseek-flash".into(),
    }];
    want.extend(body);
    want.push(TurnEvent::Finished {
        status: TurnStatus::Completed,
    });
    assert_eq!(
        recorder.events(),
        want,
        "dropping a finished turn adds nothing"
    );

    let mut got = Vec::<Envelope>::new();
    for event in &want {
        let e = next(&mut sub).await;
        assert_eq!(&e.event, event);
        assert_eq!(e.conversation_id, "conv-1");
        assert_eq!(e.turn_id, turn_id);
        if let Some(prev) = got.last() {
            assert_eq!(e.seq, prev.seq + 1);
            assert!(e.at_ms >= prev.at_ms);
        }
        got.push(e);
    }
    assert_eq!(
        got,
        *recorder.0.lock().unwrap(),
        "sink and subscriber agree"
    );
    drop(bus);
    assert!(sub.recv().await.is_none(), "the bus is gone");
}

#[tokio::test]
async fn at_ms_counts_from_the_turn_start() {
    let (bus, recorder) = bus_with_sink(16);
    let mut turn = bus.start_turn("c", "tutor.text", "m");
    tokio::time::sleep(Duration::from_millis(30)).await;
    turn.emit(sentence(1));
    turn.finish(TurnStatus::Completed);
    let seen = recorder.0.lock().unwrap().clone();
    assert!(seen[0].at_ms < 30);
    assert!(seen[1].at_ms >= 30, "{}", seen[1].at_ms);
}

#[tokio::test]
async fn a_turn_ends_exactly_once() {
    let (bus, recorder) = bus_with_sink(16);
    let mut turn = bus.start_turn("c", "tutor.live", "m");
    assert!(
        !turn.emit(TurnEvent::Finished {
            status: TurnStatus::Completed
        }),
        "Finished only through finish()"
    );
    turn.finish(TurnStatus::Completed);
    turn.finish(TurnStatus::Failed);
    turn.cancel();
    turn.fail(ErrorCode::Network, "late");
    assert!(!turn.emit(sentence(1)), "nothing after Finished");
    drop(turn);
    let finished = recorder
        .events()
        .into_iter()
        .filter(TurnEvent::is_finished)
        .collect::<Vec<_>>();
    assert_eq!(
        finished,
        [TurnEvent::Finished {
            status: TurnStatus::Completed
        }]
    );
    assert_eq!(recorder.events().len(), 2);
}

#[tokio::test]
async fn cancelling_ends_the_turn() {
    let (bus, recorder) = bus_with_sink(16);
    let mut turn = bus.start_turn("c", "tutor.live", "m");
    turn.emit(sentence(1));
    turn.cancel();
    assert_eq!(
        recorder.events().last(),
        Some(&TurnEvent::Finished {
            status: TurnStatus::Cancelled
        })
    );
}

#[tokio::test]
async fn a_turn_dropped_unfinished_is_cancelled() {
    let (bus, recorder) = bus_with_sink(16);
    {
        let mut turn = bus.start_turn("c", "tutor.live", "m");
        turn.emit(sentence(1));
    }
    assert_eq!(
        recorder.events().last(),
        Some(&TurnEvent::Finished {
            status: TurnStatus::Cancelled
        })
    );
}

#[tokio::test]
async fn an_aborted_task_still_finishes_its_turn() {
    // The app aborts a running answer when the student interrupts (`jobs.abort_all()`).
    let (bus, recorder) = bus_with_sink(16);
    let mut sub = bus.subscribe();
    let task_bus = bus.clone();
    let task = tokio::spawn(async move {
        let mut turn = task_bus.start_turn("c", "tutor.live", "m");
        turn.emit(sentence(1));
        std::future::pending::<()>().await;
        turn.finish(TurnStatus::Completed);
    });
    assert!(matches!(
        next(&mut sub).await.event,
        TurnEvent::Started { .. }
    ));
    assert_eq!(next(&mut sub).await.event, sentence(1));
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        next(&mut sub).await.event,
        TurnEvent::Finished {
            status: TurnStatus::Cancelled
        }
    );
    assert_eq!(recorder.events().len(), 3);
}

#[tokio::test]
async fn an_error_is_reported_then_the_turn_fails() {
    let (bus, recorder) = bus_with_sink(16);
    let mut turn = bus.start_turn("c", "tutor.text", "m");
    turn.emit(sentence(1));
    turn.fail(ErrorCode::UpstreamUnavailable, "服务暂时不可用");
    drop(turn);
    let events = recorder.events();
    assert_eq!(
        &events[2..],
        [
            TurnEvent::Error {
                code: ErrorCode::UpstreamUnavailable,
                message: "服务暂时不可用".into(),
            },
            TurnEvent::Finished {
                status: TurnStatus::Failed
            },
        ]
    );
}

#[tokio::test]
async fn every_subscriber_gets_every_event() {
    let (bus, _) = bus_with_sink(64);
    let mut subs = [bus.subscribe(), bus.subscribe(), bus.subscribe()];
    let mut a = bus.start_turn("c1", "tutor.live", "m");
    let mut b = bus.start_turn("c2", "tutor.text", "m");
    a.emit(sentence(1));
    b.emit(sentence(2));
    b.finish(TurnStatus::Completed);
    a.cancel();
    let late = bus.subscribe();
    for sub in &mut subs {
        let mut seen = Vec::new();
        for _ in 0..6 {
            let e = next(sub).await;
            seen.push((e.seq, e.conversation_id, e.event));
        }
        assert_eq!(
            seen.iter().map(|s| s.0).collect::<Vec<_>>(),
            (1..=6).collect::<Vec<_>>()
        );
        assert_eq!(seen[5].1, "c1");
        assert!(seen[5].2.is_finished());
    }
    drop((a, b, bus));
    let mut late = late;
    assert!(
        late.recv().await.is_none(),
        "subscribers see only later events"
    );
}

#[tokio::test]
async fn a_lagging_subscriber_learns_what_it_missed_and_keeps_every_finished() {
    let (bus, recorder) = bus_with_sink(4);
    let mut sub = bus.subscribe();
    // Three short turns and the start of a fourth: far more than 4 events.
    let mut ids = Vec::new();
    for n in 0..3 {
        let mut turn = bus.start_turn("c", "tutor.live", "m");
        for i in 0..3 {
            turn.emit(sentence(n * 10 + i));
        }
        turn.finish(TurnStatus::Completed);
        ids.push(turn.id().to_owned());
    }
    let mut open = bus.start_turn("c", "tutor.live", "m");
    open.emit(sentence(99));
    let total = recorder.events().len() as u64; // 3 × 5 + 2 = 17

    let Some(Received::Lagged {
        missed,
        finished,
        complete,
    }) = sub.recv().await
    else {
        panic!("expected a lag report");
    };
    assert!(complete);
    // The channel keeps the last 4 events (seq 14..=17); 13 were dropped. The `Finished`
    // of turns 1 and 2 were among them; turn 3's (seq 15) is still in the channel.
    assert_eq!(missed, total - 4);
    assert_eq!(
        finished
            .iter()
            .map(|f| f.turn_id.clone())
            .collect::<Vec<_>>(),
        ids[..2]
    );
    assert!(finished.iter().all(|f| f.event.is_finished()));

    let rest = [
        next(&mut sub).await,
        next(&mut sub).await,
        next(&mut sub).await,
        next(&mut sub).await,
    ];
    assert_eq!(
        rest.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [14, 15, 16, 17]
    );
    assert_eq!(rest[1].turn_id, ids[2]);
    assert!(rest[1].event.is_finished());

    // The open turn ends while the subscriber keeps up: an ordinary event.
    open.cancel();
    assert_eq!(
        next(&mut sub).await.event,
        TurnEvent::Finished {
            status: TurnStatus::Cancelled
        }
    );
}

#[tokio::test]
async fn a_subscriber_lagging_until_the_bus_closes_still_gets_the_finished() {
    let (bus, _) = bus_with_sink(2);
    let mut sub = bus.subscribe();
    let mut turn = bus.start_turn("c", "tutor.live", "m");
    for i in 0..5 {
        turn.emit(sentence(i));
    }
    turn.finish(TurnStatus::Completed);
    let id = turn.id().to_owned();
    drop((turn, bus));
    // Events 7 and 8 … only 2 kept; Finished (seq 7) is the last of them.
    let mut finishes = Vec::new();
    let mut lagged = false;
    while let Some(received) = sub.recv().await {
        match received {
            Received::Lagged { finished, .. } => {
                lagged = true;
                finishes.extend(finished);
            }
            Received::Event(e) if e.event.is_finished() => finishes.push(e),
            Received::Event(_) => {}
        }
    }
    assert!(lagged);
    assert_eq!(
        finishes.len(),
        1,
        "exactly one Finished, never lost or doubled"
    );
    assert_eq!(finishes[0].turn_id, id);
}

#[tokio::test]
async fn a_lag_past_the_kept_finished_events_says_so() {
    let (bus, _) = bus_with_sink(1);
    let mut sub = bus.subscribe();
    for _ in 0..300 {
        bus.start_turn("c", "tutor.live", "m")
            .finish(TurnStatus::Completed);
    }
    let Some(Received::Lagged {
        finished, complete, ..
    }) = sub.recv().await
    else {
        panic!("expected a lag report");
    };
    assert!(!complete, "some Finished were no longer kept");
    // 256 are kept; the newest is still in the channel and comes next as an event.
    assert_eq!(finished.len(), 255);
    let last = next(&mut sub).await;
    assert!(last.event.is_finished());
    assert_eq!(last.seq, finished.last().unwrap().seq + 2);
}

#[test]
fn events_serialize_for_the_developer_panel() {
    let usage = TurnEvent::Usage {
        input: 10,
        cached: 4,
        output: 2,
    };
    assert_eq!(
        serde_json::to_value(&usage).unwrap(),
        json!({"type": "usage", "input": 10, "cached": 4, "output": 2}),
        "token counts only, no quota fields"
    );
    let envelope = Envelope {
        seq: 3,
        conversation_id: "c".into(),
        turn_id: "t".into(),
        at_ms: 120,
        event: TurnEvent::Finished {
            status: TurnStatus::Cancelled,
        },
    };
    assert_eq!(
        serde_json::to_value(&envelope).unwrap(),
        json!({
            "seq": 3, "conversation_id": "c", "turn_id": "t", "at_ms": 120,
            "event": {"type": "finished", "status": "cancelled"}
        })
    );
    assert_eq!(
        serde_json::to_value(TurnEvent::Error {
            code: ErrorCode::RateLimited,
            message: "稍后再试".into()
        })
        .unwrap(),
        json!({"type": "error", "code": "rate_limited", "message": "稍后再试"})
    );
}
