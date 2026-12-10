mod mock_http;
use mock_http::{endpoint, nowhere, Reply, Server};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use studypal_harness::agent::events::{Envelope, EventBus, EventSink, TurnEvent, TurnStatus};
use studypal_harness::channels::{
    endpoint::{Endpoint, Provider},
    speech::{SpeechQueue, Synthesizer},
};
use studypal_harness::llm::{catalog::*, tokens::TokenEstimator, ErrorCode, FinishReason, Purpose};
use studypal_harness::registry::executor::Executor;
use studypal_harness::runtime::turn::{SpeechOutput, TurnReport};
use studypal_harness::testing::{FakeProvider, Script};
use tokio_util::sync::CancellationToken;

#[path = "common/turn.rs"]
mod turn;

#[derive(Debug, PartialEq)]
enum Playback {
    Caption(String),
    Audio(u8),
}

#[derive(Default)]
struct Log {
    events: Mutex<Vec<TurnEvent>>,
    playback: Mutex<Vec<Playback>>,
}

impl EventSink for Log {
    fn send(&self, e: &Envelope) {
        if let TurnEvent::Sentence { display, .. } = &e.event {
            self.playback
                .lock()
                .unwrap()
                .push(Playback::Caption(display.clone()));
        }
        self.events.lock().unwrap().push(e.event.clone());
    }
}

struct Case {
    log: Arc<Log>,
    turn_cancel: CancellationToken,
    voice_cancel: CancellationToken,
    fake: FakeProvider,
}

impl Case {
    fn new(script: Script) -> Self {
        Self {
            log: Arc::default(),
            turn_cancel: Default::default(),
            voice_cancel: Default::default(),
            fake: FakeProvider::with([script]),
        }
    }

    async fn run(
        &self,
        speak: bool,
        queue: Option<&SpeechQueue>,
        after_audio: impl Fn() + Send + Sync,
    ) -> TurnReport {
        let bus = EventBus::new(16, vec![self.log.clone()]);
        let selection = select_for_settings(
            &ChatSettings::default(),
            Purpose::Chat,
            ModelNeed::default(),
        )
        .unwrap();
        let executor = Executor::new();
        let est = TokenEstimator::default();
        let on_audio = |chunk: &[u8]| {
            assert!(!self
                .log
                .events
                .lock()
                .unwrap()
                .iter()
                .any(TurnEvent::is_finished));
            self.log
                .playback
                .lock()
                .unwrap()
                .extend(chunk.iter().copied().map(Playback::Audio));
            after_audio();
        };
        let mut runner = turn::runner(&self.fake, &selection, &executor, &bus, &est);
        runner.speech = queue.map(|queue| SpeechOutput {
            queue,
            cancel: &self.voice_cancel,
            wake_words: &[],
            audio: &on_audio,
        });
        let mut cap = turn::capability();
        cap.speak = speak;
        let scene = Default::default();
        let report = tokio::time::timeout(
            Duration::from_secs(3),
            runner.run(&cap, turn::input(&scene), self.turn_cancel.clone()),
        )
        .await
        .unwrap();
        let events = self.log.events.lock().unwrap();
        assert!(matches!(events.first(), Some(TurnEvent::Started { .. })));
        assert_eq!(
            events.last(),
            Some(&TurnEvent::Finished {
                status: report.status
            })
        );
        assert_eq!(events.iter().filter(|e| e.is_finished()).count(), 1);
        report
    }
}

fn queue(ep: Endpoint) -> SpeechQueue {
    SpeechQueue::new(Synthesizer::new(reqwest::Client::new(), ep, "voice"))
}

fn local_queue(server: &Server) -> SpeechQueue {
    queue(endpoint(server, Some(Provider::Compatible), "/v1", "fake"))
}

