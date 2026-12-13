#[path = "common/turn.rs"]
mod turn;

use std::sync::{Arc, Mutex};
use studypal_harness::{
    agent::{
        context::AnsweredTurn,
        events::{Envelope, EventBus, EventSink, TurnEvent, TurnStatus},
    },
    channels::scene::Scene,
    llm::{catalog::*, tokens::TokenEstimator, ErrorCode, Purpose},
    registry::executor::Executor,
    runtime::turn::TurnInput,
    testing::{FakeProvider, Script},
};

#[derive(Default)]
struct Log(Mutex<Vec<TurnEvent>>);

impl EventSink for Log {
    fn send(&self, e: &Envelope) {
        self.0.lock().unwrap().push(e.event.clone());
    }
}

#[tokio::test]
async fn oversized_retry_omits_groups_and_pairs_even_if_input_alone_is_too_large() {
    let cap = turn::capability();
    let model = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let scene = Scene::default();
    // Non-contiguous seqs ensure the count is the number of groups, not a range.
    let history: Vec<_> = (1..=12)
        .map(|i| AnsweredTurn::from_scene(3 * i, "why".repeat(200), "A".into(), &scene))
        .collect();
    for (count, length) in [(12, 1), (1, 4000), (0, 4000)] {
        let fake = FakeProvider::with([
            Script::refuse(ErrorCode::ContextTooLong, "too long"),
            Script::answer(turn::ANSWER),
        ]);
        let log = Arc::new(Log::default());
        let bus = EventBus::new(32, vec![log.clone()]);
        let report = turn::runner(
            &fake,
            &model,
            &Executor::new(),
            &bus,
            &TokenEstimator::default(),
        )
        .run(
            &cap,
            TurnInput {
                history: &history[..count],
                question: &"x".repeat(length),
                ..turn::input(&scene)
            },
            Default::default(),
        )
        .await;
        let events = log.0.lock().unwrap();
        let mut starts = vec![];
        let mut ends = vec![];
        for e in events.iter() {
            match e {
                TurnEvent::Compacted { .. } => panic!("retry did not write a summary"),
                TurnEvent::OmissionStarted { turns, before } => starts.push((*turns, *before)),
                TurnEvent::OmissionFinished { after } => ends.push(after),
                _ => {}
            }
        }
        assert_eq!(starts.len(), usize::from(count > 0));
        assert_eq!(ends.len(), starts.len());
        if count == 12 {
            assert_eq!(report.status, TurnStatus::Completed);
            let (first, retry) = (&report.ledgers[0], &report.ledgers[1]);
            assert_eq!(first.available, retry.available);
            assert_eq!(
                starts[0],
                (first.turns.len() - retry.turns.len(), first.total())
            );
            assert_eq!(ends[0].as_ref().unwrap(), &retry.snapshot("c"));
        } else {
            assert_eq!(report.status, TurnStatus::Failed);
            assert!(ends.iter().all(|event| event.is_none()));
        }
    }
}
