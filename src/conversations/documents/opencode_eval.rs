//! Every OpenCode Go model through the app's own path: the settings, a conversation in a
//! database, the tools and the live service. Run it after the model list changes.
//!
//! It spends the subscription's quota: about 20 requests for each model, and some models
//! have a small one. So `STUDYPAL_GO_MODELS` must name the models (comma-separated), or
//! say `all`. `OPENCODE_GO_KEY` is read from the environment and never printed.
use super::attachment_eval::{cases, probe};
use crate::{
    cloud::{Attachment, Cloud, Scene},
    conversations::{turn::Settings, Database},
    options::{Endpoint, Options, Services},
    tutor_turn::{self, Notify, TextQuestion},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use studypal_harness::agent::{compact::summarize, context::AnsweredTurn, events::TurnStatus};
use studypal_harness::llm::{opencode, Effort, InputKind};
use studypal_harness::store::new_id;
use tokio_util::sync::CancellationToken;

fn homework() -> Attachment {
    let page = include_bytes!("../../../tests/golden/images/linear-page.jpg");
    Attachment {
        name: "作业.jpg".into(),
        images: vec![format!("data:image/jpeg;base64,{}", STANDARD.encode(page))],
        ..Default::default()
    }
}

struct Chat {
    db: Database,
    id: String,
    cloud: Cloud,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: Result<TurnStatus, String>,
    text: String,
    tools: Vec<String>,
    thought: bool,
    used: u64,
    ms: u128,
}

impl Chat {
    async fn new(model: &str, key: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(Ok(dir.path().to_owned()));
        let id = new_id();
        let chat = id.clone();
        let data = db.db().await.unwrap();
        data.store
            .write(move |tx| {
                tx.execute_batch(
                    "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','课堂',0,0);",
                )?;
                tx.execute(
                    "INSERT INTO conversations(id,client_id,project_id,kind,created_at,updated_at)
                     VALUES(?1,?1,'p','text',2,2)",
                    [chat],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let cloud = Cloud::new(Options {
            apis: Services {
                chat: Endpoint {
                    url: opencode::BASE_URL.into(),
                    model: model.into(),
                    key: key.into(),
                    ..Default::default()
                },
                ..Default::default()
            },
            wake_words: vec!["小派".into()],
            ..Default::default()
        })
        .unwrap();
        Self {
            db,
            id,
            cloud,
            _dir: dir,
        }
    }

    async fn ask(&mut self, question: &str, scene: Scene, effort: Option<Effort>) -> Reply {
        let mut active = self.db.bind(&self.id, new_id()).await.unwrap();
        active.settings = Settings {
            model: String::new(),
            effort,
        };
        self.cloud.bind(active);
        let history = self.db.history(&self.id).await.unwrap();
        let events = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let log = events.clone();
        let notify: Notify =
            Arc::new(move |kind: &str, data: Value| log.lock().unwrap().push((kind.into(), data)));
        let started = Instant::now();
        let status = tutor_turn::answer_text(
            &self.cloud,
            TextQuestion {
                question,
                scene: &scene,
                history: &history,
                conversation: &self.id,
                speak: false,
            },
            notify,
            None,
            &CancellationToken::new(),
        )
        .await;
        let ms = started.elapsed().as_millis();
        let events = events.lock().unwrap();
        let of = |kind: &'static str| events.iter().filter(move |e| e.0 == kind).map(|e| &e.1);
        let finished: Vec<_> = of("tool_finished").collect();
        Reply {
            status,
            text: of("answer").filter_map(|d| d["text"].as_str()).collect(),
            tools: of("tool_started")
                .map(|d| {
                    let ok = finished
                        .iter()
                        .any(|f| f["call_id"] == d["call_id"] && f["ok"] == true);
                    let name = d["name"].as_str().unwrap_or("?");
                    format!("{name}{}", if ok { "" } else { "!" })
                })
                .collect(),
            thought: of("reasoning").next().is_some(),
            used: of("usage").filter_map(|d| d["output"].as_u64()).sum(),
            ms,
        }
    }
}

/// The save went through, perhaps after a corrected call.
fn saved(r: &Reply) -> bool {
    r.tools.iter().any(|t| t == "remember")
}

struct Report {
    model: String,
    lines: Vec<String>,
    failed: usize,
}

impl Report {
    fn add(&mut self, name: &str, ok: bool, detail: String) {
        self.failed += usize::from(!ok);
        let mark = if ok { "ok  " } else { "FAIL" };
        self.lines.push(format!("  {mark} {name}: {detail}"));
    }

    fn reply(&mut self, name: &str, r: &Reply, ok: bool) {
        let text: String = r.text.chars().take(60).collect();
        self.add(
            name,
            r.status == Ok(TurnStatus::Completed) && r.used > 0 && ok,
            format!(
                "{} ms, {} tokens, thought={}, tools={:?}, {:?} {:?}",
                r.ms, r.used, r.thought, r.tools, r.status, text
            ),
        );
    }
}

async fn check(model: opencode::Model, key: &str) -> Report {
    let mut report = Report {
        model: model.id.clone(),
        lines: vec![],
        failed: 0,
    };
    let mut chat = Chat::new(&model.id, key).await;
    let none = Scene::default;

    for _ in 0..2 {
        let r = chat
            .ask("2x+3=11，x 等于几？直接说答案。", none(), None)
            .await;
        let ok = r.text.contains('4') && r.tools.is_empty() && !r.thought;
        report.reply("plain", &r, ok);
    }
    let r = chat
        .ask("小派，请记住我周五有数学考试。", none(), None)
        .await;
    report.reply("remember", &r, saved(&r));
    let r = chat
        .ask(
            "小派，请记住我喜欢用图解。另外 5 的平方是多少？",
            none(),
            None,
        )
        .await;
    let ok = saved(&r) && r.text.contains("25");
    report.reply("remember and answer", &r, ok);
    let r = chat
        .ask("我刚才让你记住的考试是什么时候？", none(), None)
        .await;
    report.reply("follow-up", &r, r.text.contains("周五"));

    let selection = tutor_turn::selection(chat.cloud.options()).unwrap();
    let sees = selection.model.input.contains(&InputKind::Image);
    let scene = Scene {
        attachments: vec![homework()],
        ..Default::default()
    };
    let r = chat.ask("图里第 1 题的方程是什么？", scene, None).await;
    report.reply("picture", &r, !sees || r.text.contains("15"));

    for effort in selection.efforts {
        let r = chat
            .ask(
                "鸡兔同笼，头 35 个，脚 94 只，兔有几只？",
                none(),
                Some(*effort),
            )
            .await;
        report.reply(&format!("{effort:?}"), &r, true);
    }
    let r = chat
        .ask("小派，请记住我下周三交作文。", none(), Some(Effort::High))
        .await;
    report.reply("remember while thinking", &r, saved(&r));

    let provider = chat.cloud.chat_provider(selection.wire).unwrap();
    for case in [&cases()[0], &cases()[6]] {
        let row = probe(&provider, &selection, case, true, case.page == 1)
            .await
            .unwrap();
        let ok = row["completed"] == true
            && row["read"] == true
            && row["answer"]
                .as_str()
                .is_some_and(|a| a.contains(&case.expected));
        let answer: String = row["answer"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(60)
            .collect();
        report.add(
            &format!("pdf page {}", case.page),
            ok,
            format!(
                "{} ms, read={}, {answer:?}{}",
                row["ms"],
                row["read"],
                if ok {
                    String::new()
                } else {
                    format!(" {}", row["events"])
                }
            ),
        );
    }

    let turns = [AnsweredTurn {
        seq: 1,
        replay: vec![],
        page_id: 0,
        question: "2x+3=11 怎么解？".into(),
        answer: "先移项得 2x=8，再两边除以 2，得到 x=4。".into(),
        attachments: vec![],
    }];
    let started = Instant::now();
    let made = summarize(&provider, &model.id, "", &turns, &CancellationToken::new()).await;
    report.add(
        "summary",
        made.result.is_ok() && made.receipt.is_some(),
        format!(
            "{} ms, {:?}",
            started.elapsed().as_millis(),
            made.result.map(|s| s.chars().take(60).collect::<String>())
        ),
    );
    report
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "Real OpenCode Go requests on synthetic data. Set OPENCODE_GO_KEY."]
async fn every_opencode_go_model_works_in_the_app() {
    assert!(crate::test_mode::data_dir().is_none());
    let key = std::env::var("OPENCODE_GO_KEY").unwrap().trim().to_owned();
    crate::models::opencode_models(opencode::BASE_URL.into(), true)
        .await
        .unwrap();
    let only = std::env::var("STUDYPAL_GO_MODELS").expect("name the models to check");
    let wanted: Vec<_> = only.split(',').filter(|s| !s.is_empty()).collect();
    let models: Vec<_> = opencode::models()
        .iter()
        .filter(|m| !m.training && (only == "all" || wanted.contains(&m.id.as_str())))
        .cloned()
        .collect();
    assert!(!models.is_empty());
    let reports: Vec<Report> = stream::iter(models)
        .map(|m| {
            let key = key.clone();
            async move {
                let report = check(m, &key).await;
                let text = format!("{}\n{}", report.model, report.lines.join("\n"));
                println!("{}", text.replace(&key, "***"));
                report
            }
        })
        .buffer_unordered(6)
        .collect()
        .await;
    let failed: Vec<_> = reports
        .iter()
        .filter(|r| r.failed > 0)
        .map(|r| json!([r.model, r.failed]))
        .collect();
    println!("{} models, with failures: {failed:?}", reports.len());
    assert!(failed.is_empty());
}