#[tokio::test]
async fn each_caption_precedes_its_audio_and_waits_for_all_previous_audio() {
    let mut reply = Reply::ok("audio/pcm", vec![vec![1, 2], vec![3, 4]]);
    reply.pause = Duration::from_millis(25);
    let server = Server::start(reply).await;
    let case = Case::new(Script::answer(turn::ANSWER)); // Both sentences arrive in one delta.
    let report = case.run(true, Some(&local_queue(&server)), || {}).await;
    assert_eq!(report.status, TurnStatus::Completed);
    use Playback::{Audio, Caption};
    assert_eq!(
        *case.log.playback.lock().unwrap(),
        [
            Caption("First.".into()),
            Audio(1),
            Audio(2),
            Audio(3),
            Audio(4),
            Caption("Second.".into()),
            Audio(1),
            Audio(2),
            Audio(3),
            Audio(4),
        ]
    );
    let seen = server.seen();
    assert_eq!(
        seen.iter()
            .map(|r| r.body["input"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["First.", "Second."]
    );
}

fn two_deltas(gap: Duration) -> Script {
    let (first, second) = turn::ANSWER.split_once(",{").unwrap();
    let mut script = Script::new().text(first);
    if !gap.is_zero() {
        script = script.delay(gap);
    }
    script
        .text(&format!(",{{{second}"))
        .done(FinishReason::Stop)
}

#[tokio::test]
async fn disabled_speech_publishes_each_caption_as_soon_as_it_is_parsed() {
    let server = Server::start(Reply::ok("audio/pcm", vec![vec![1, 2]])).await;
    let queue = local_queue(&server);
    for (speak, output, muted) in [
        (false, Some(&queue), false),
        (true, None, false),
        (true, Some(&queue), true),
    ] {
        let case = Case::new(two_deltas(Duration::ZERO));
        if muted {
            case.voice_cancel.cancel();
        }
        let report = case.run(speak, output, || panic!("unexpected audio")).await;
        assert_eq!(report.status, TurnStatus::Completed);
        let events = case.log.events.lock().unwrap();
        assert!(matches!(events.as_slice(), [
            TurnEvent::Started{..}, TurnEvent::Text{..}, TurnEvent::Sentence{display:first,..},
            TurnEvent::Text{..}, TurnEvent::Sentence{display:second,..}, TurnEvent::Usage{..}, TurnEvent::Finished{..}
        ] if first == "First." && second == "Second."));
    }
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn synthesis_errors_reach_the_student_verbatim() {
    let mut reply = Reply::ok("text/plain", vec![b"fixture response body".to_vec()]);
    reply.status = 401;
    let server = Server::start(reply).await;
    for (queue, message) in [
        (local_queue(&server), "语音合成返回 HTTP 401"),
        (queue(nowhere()), "语音合成连接失败"),
    ] {
        let case = Case::new(Script::answer(turn::ANSWER));
        let report = case
            .run(true, Some(&queue), || panic!("unexpected audio"))
            .await;
        assert_eq!(report.status, TurnStatus::Failed);
        let events = case.log.events.lock().unwrap();
        assert_eq!(
            events[events.len() - 2],
            TurnEvent::Error {
                code: ErrorCode::Internal,
                message: message.into()
            }
        );
    }
}

#[tokio::test]
async fn muting_during_audio_releases_queued_captions_without_cancelling_the_turn() {
    let mut reply = Reply::ok("audio/pcm", vec![vec![1, 2]]);
    reply.pause = Duration::from_millis(25);
    reply.endless = true;
    let server = Server::start(reply).await;
    let case = Case::new(Script::answer(turn::ANSWER));
    let report = case
        .run(true, Some(&local_queue(&server)), || {
            case.voice_cancel.cancel()
        })
        .await;
    assert_eq!(report.status, TurnStatus::Completed);
    assert_eq!(server.seen().len(), 1);
    use Playback::{Audio, Caption};
    assert_eq!(
        *case.log.playback.lock().unwrap(),
        [
            Caption("First.".into()),
            Audio(1),
            Audio(2),
            Caption("Second.".into())
        ]
    );
}

#[tokio::test]
async fn interrupting_the_turn_stops_speech_and_keeps_the_partial_answer() {
    let server = Server::start(Reply::ok("audio/pcm", vec![vec![1, 2]])).await;
    let case = Case::new(two_deltas(Duration::from_secs(10)));
    let report = case
        .run(true, Some(&local_queue(&server)), || {
            case.turn_cancel.cancel()
        })
        .await;
    assert_eq!(report.status, TurnStatus::Cancelled);
    assert_eq!(report.messages.len(), 1);
    assert_eq!(server.seen().len(), 1);
    use Playback::{Audio, Caption};
    assert_eq!(
        *case.log.playback.lock().unwrap(),
        [Caption("First.".into()), Audio(1), Audio(2)]
    );
}
