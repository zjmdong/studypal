#[path = "common/turn.rs"]
mod turn;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use studypal_harness::agent::context::*;
use studypal_harness::channels::scene::{Attachment, Scene};
use studypal_harness::llm::{catalog::*, tokens::TokenEstimator, *};
use studypal_harness::{
    agent::events::{EventBus, TurnStatus},
    registry::capability::Kind,
    registry::executor::Executor,
    testing::{FakeProvider, Script},
};

#[derive(Deserialize)]
struct Pair(String, String, #[serde(default)] Vec<Attachment>);
#[derive(Deserialize)]
struct Earlier {
    question: String,
    answer: String,
    scene: Scene,
}
#[derive(Deserialize)]
struct Input {
    mode: String,
    options: Value,
    scene: Scene,
    question: String,
    #[serde(default)]
    history: Vec<Pair>,
    #[serde(default)]
    events: Vec<Earlier>,
}

fn resolve_images(input: &mut Value, dir: &Path) {
    match input {
        Value::String(path) if path.starts_with("images/") => {
            *path = format!(
                "data:image/jpeg;base64,{}",
                STANDARD.encode(std::fs::read(dir.join(&*path)).unwrap())
            );
        }
        Value::Array(v) => v.iter_mut().for_each(|i| resolve_images(i, dir)),
        Value::Object(v) => v.values_mut().for_each(|i| resolve_images(i, dir)),
        _ => {}
    }
}

async fn check_cases(folder: &str, count: usize, check_runner: bool) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests")
        .join(folder);
    let mut tested = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let Some(case) = name.strip_suffix(".input.json") else {
            continue;
        };
        let mut input = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        resolve_images(&mut input, &dir);
        let input: Input = serde_json::from_value(input).unwrap();
        let expected = std::fs::read(dir.join(format!("{case}.request.json"))).unwrap();
        // The caller supplies the complete tutor prompt. All other inputs, including
        // the historical images and selection, come from the input side of the fixture.
        let recorded: Value = serde_json::from_slice(&expected).unwrap();
        let system = recorded["messages"][0]["content"].as_str().unwrap();
        let endpoint = &input.options["apis"]["chat"];
        let settings = ChatSettings {
            url: endpoint["url"].as_str().unwrap_or_default().into(),
            model: endpoint["model"].as_str().unwrap_or_default().into(),
        };
        let purpose = if input.mode == "live" {
            Purpose::Live
        } else {
            Purpose::Chat
        };
        let selection = select_for_settings(&settings, purpose, ModelNeed::default()).unwrap();
        let mut history: Vec<_> = input
            .history
            .into_iter()
            .enumerate()
            .map(|(i, Pair(question, answer, attachments))| AnsweredTurn {
                replay: vec![],
                seq: i as u64 + 1,
                page_id: 0,
                question,
                answer,
                attachments,
            })
            .collect();
        for e in input.events {
            history.push(AnsweredTurn::from_scene(
                history.len() as u64 + 1,
                e.question,
                e.answer,
                &e.scene,
            ));
        }
        let est = TokenEstimator::default();
        let mut out = Context {
            system,
            extras: &ExtraBlocks::default(),
            history: &history,
            scene: &input.scene,
            question: &input.question,
            purpose,
            max_context: 32_000,
        }
        .assemble(&selection, &est)
        .unwrap();
        assert_eq!(out.ledger.trimmed, 0, "{case}");
        assert!(
            out.ledger.total() <= u64::from(out.ledger.available),
            "{case}"
        );
        assert_eq!(
            out.ledger.total(),
            out.request
                .messages
                .iter()
                .map(|m| est.message(m))
                .sum::<u64>(),
            "{case}"
        );
        if case == "text-math-pdf-pages" {
            out.request
                .tools
                .push(studypal_harness::registry::schema::tool_schema(
                    &studypal_harness::pdf::ReadPdf::definition(),
                ));
        }
        let actual = serde_json::to_vec(&out.request.body(&out.wire)).unwrap();
        assert!(
            expected == actual,
            "{case}: first mismatch at byte {:?}",
            expected.iter().zip(&actual).position(|(a, b)| a != b)
        );
        if check_runner {
            let fake = FakeProvider::with([Script::answer(turn::ANSWER)]);
            let cap = turn::capability();
            let bus = EventBus::default();
            let executor = Executor::new();
            let runner = turn::runner(&fake, &selection, &executor, &bus, &est);
            let mut request = turn::input(&input.scene);
            request.history = &history;
            request.system = system;
            request.kind = if purpose == Purpose::Live {
                Kind::Live
            } else {
                Kind::Text
            };
            request.question = &input.question;
            let report = runner.run(&cap, request, Default::default()).await;
            assert_eq!(report.status, TurnStatus::Completed, "{case}");
            let requests = fake.requests();
            assert_eq!(requests.len(), 1, "{case}");
            let bytes = serde_json::to_vec(&requests[0].body(&selection.wire)).unwrap();
            assert!(bytes == expected, "{case}: runner changed the request");
        }
        tested += 1;
    }
    assert_eq!(tested, count);
}

