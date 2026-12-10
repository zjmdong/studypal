mod mock_http;
use mock_http::{endpoint, Reply, Server};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studypal_harness::channels::{
    endpoint::Provider,
    speech::{SpeechQueue, Synthesizer},
};
use tokio_util::sync::CancellationToken;

#[path = "common/turn.rs"]
mod turn;

#[tokio::test]
async fn runner_displays_and_speaks_each_sentence_in_order_and_stops_on_interrupt() {
    use studypal_harness::agent::events::{Envelope, EventBus, EventSink, TurnEvent, TurnStatus};
    use studypal_harness::llm::{catalog::*, tokens::TokenEstimator, FinishReason, Purpose};
    use studypal_harness::registry::executor::Executor;
    use studypal_harness::runtime::turn::SpeechOutput;
    use studypal_harness::testing::{FakeProvider, Script};

    #[derive(Default)]
    struct Log(Mutex<Vec<TurnEvent>>);
    impl EventSink for Log {
        fn send(&self, e: &Envelope) {
            self.0.lock().unwrap().push(e.event.clone());
        }
    }
    for interrupt in [false, true] {
        let server = Server::start(Reply::ok("audio/pcm", vec![vec![0, 0]])).await;
        let queue = SpeechQueue::new(Synthesizer::new(
            reqwest::Client::new(),
            endpoint(&server, Some(Provider::Compatible), "/v1", "fake"),
            "voice",
        ));
        let log = Arc::new(Log::default());
        let bus = EventBus::new(16, vec![log.clone()]);
        let (first, second) = turn::ANSWER.split_once(",{").unwrap();
        let script = Script::new()
            .text(first)
            .delay(if interrupt {
                Duration::from_secs(10)
            } else {
                Duration::ZERO
            })
            .text(&format!(",{{{second}"))
            .done(FinishReason::Stop);
        let fake = FakeProvider::with([script]);
        let selection = select_for_settings(
            &ChatSettings::default(),
            Purpose::Chat,
            ModelNeed::default(),
        )
        .unwrap();
        let executor = Executor::new();
        let est = TokenEstimator::default();
        let cancel = CancellationToken::new();
        let on_audio = |_: &[u8]| {
            assert!(!log.0.lock().unwrap().iter().any(TurnEvent::is_finished));
            if interrupt {
                cancel.cancel();
            }
        };
        let mut runner = turn::runner(&fake, &selection, &executor, &bus, &est);
        runner.speech = Some(SpeechOutput {
            queue: &queue,
            wake_words: &[],
            audio: &on_audio,
        });
        let cap = turn::capability();
        let scene = Default::default();
        let report = tokio::time::timeout(
            Duration::from_secs(3),
            runner.run(&cap, turn::input(&scene), cancel.clone()),
        )
        .await
        .unwrap();
        let status = if interrupt {
            TurnStatus::Cancelled
        } else {
            TurnStatus::Completed
        };
        assert_eq!(report.status, status);
        let spoken: Vec<_> = server
            .seen()
            .into_iter()
            .map(|r| r.body["input"].as_str().unwrap().to_owned())
            .collect();
        let expected = if interrupt {
            vec!["First."]
        } else {
            vec!["First.", "Second."]
        };
        assert_eq!(spoken, expected);
        let events = log.0.lock().unwrap();
        let shown: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Sentence { display, .. } => Some(display.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(shown, expected);
        assert!(matches!(events.first(), Some(TurnEvent::Started { .. })));
        assert!(matches!(
            events.first_chunk::<3>(),
            Some([
                TurnEvent::Started { .. },
                TurnEvent::Text { .. },
                TurnEvent::Sentence { .. }
            ])
        ));
        assert!(matches!(events[events.len() - 2], TurnEvent::Usage { .. }));
        assert_eq!(events.last(), Some(&TurnEvent::Finished { status }));
        assert_eq!(events.iter().filter(|e| e.is_finished()).count(), 1);
        assert_eq!(report.messages.len(), 1);
    }
}
