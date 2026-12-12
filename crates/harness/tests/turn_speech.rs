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
use studypal_harness::registry::read_aloud::ReadAloud;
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
            TurnEvent::Started{..}, TurnEvent::Context{..}, TurnEvent::Text{..}, TurnEvent::Sentence{display:first,..},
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

/// What was heard, in order: who said it and each byte of audio.
type Heard = Arc<Mutex<Vec<(&'static str, u8)>>>;

/// The model writes `first` (all in one piece), calls read_aloud while the first
/// sentence is being read, then explains with "Then." and "Last.". Returns what was
/// heard, the texts sent to the voice in order, and the captions.
async fn read_aloud_after(first: &[&str]) -> (Vec<(&'static str, u8)>, Vec<String>, Vec<String>) {
    let mut reply = Reply::ok("audio/pcm", vec![vec![1, 2], vec![3, 4], vec![5, 6]]);
    reply.pause = Duration::from_millis(40);
    let server = Server::start(reply).await;
    let queue = Arc::new(local_queue(&server));
    let voice = CancellationToken::new();
    let heard: Heard = Arc::default();
    let sink = heard.clone();
    let tool = ReadAloud::new(
        queue.clone(),
        Arc::new(move |chunk: &[u8]| {
            let mut heard = sink.lock().unwrap();
            heard.extend(chunk.iter().map(|b| ("passage", *b)));
        }),
    );
    let mut executor = Executor::new();
    executor.register(Arc::new(tool)).unwrap();
    let sentences: Vec<_> = first
        .iter()
        .map(|s| serde_json::json!({"display": s, "speech": s}))
        .collect();
    let first = serde_json::json!({ "sentences": sentences }).to_string();
    let rest = r#"{"sentences":[{"display":"Then.","speech":"Then."},{"display":"Last.","speech":"Last."}]}"#;
    let fake = FakeProvider::with([
        // The call's tokens stream in after the sentences, as a model sends them, while
        // the first sentence is still being read and any others wait for the voice.
        Script::new()
            .text(&first)
            .delay(Duration::from_millis(20))
            .tool_call(0, "call-1", "read_aloud", &[r#"{"text":"Passage."}"#])
            .done(FinishReason::ToolCalls),
        Script::answer(rest),
    ]);
    let settings = ChatSettings {
        url: "https://api.deepseek.com".into(),
        model: String::new(),
    };
    let selection = select_for_settings(&settings, Purpose::Chat, ModelNeed::default()).unwrap();
    assert!(selection.tools_with_json);
    let log = Arc::new(Log::default());
    let bus = EventBus::new(16, vec![log.clone()]);
    let est = TokenEstimator::default();
    let answer = heard.clone();
    let on_audio = move |chunk: &[u8]| {
        let mut heard = answer.lock().unwrap();
        heard.extend(chunk.iter().map(|b| ("answer", *b)));
    };
    let mut runner = turn::runner(&fake, &selection, &executor, &bus, &est);
    runner.speech = Some(SpeechOutput {
        queue: &queue,
        cancel: &voice,
        wake_words: &[],
        audio: &on_audio,
    });
    let mut cap = turn::capability();
    cap.tools = &["read_aloud"];
    let scene = Default::default();
    let never = CancellationToken::new();
    let report = tokio::time::timeout(
        Duration::from_secs(3),
        runner.run(&cap, turn::input(&scene), never.clone()),
    )
    .await
    .unwrap();
    assert_eq!(report.status, TurnStatus::Completed);
    assert_eq!(fake.requests()[0].tools[0].name, "read_aloud");
    queue.wait_idle(&never).await;
    let read = server
        .seen()
        .iter()
        .map(|s| s.body["input"].as_str().unwrap().to_owned())
        .collect();
    let events = log.events.lock().unwrap();
    assert!(!events.iter().any(|e| matches!(e, TurnEvent::Error { .. })));
    let captions = events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Sentence { display, .. } => Some(display.clone()),
            _ => None,
        })
        .collect();
    let heard = heard.lock().unwrap().clone();
    (heard, read, captions)
}

fn all(who: &'static str) -> impl Iterator<Item = (&'static str, u8)> {
    (1..=6).map(move |b| (who, b))
}

#[tokio::test]
async fn the_answer_after_read_aloud_is_spoken_once_the_passage_ends() {
    let (heard, read, captions) = read_aloud_after(&["First."]).await;
    let expected: Vec<_> = all("answer")
        .chain(all("passage"))
        .chain(all("answer"))
        .chain(all("answer"))
        .collect();
    assert_eq!(
        heard, expected,
        "the whole first sentence, the passage, then the explanation, never overlapping"
    );
    assert_eq!(read, ["First.", "Passage.", "Then.", "Last."]);
    assert_eq!(captions, ["First.", "Then.", "Last."]);
}

#[tokio::test]
async fn read_aloud_waits_for_sentences_written_before_the_call() {
    // "Second." is still waiting for the voice when read_aloud is called: it was
    // written first, so it is read first.
    let (heard, read, captions) = read_aloud_after(&["First.", "Second."]).await;
    assert_eq!(read, ["First.", "Second.", "Passage.", "Then.", "Last."]);
    let expected: Vec<_> = all("answer")
        .chain(all("answer"))
        .chain(all("passage"))
        .chain(all("answer"))
        .chain(all("answer"))
        .collect();
    assert_eq!(heard, expected);
    assert_eq!(captions, ["First.", "Second.", "Then.", "Last."]);
}

/// Sentences hold their places in the speech queue from the moment they are written.
/// When the voice is muted or the turn interrupted with sentences still waiting, those
/// places are given up, so speech queued afterwards is never held up behind them.
#[tokio::test]
async fn muting_or_interrupting_with_sentences_waiting_never_blocks_later_speech() {
    for interrupt in [false, true] {
        let mut reply = Reply::ok("audio/pcm", vec![vec![1, 2]]);
        reply.pause = Duration::from_millis(25);
        reply.endless = true;
        let server = Server::start(reply).await;
        let queue = local_queue(&server);
        // Both sentences arrive at once: "Second." waits while "First." is read.
        let case = Case::new(Script::answer(turn::ANSWER));
        let report = case
            .run(true, Some(&queue), || {
                if interrupt {
                    case.turn_cancel.cancel()
                } else {
                    case.voice_cancel.cancel()
                }
            })
            .await;
        let expected = if interrupt {
            TurnStatus::Cancelled
        } else {
            TurnStatus::Completed
        };
        assert_eq!(report.status, expected, "interrupt: {interrupt}");
        assert_eq!(
            server.seen().len(),
            1,
            "only the first sentence reached the voice"
        );
        let never = CancellationToken::new();
        tokio::time::timeout(Duration::from_secs(1), queue.wait_idle(&never))
            .await
            .unwrap_or_else(|_| {
                panic!("a waiting place was never given up (interrupt: {interrupt})")
            });
    }
}