#[tokio::test]
async fn all_23_baselines_match_without_budget_trimming() {
    check_cases("fixtures/baseline-0.2.0", 23, true).await
}
#[tokio::test]
async fn all_30_golden_cases_match_without_budget_trimming() {
    check_cases("golden", 30, false).await
}

#[test]
fn estimates_and_response_usage_calibration() {
    let mut est = TokenEstimator::new(100);
    assert_eq!(
        (est.text(""), est.text("hello"), est.text("学生abcd")),
        (0, 2, 3)
    );
    let img = Part::Image("synthetic".repeat(500));
    assert_eq!(est.part(&img), 100);
    est.calibrate(
        100,
        Usage {
            input_tokens: 200,
            reasoning: 0,
            cache_miss: None,
            cached_tokens: 50,
            output_tokens: 10,
        },
    );
    assert_eq!((est.text("学生abcd"), est.part(&img)), (6, 200));
    est.calibrate(0, Usage::default());
    assert_eq!(est.part(&img), 200);
}

#[test]
fn budget_keeps_one_board_and_evicts_episodes_then_whole_turns() {
    let scene = Scene::default();
    let entries = |id: &str| {
        vec![Entry {
            id: id.into(),
            text: "字".repeat(80),
        }]
    };
    let extras = ExtraBlocks {
        board: entries("a").into_iter().chain(entries("b")).collect(),
        board_dropped: Some(6),
        today: Some("今天是 2026-12-13，星期日（本机时间）".into()),
        turn_hint: Some("仅答所问时段。\n"),
        agenda: Some("当天安排".into()),
        episodes: entries("episode"),
        checkpoint: entries("checkpoint"),
    };
    let history: Vec<_> = (1..=3)
        .map(|seq| AnsweredTurn {
            replay: vec![],
            seq,
            page_id: 0,
            question: "问题".into(),
            answer: "答".into(),
            attachments: vec![],
        })
        .collect();
    let mut selection = select_for_settings(
        &ChatSettings::default(),
        Purpose::Live,
        ModelNeed::default(),
    )
    .unwrap();
    selection.model.context_window = 30_000;
    let mut ctx = Context {
        system: "提示词",
        extras: &extras,
        history: &history,
        scene: &scene,
        question: "学生问题",
        purpose: Purpose::Live,
        max_context: 40_000,
    };
    let est = TokenEstimator::default();
    let all = ctx.assemble(&selection, &est).unwrap();
    assert_eq!(all.ledger.available, 30_000 - 8192);
    let total = all.ledger.total();
    assert_eq!(all.ledger.blocks[1].entries, ["a", "b"]);
    assert_eq!(all.ledger.board_dropped, Some(6));
    let board = Message::System(format!(
        "{BOARD_TITLE}\n{}\n{}",
        "字".repeat(80),
        "字".repeat(80)
    ));
    assert_eq!(all.request.messages[1], board);
    assert_eq!(all.ledger.blocks[1].tokens, est.message(&board));
    let agenda = Message::System("当天安排".into());
    let today = Message::System(extras.today.clone().unwrap());
    assert_eq!(all.request.messages[2], today);
    assert_eq!(all.request.messages[3], agenda);
    assert_eq!(all.ledger.agenda_tokens, Some(est.message(&agenda)));
    assert_eq!(
        total,
        all.request
            .messages
            .iter()
            .map(|m| est.message(m))
            .sum::<u64>()
    );
    let snapshot = all.ledger.snapshot("chat");
    assert_eq!(
        total,
        snapshot["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["tokens"].as_u64().unwrap())
            .sum::<u64>()
    );
    for (short, trimmed, turns) in [
        (1, 1, vec![1, 2, 3]),
        (all.ledger.blocks[2].tokens + 1, 2, vec![2, 3]),
    ] {
        ctx.max_context = (total - short) as u32;
        let out = ctx.assemble(&selection, &est).unwrap();
        assert_eq!(out.ledger.trimmed, trimmed);
        assert_eq!(out.ledger.turns, turns);
        assert!(out.ledger.blocks[2].entries.is_empty());
        assert_eq!(out.ledger.blocks[1].entries, ["a", "b"]);
        assert_eq!(out.request.messages[1], board);
        assert_eq!(out.request.messages[2], today);
        assert_eq!(out.request.messages[3], agenda);
        assert_eq!(out.ledger.blocks[3].entries, ["checkpoint"]);
    }
    // A tool round must count the two board IDs as a single message.
    let mut request = all.request.clone();
    let mut reports = Vec::new();
    let mut accounting = Accounting {
        ledger: all.ledger.clone(),
        previous_len: request.messages.len(),
        estimator: &est,
        reports: &mut reports,
    };
    accounting.ledger.available = total as u32;
    request.messages.push(Message::System("补".into()));
    accounting.prepare(&mut request).unwrap();
    assert_eq!(accounting.ledger.turns, [2, 3]);
    assert_eq!(request.messages[..6], all.request.messages[..6]);
    assert_eq!(
        request.messages[6..request.messages.len() - 1],
        all.request.messages[8..]
    );
    ctx.max_context = 1;
    let out = ctx.assemble(&selection, &est).unwrap();
    assert!(out.ledger.turns.is_empty());
    assert_eq!(out.request.messages[1], board);
    assert_eq!(out.request.messages.first(), all.request.messages.first());
    assert_eq!(out.request.messages.last(), all.request.messages.last());
    assert!(out.ledger.total() > u64::from(out.ledger.available));
}

#[test]
fn both_entries_use_the_remaining_conversation_budget_across_pages() {
    let history: Vec<_> = (1..=16)
        .map(|seq| {
            AnsweredTurn::from_scene(
                seq,
                "问".into(),
                "文".repeat(9000),
                &Scene {
                    page_id: seq,
                    page: Some("old".into()),
                    ..Scene::default()
                },
            )
        })
        .collect();
    for purpose in [Purpose::Live, Purpose::Chat] {
        let selection =
            select_for_settings(&ChatSettings::default(), purpose, ModelNeed::default()).unwrap();
        let out = Context {
            system: "s",
            extras: &ExtraBlocks::default(),
            history: &history,
            scene: &Scene {
                page_id: 90,
                page: Some("now".into()),
                ..Scene::default()
            },
            question: "再讲讲",
            purpose,
            max_context: u32::MAX,
        }
        .assemble(&selection, &TokenEstimator::default())
        .unwrap();
        assert_eq!(out.ledger.available, 256_000);
        assert!(out.ledger.total() <= 256_000);
        assert_eq!(out.ledger.turns, (3..=16).collect::<Vec<_>>());
        assert!(!out.request.body(&out.wire).to_string().contains("old"));
    }
}

#[test]
fn context_parts_include_tool_costs_and_followup_results() {
    let selection = select_for_settings(
        &ChatSettings::default(),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap();
    let est = TokenEstimator::default();
    let mut req = Context {
        system: "sys",
        extras: &Default::default(),
        history: &[],
        scene: &Default::default(),
        question: "hello",
        purpose: Purpose::Chat,
        max_context: 256000,
    }
    .assemble(&selection, &est)
    .unwrap();
    let mut reports = vec![];
    req.request.tools.push(ToolSchema {
        name: "read".into(),
        description: "Read".into(),
        parameters: serde_json::json!({}),
    });
    let mut meter = Accounting {
        previous_len: req.request.messages.len(),
        ledger: req.ledger,
        estimator: &est,
        reports: &mut reports,
    };
    meter.prepare(&mut req.request).unwrap();
    req.request.messages.push(Message::Tool {
        call_id: "call".into(),
        content: "answer".into(),
    });
    meter.prepare(&mut req.request).unwrap();
    assert!(reports[0].tools > 0);
    assert_eq!(reports[1].total() - reports[0].total(), est.text("answer"));
    let data = reports[1].snapshot("c");
    assert_eq!(data["window"], 1_000_000);
    assert_eq!(
        data["used"],
        data["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["tokens"].as_u64().unwrap())
            .sum::<u64>()
    );
}
