#[path = "common/turn.rs"]
mod turn;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use studypal_harness::{
    agent::events::{EventBus, TurnStatus},
    channels::scene::Scene,
    llm::{catalog::*, tokens::TokenEstimator, *},
    registry::{capability::*, executor::Executor, tool::*},
    runtime::{
        router::{route, Target},
        turn::*,
    },
    testing::{measure, FakeProvider, Script},
};

#[test]
fn explicit_entry_then_current_then_conversation_default() {
    let mut first = turn::capability();
    first.entries = &[Entry::Default(Kind::Live)];
    let mut second = turn::capability();
    second.id = "other";
    second.entries = &[
        Entry::Command("/quiz"),
        Entry::Button("study", "quiz"),
        Entry::Default(Kind::Text),
    ];
    let pick =
        |target, current, kind| route([&first, &second], target, current, kind).map(|c| c.id);
    for target in [
        Target::Command("/quiz"),
        Target::Button {
            page: "study",
            label: "quiz",
        },
        Target::Capability("other"),
    ] {
        assert_eq!(
            pick(Some(target), Some(first.id), Kind::Live),
            Some(second.id)
        );
    }
    assert_eq!(pick(None, Some(second.id), Kind::Live), Some(second.id));
    assert_eq!(pick(None, None, Kind::Live), Some(first.id));
    assert_eq!(pick(None, None, Kind::Text), Some(second.id));
    assert_eq!(
        pick(Some(Target::Command("/unknown")), None, Kind::Text),
        None
    );
}

struct Echo(ToolSpec);
#[async_trait]
impl Tool for Echo {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: &ToolContext, _: Value) -> ToolResult {
        ToolResult::ok("ok")
    }
}
#[tokio::test]
async fn only_offer_declared_tools_on_compatible_providers() {
    let cap = CapabilityManifest {
        tools: &["allowed"],
        ..turn::capability()
    };
    let mut exec = Executor::new();
    for name in ["allowed", "other"] {
        exec.register(Arc::new(Echo(ToolSpec::new(
            name,
            "demo",
            json!({"type":"object"}),
            Permission::Read,
        ))))
        .unwrap();
    }
    for enabled in [false, true] {
        let mut sel =
            select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
        sel.tools_with_json = enabled;
        let fake = FakeProvider::with([Script::answer(turn::ANSWER)]);
        let report = turn::runner(
            &fake,
            &sel,
            &exec,
            &EventBus::default(),
            &TokenEstimator::default(),
        )
        .run(&cap, turn::input(&Scene::default()), Default::default())
        .await;
        assert_eq!(report.status, TurnStatus::Completed);
        let body = fake.requests()[0].body(&sel.wire);
        if enabled {
            assert_eq!(body["tools"].as_array().unwrap().len(), 1);
            assert_eq!(body["tools"][0]["function"]["name"], "allowed");
        } else {
            assert!(body.get("tools").is_none() && body.get("tool_choice").is_none());
        }
        assert_eq!(body["response_format"]["type"], "json_object");
    }
}

struct TwoSteps;
#[async_trait]
impl Pipeline for TwoSteps {
    async fn run(&self, steps: &mut TurnSteps<'_>, question: &str) -> Result<(), LlmError> {
        steps.run_loop(question).await?;
        let Some(Message::Assistant {
            content: Some(answer),
            ..
        }) = steps.messages().last()
        else {
            panic!("missing answer")
        };
        let next = format!("Grade {answer}");
        steps.run_loop(&next).await
    }
}

#[tokio::test]
async fn pipeline_runs_two_steps_under_one_turn() {
    let cap = CapabilityManifest {
        run: RunMode::Pipeline(Box::new(TwoSteps)),
        output: OutputMode::Text,
        prompt: Prompt::Fixed("Fixed"),
        ..turn::capability()
    };
    let fake = FakeProvider::with([Script::answer("step one"), Script::answer("step two")]);
    let sel = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let report = turn::runner(
        &fake,
        &sel,
        &Executor::new(),
        &EventBus::default(),
        &TokenEstimator::default(),
    )
    .run(&cap, turn::input(&Scene::default()), Default::default())
    .await;
    assert_eq!(report.status, TurnStatus::Completed);
    assert_eq!((report.ledgers.len(), report.messages.len()), (2, 2));
    let requests = fake.requests();
    assert_eq!(requests[0].messages[0], Message::System("Fixed".into()));
    assert!(requests[1]
        .body(&sel.wire)
        .to_string()
        .contains("Grade step one"));
    assert!(requests[0].response_format.is_none());
}

#[tokio::test]
async fn later_pipeline_steps_cannot_repeat_an_answer_already_shown() {
    let cap = CapabilityManifest {
        run: RunMode::Pipeline(Box::new(TwoSteps)),
        ..turn::capability()
    };
    let fake = FakeProvider::with([
        Script::answer(turn::ANSWER),
        Script::answer("{"),
        Script::answer(turn::ANSWER),
    ]);
    let sel = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let report = turn::runner(
        &fake,
        &sel,
        &Executor::new(),
        &EventBus::default(),
        &TokenEstimator::default(),
    )
    .run(&cap, turn::input(&Scene::default()), Default::default())
    .await;
    assert_eq!(report.status, TurnStatus::Failed);
    assert_eq!(fake.calls(), 2);
}

#[tokio::test]
async fn json_output_checks_the_declared_schema() {
    let schema =
        jsonschema::draft202012::new(&json!({"type":"object","required":["answer"]})).unwrap();
    let cap = CapabilityManifest {
        output: OutputMode::Json(Arc::new(schema)),
        ..turn::capability()
    };
    let sel = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    for (answer, status) in [
        (r#"{"answer":1}"#, TurnStatus::Completed),
        ("{}", TurnStatus::Failed),
        ("?", TurnStatus::Failed),
    ] {
        let fake = FakeProvider::with([Script::answer(answer)]);
        let report = turn::runner(
            &fake,
            &sel,
            &Executor::new(),
            &EventBus::default(),
            &TokenEstimator::default(),
        )
        .run(&cap, turn::input(&Scene::default()), Default::default())
        .await;
        assert_eq!(report.status, status);
        assert_eq!(fake.calls(), 1);
    }
}

#[tokio::test]
async fn measure_turn_runner_overhead() {
    let cap = turn::capability();
    let sel = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let (bus, exec, est, scene) = (
        EventBus::default(),
        Executor::new(),
        TokenEstimator::default(),
        Scene::default(),
    );
    let services = (&cap, &sel, &bus, &exec, &est, &scene);
    let times = measure(
        100,
        || FakeProvider::with([Script::answer(turn::ANSWER)]),
        |fake, _| async move {
            let (cap, sel, bus, exec, est, scene) = services;
            turn::runner(&fake, sel, exec, bus, est)
                .run(cap, turn::input(scene), Default::default())
                .await;
        },
    )
    .await
    .unwrap();
    eprintln!("input to Provider.chat: {times:?}");
}

#[tokio::test]
async fn read_pdf_in_fifteen_batches_then_get_a_scan_as_user_image() {
    use studypal_harness::pdf::{PageSource, ReadPdf};
    struct Fixture;
    #[async_trait]
    impl PageSource for Fixture {
        async fn read(
            &self,
            id: &str,
            pages: &[u32],
            image: bool,
        ) -> Result<Vec<String>, ToolError> {
            assert_eq!(id, "lecture");
            Ok(pages
                .iter()
                .map(|n| {
                    if image {
                        "data:image/jpeg;base64,YQ==".into()
                    } else {
                        format!("lesson {n}")
                    }
                })
                .collect())
        }
    }
    let mut executor = Executor::new();
    executor
        .register(Arc::new(ReadPdf::new(Arc::new(Fixture))))
        .unwrap();
    let ask = |pages: String, mode: &str| {
        Script::call(
            &format!("p{pages}"),
            "read_pdf",
            &json!({"attachment_id":"lecture","pages":pages,"mode":mode}).to_string(),
        )
    };
    let mut scripts: Vec<_> = (0..15)
        .map(|i| ask(format!("{}-{}", i * 20 + 1, i * 20 + 20), "text"))
        .collect();
    scripts.push(ask("57".into(), "image"));
    scripts.push(Script::answer(turn::ANSWER));
    let fake = FakeProvider::with(scripts);
    let selection = select_for_settings(
        &ChatSettings::default(),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap();
    let mut cap = turn::capability();
    cap.tools = &["read_pdf"];
    cap.budget.tools.tool_rounds = 20;
    let report = turn::runner(
        &fake,
        &selection,
        &executor,
        &EventBus::default(),
        &TokenEstimator::default(),
    )
    .run(&cap, turn::input(&Scene::default()), Default::default())
    .await;
    assert_eq!(report.status, TurnStatus::Completed);
    assert_eq!(report.ledgers.len(), 17);
    let requests = fake.requests();
    let last = requests.last().unwrap().body(&selection.wire);
    let messages = last["messages"].as_array().unwrap();
    assert_eq!(messages.last().unwrap()["role"], "user");
    assert_eq!(messages.last().unwrap()["content"][1]["type"], "image_url");
    assert_eq!(messages[messages.len() - 2]["role"], "tool");
    assert!(messages.iter().any(|v| v["content"]
        .as_str()
        .is_some_and(|s| s.contains("lesson 300"))));
    assert!(messages.iter().any(|v| v["content"]
        .as_str()
        .is_some_and(|s| s.contains("lesson 57"))));
}

#[tokio::test]
async fn pdf_error_followup_distinguishes_missing_file_from_invalid_page() {
    use studypal_harness::pdf::{PageSource, ReadPdf};
    struct Lecture;
    #[async_trait]
    impl PageSource for Lecture {
        async fn read(&self, id: &str, pages: &[u32], _: bool) -> Result<Vec<String>, ToolError> {
            if id != "lecture" {
                return Err(ToolError::FileMissing);
            }
            Err(ToolError::PageOutOfRange {
                page: pages[0],
                total: 120,
            })
        }
    }

    let mut executor = Executor::new();
    executor
        .register(Arc::new(ReadPdf::new(Arc::new(Lecture))))
        .unwrap();
    let calls = Script::new()
        .tool_call(
            0,
            "bad-page",
            "read_pdf",
            &[r#"{"attachment_id":"lecture","pages":"300","mode":"text"}"#],
        )
        .tool_call(
            1,
            "missing",
            "read_pdf",
            &[r#"{"attachment_id":"gone","pages":"1","mode":"image"}"#],
        )
        .done(FinishReason::ToolCalls);
    let fake = FakeProvider::with([calls, Script::answer(turn::ANSWER)]);
    let cap = CapabilityManifest {
        tools: &["read_pdf"],
        ..turn::capability()
    };
    let selection =
        select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let report = turn::runner(
        &fake,
        &selection,
        &executor,
        &EventBus::default(),
        &TokenEstimator::default(),
    )
    .run(&cap, turn::input(&Scene::default()), Default::default())
    .await;
    assert_eq!(report.status, TurnStatus::Completed);
    let requests = fake.requests();
    assert_eq!(requests.len(), 2);
    let body = requests[1].body(&selection.wire);
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(
        messages[messages.len() - 2]["content"],
        "工具出错（not_found）：这份 PDF 共 120 页，没有第 300 页。"
    );
    assert_eq!(
        messages.last().unwrap()["content"],
        "工具出错（not_found）：找不到这个附件，请重新添加。"
    );

    // The standard golden set covers first requests only.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/llm/read-pdf-errors.request.json");
    let actual = serde_json::to_vec(&body).unwrap();
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        std::fs::write(&fixture, &actual).unwrap();
    }
    assert_eq!(std::fs::read(fixture).unwrap(), actual);
}

#[tokio::test]
async fn context_error_retries_once_with_half_the_input() {
    use studypal_harness::agent::context::AnsweredTurn;
    let cap = turn::capability();
    let model = select_for_settings(&ChatSettings::default(), Purpose::Chat, cap.model).unwrap();
    let scene = Scene::default();
    let history: Vec<_> = (1..=40)
        .map(|seq| AnsweredTurn::from_scene(seq, "why".repeat(1500), "answer".repeat(100), &scene))
        .collect();
    for success in [true, false] {
        let fail = || Script::refuse(ErrorCode::ContextTooLong, "too long");
        let fake = FakeProvider::with([
            fail(),
            if success {
                Script::answer(turn::ANSWER)
            } else {
                fail()
            },
        ]);
        let report = turn::runner(
            &fake,
            &model,
            &Executor::new(),
            &EventBus::default(),
            &TokenEstimator::default(),
        )
        .run(
            &cap,
            TurnInput {
                history: &history,
                ..turn::input(&scene)
            },
            Default::default(),
        )
        .await;
        assert_eq!(report.status == TurnStatus::Completed, success);
        assert_eq!(fake.requests().len(), 2);
        assert!(report.ledgers[1].total() * 2 <= report.ledgers[0].total());
    }
}
