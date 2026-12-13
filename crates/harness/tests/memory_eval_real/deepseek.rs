//! Opt-in DeepSeek evaluation of the real memory writer and the bound tutor.
//! Point STUDYPAL_E5_FIXTURE at the pinned model directory and STUDYPAL_MEMORY_RESULTS
//! at a new JSONL file outside the checkout. Run with DEEPSEEK_API_KEY in the environment:
//! cargo test --locked -p studypal memory_eval_deepseek -- --ignored --nocapture
//! python crates/harness/tests/memory_eval_real/score_live.py path/to/results.jsonl
#[path = "coexist.rs"]
mod coexist;
#[path = "confirmation.rs"]
mod confirmation;
#[path = "decisions.rs"]
mod decisions;
#[path = "pairs.rs"]
mod pairs;
use crate::{
    conversations::{turn::Active, Database},
    options::Options,
    tutor_turn::{self, TutorTurn},
};
use anyhow::{ensure, Context, Result};
use futures_util::{stream, TryStreamExt};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use studypal_harness::{
    agent::events::TurnStatus,
    llm::{catalog::Selection, ByokConfig, ByokProvider, Provider},
    modules::memory::write::{Source, Writer},
    registry::capability::Kind,
    store::new_id,
};
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
struct Turn {
    id: String,
    week: usize,
    project: String,
    user: String,
    #[serde(default)]
    explicit: bool,
}

fn cases() -> Vec<Turn> {
    serde_json::from_str(include_str!("turns.json")).unwrap()
}

fn settings() -> Options {
    Options {
        wake_words: vec!["小派".into()],
        ..Default::default()
    }
}

// Never inherit the running app's profile, chat settings, or credential store.
async fn isolated() -> Result<(tempfile::TempDir, Active)> {
    let (dir, _, active) = isolated_db().await?;
    Ok((dir, active))
}

async fn isolated_db() -> Result<(tempfile::TempDir, Database, Active)> {
    ensure!(
        crate::test_mode::data_dir().is_none(),
        "unset STUDYPAL_TEST_DATA_DIR"
    );
    let dir = tempfile::tempdir()?;
    let db = Database::open(Ok(dir.path().to_owned()));
    let active = db
        .bind(&new_id(), new_id())
        .await
        .map_err(anyhow::Error::msg)?;
    Ok((dir, db, active))
}

async fn seed(active: &Active, project: &str, turns: &[Source]) -> Result<()> {
    let chat = active.chat.clone();
    let project = project.to_owned();
    let ids: Vec<_> = turns.iter().map(|t| t.id.clone()).collect();
    active
        .store
        .write(move |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO projects(id,name,created_at,updated_at)
                    VALUES(?1,?1,0,0)",
                [&project],
            )?;
            tx.execute(
                "INSERT INTO conversations(id,client_id,project_id,kind,created_at,updated_at)
                    VALUES(?1,?1,?2,'text',0,0)",
                params![chat, project],
            )?;
            for (seq, id) in ids.iter().enumerate() {
                tx.execute(
                    "INSERT INTO turns(id,conversation_id,seq,started_at,finished_at,status)
                        VALUES(?1,?2,?3,0,1,'ok')",
                    params![id, chat, seq as i64 + 1],
                )?;
            }
            Ok(())
        })
        .await?;
    Ok(())
}

// Persist only the synthetic text and evidence needed to audit matching and updates.
fn items(active: &Active) -> Result<Vec<Value>> {
    Ok(active.store.read(|c| {
        let mut stmt =
            c.prepare("SELECT id,text,sources,status,superseded_by FROM memory_items ORDER BY id")?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id":row.get::<_,String>(0)?, "text":row.get::<_,String>(1)?,
                "sources":serde_json::from_str::<Vec<String>>(&row.get::<_,String>(2)?).unwrap(),
                "status":row.get::<_,String>(3)?, "successor":row.get::<_,Option<String>>(4)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?)
}

// A fresh DB per turn prevents earlier successes or deferred extraction from masking
// an omitted/denied call. The test entry point runs the actual app without its scheduler.
async fn explicit(provider: &dyn Provider, selection: &Selection, t: &Turn) -> Result<Value> {
    let (_dir, active) = isolated().await?;
    seed(&active, &t.project, &[]).await?;
    let trace = pairs::Trace::new(provider);
    let mut reply = explicit_in(&trace, selection, t, &active).await?;
    reply["trace"] = json!(trace.take());
    Ok(reply)
}

async fn explicit_in(
    provider: &dyn Provider,
    selection: &Selection,
    t: &Turn,
    active: &Active,
) -> Result<Value> {
    explicit_recorded_in(provider, selection, t, active, None).await
}

async fn explicit_recorded_in(
    provider: &dyn Provider,
    selection: &Selection,
    t: &Turn,
    active: &Active,
    recorder: Option<Arc<studypal_harness::agent::devlog::Recorder>>,
) -> Result<Value> {
    let options = Options {
        turn: Some(active.clone()),
        ..settings()
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let output = events.clone();
    let start = Instant::now();
    let result = tutor_turn::run(
        provider,
        selection,
        TutorTurn {
            options: &options,
            conversation: &active.chat,
            question: &t.user,
            scene: &Default::default(),
            history: &[],
            kind: Kind::Text,
            voice: None,
            started: start,
            offset_ms: 0,
        },
        Arc::new(move |event, data| {
            let row = match event {
                "tool_started" if data["name"] == "remember" => json!({"call":data["call_id"]}),
                "tool_finished" => json!({"end":data["call_id"],"ok":data["ok"],
                                        "item":data["card"]["data"]["id"],"failure":data["error"]["code"]}),
                "answer" => json!({"text":data["text"],"ms":data["ms"]}),
                "error" => json!({"error":data["code"]}),
                _ => return,
            };
            output.lock().unwrap().push(row);
        }),
        recorder,
        &CancellationToken::new(),
    )
    .await;
    Ok(
        json!({"turn":t.id, "completed":result.is_ok_and(|r|r.status==TurnStatus::Completed),
              "events":*events.lock().unwrap(), "items":items(active)?, "elapsed_ms":start.elapsed().as_millis()}),
    )
}

struct Evaluation {
    provider: ByokProvider,
    selection: Selection,
    cases: Vec<Turn>,
    log: Mutex<File>,
    key: String,
}

impl Evaluation {
    fn record(&self, round: usize, suite: &str, mut row: Value) -> Result<()> {
        row["round"] = json!(round);
        row["suite"] = json!(suite);
        row["model"] = json!(self.selection.model.id);
        let line = serde_json::to_string(&row)?;
        ensure!(!line.contains(&self.key), "unexpected credential in output");
        writeln!(self.log.lock().unwrap(), "{line}")?;
        Ok(())
    }

    async fn trial(&self, round: usize) -> Result<()> {
        let standard = self
            .cases
            .iter()
            .find(|t| t.user == "请记住：我的目标是期末数学考到 120 分以上")
            .context("standard request missing")?;
        // Ten independent repeats in addition to three passes of the diverse examples.
        for _ in 0..if round == 1 { 4 } else { 3 } {
            self.record(
                round,
                "standard",
                explicit(&self.provider, &self.selection, standard).await?,
            )?;
        }
        for t in self.cases.iter().filter(|t| t.explicit) {
            self.record(
                round,
                "explicit",
                explicit(&self.provider, &self.selection, t).await?,
            )?;
        }

        // Same learner across projects and weeks. As in jobs::pending, the writer
        // receives only the student's words and source IDs, never labels or replies.
        let (_dir, mut active) = isolated().await?;
        for week in 1..=4 {
            for project in ["math", "english", "physics"] {
                let src: Vec<_> = self
                    .cases
                    .iter()
                    .filter(|t| t.week == week && t.project == project)
                    .map(|t| Source {
                        id: t.id.clone(),
                        text: t.user.clone(),
                    })
                    .collect();
                ensure!((1..=20).contains(&src.len()), "invalid extraction batch");
                active.chat = new_id();
                seed(&active, project, &src).await?;
                let trace = pairs::Trace::new(&self.provider);
                let writer = Writer {
                    provider: &trace,
                    model: &self.selection.model.id,
                    store: &active.store,
                    index: &active.vectors,
                    project,
                    encoder: super::current(),
                    cancel: &CancellationToken::new(),
                    accounting: None,
                };
                let result = writer.extract(&src).await;
                self.record(
                    round,
                    "extract",
                    json!({
                        "week":week, "project":project, "applied":result.ok(), "trace":trace.take(),
                        "items":items(&active)?,
                    }),
                )?;
                println!("trial {round} week {week} {project} recorded");
            }
        }
        Ok(())
    }
}

#[tokio::test]
#[ignore = "real DeepSeek requests, requires DEEPSEEK_API_KEY and the pinned int8 model"]
async fn memory_eval_deepseek() -> Result<()> {
    let evaluation = live_evaluation("STUDYPAL_MEMORY_RESULTS")?;
    // At most three simultaneous requests. Within a trial every change is sequential.
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, |n| evaluation.trial(n))
        .await
}

fn fixed_day() -> i64 {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
    studypal_harness::modules::memory::retrieval::midnight(day).unwrap()
}

#[tokio::test]
async fn explicit_probe_confirms_database_write() -> Result<()> {
    use studypal_harness::testing::{FakeProvider, Script};
    let provider = FakeProvider::with([
        Script::call(
            "save",
            "remember",
            r#"{"text":"我的目标是期末数学考到 120 分以上"}"#,
        ),
        Script::answer(r#"{"sentences":[{"display":"已记住。","speech":"已记住。"}]}"#),
    ]);
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let sample = cases()
        .into_iter()
        .find(|t| t.user == "请记住：我的目标是期末数学考到 120 分以上")
        .unwrap();
    let row = crate::conversations::recall::TEST_NOW
        .scope(fixed_day(), explicit(&provider, &selection, &sample))
        .await?;
    let request = provider.requests()[0].body(&selection.wire);
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/harness/tests/memory_eval_real/remember.request.json");
    let encoded = serde_json::to_string(&request)?;
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        std::fs::write(&fixture, &encoded)?;
    }
    assert_eq!(encoded, std::fs::read_to_string(fixture)?);
    assert_eq!(row["completed"], true);
    assert_eq!(row["events"][0]["call"], "save");
    assert_eq!(row["events"][1]["ok"], true);
    assert_eq!(row["events"][1]["item"], row["items"][0]["id"]);
    assert_eq!(row["items"][0]["text"], "我的目标是期末数学考到 120 分以上");
    Ok(())
}

// Offline export for a paired latency run. Keep the unbound golden fixtures intact.
// Set STUDYPAL_MEMORY_GOLDEN to a new directory outside the checkout and run
// cargo test --locked -p studypal export_memory_golden -- --ignored
#[tokio::test]
#[ignore = "writes the 30 bound requests to STUDYPAL_MEMORY_GOLDEN"]
async fn export_memory_golden() -> Result<()> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use studypal_harness::{
        agent::context::AnsweredTurn,
        testing::{FakeProvider, Script},
    };
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    let cases = repo.join("tests/golden");
    let out = PathBuf::from(std::env::var("STUDYPAL_MEMORY_GOLDEN")?);
    ensure!(
        out.is_absolute()
            && !out
                .parent()
                .context("output path")?
                .canonicalize()?
                .starts_with(&repo),
        "choose a new evidence directory outside this checkout"
    );
    std::fs::create_dir(&out)?;
    let mut count = 0;
    let images = std::fs::read_dir(cases.join("images"))?
        .map(|entry| -> Result<_> {
            let path = entry?.path();
            let name = path.file_name().unwrap().to_string_lossy();
            Ok((
                format!("\"images/{name}\""),
                format!(
                    "\"data:image/jpeg;base64,{}\"",
                    STANDARD.encode(std::fs::read(&path)?)
                ),
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    for entry in std::fs::read_dir(&cases)? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .unwrap()
            .to_str()
            .and_then(|s| s.strip_suffix(".input.json"))
        else {
            continue;
        };
        let mut raw = std::fs::read_to_string(&path)?;
        for (file, url) in &images {
            raw = raw.replace(file, url);
        }
        let input: Value = serde_json::from_str(&raw)?;
        let mut options: Options = serde_json::from_value(input["options"].clone())?;
        let mut history = match input.get("history") {
            Some(rows) => tutor_turn::previous_turns(&serde_json::from_value::<
                Vec<crate::cloud::Previous>,
            >(rows.clone())?),
            None => vec![],
        };
        for event in input["events"].as_array().into_iter().flatten() {
            history.push(AnsweredTurn::from_scene(
                history.len() as u64 + 1,
                event["question"].as_str().unwrap().to_owned(),
                event["answer"].as_str().unwrap().to_owned(),
                &serde_json::from_value(event["scene"].clone())?,
            ));
        }
        let (_dir, mut active) = isolated().await?;
        seed(&active, "golden", &[]).await?;
        // The static PDF question already contains the public one-page description.
        active.has_pdf = name == "text-math-pdf-pages";
        options.turn = Some(active.clone());
        let selection = tutor_turn::selection(&options).map_err(anyhow::Error::msg)?;
        let fake = FakeProvider::with([Script::answer(
            r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#,
        )]);
        tutor_turn::run(
            &fake,
            &selection,
            TutorTurn {
                options: &options,
                kind: if input["mode"] == "live" {
                    Kind::Live
                } else {
                    Kind::Text
                },
                conversation: &active.chat,
                question: input["question"].as_str().unwrap(),
                scene: &serde_json::from_value(input["scene"].clone())?,
                history: &history,
                voice: None,
                started: Instant::now(),
                offset_ms: 0,
            },
            Arc::new(|_, _| {}),
            None,
            &CancellationToken::new(),
        )
        .await
        .map_err(anyhow::Error::msg)?;
        let requests = fake.requests();
        ensure!(requests.len() == 1, "unexpected request count");
        let body = requests[0].body(&selection.wire);
        ensure!(
            body["tools"]
                .as_array()
                .is_some_and(|list| list.iter().any(|t| t["function"]["name"] == "remember")),
            "missing memory tool"
        );
        std::fs::write(
            out.join(format!("{name}.request.json")),
            serde_json::to_vec(&body)?,
        )?;
        count += 1;
    }
    ensure!(count == 30, "expected 30 golden questions");
    Ok(())
}

fn live_evaluation(output: &str) -> Result<Evaluation> {
    let key = std::env::var("DEEPSEEK_API_KEY")?.trim().to_owned();
    ensure!(!key.is_empty(), "empty key");
    let path = PathBuf::from(std::env::var(output)?);
    ensure!(
        path.is_absolute()
            && !path
                .parent()
                .context("file path")?
                .canonicalize()?
                .starts_with(PathBuf::from(env!("CARGO_MANIFEST_DIR")).canonicalize()?),
        "choose a new evidence file outside this checkout"
    );
    let dir = PathBuf::from(std::env::var("STUDYPAL_E5_FIXTURE")?);
    for (remote, size, hash) in super::FILES {
        ensure!(
            super::verified(&dir.join(remote.rsplit('/').next().unwrap()), size, hash)?,
            "expected pinned multilingual-e5-small int8"
        );
    }
    ensure!(
        super::MODEL
            .set(Arc::new(super::LocalModel::open(&dir)?))
            .is_ok(),
        "run this evaluation in its own process"
    );
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    ensure!(selection.tools_with_json, "memory tools unavailable");
    Ok(Evaluation {
        provider: ByokProvider::new(ByokConfig::new("", key.as_str(), selection.wire))?,
        selection,
        cases: cases(),
        log: Mutex::new(File::create_new(path)?),
        key,
    })
}

// Reproduce a deletion from the board, then ask the real tutor to remember
// something in a new turn. Each case starts from a different temporary database.
#[tokio::test]
#[ignore = "real DeepSeek requests, set STUDYPAL_DELETE_RESULTS to a new external JSONL path"]
async fn remember_after_delete_deepseek() -> Result<()> {
    use studypal_harness::{
        embedding::Input,
        modules::memory::{
            vectors::{cosine, decode},
            write::key,
        },
        testing::{FakeProvider, Script},
    };
    const OLD: &str = "物理考到 95 分";
    let evaluation = live_evaluation("STUDYPAL_DELETE_RESULTS")?;
    let model = super::current().context("missing E5 model")?;
    for (index, (group, text)) in [
        ("unrelated", "我晚上八点以后不学习"),
        ("unrelated", "英语单词本是蓝色封面"),
        ("unrelated", "我每周六上午复习 2 小时导数。"),
        ("unrelated", "我喜欢先画图再看公式"),
        ("related", "物理考到 100 分"),
        ("related", "物理考到 98 分"),
        ("related", "化学考到 95 分"),
        ("related", "数学考到 95 分"),
        ("same", OLD),
        ("same", OLD),
        ("same", OLD),
        ("same", OLD),
    ]
    .into_iter()
    .enumerate()
    {
        let (_dir, db, mut active) = isolated_db().await?;
        seed(&active, "physics", &[]).await?;
        let mut t = Turn {
            id: format!("delete-{}", index + 1),
            week: 1,
            project: "physics".into(),
            user: format!("请记住：{OLD}"),
            explicit: true,
        };
        let setup = FakeProvider::with([
            Script::call("seed", "remember", r#"{"text":"物理考到 95 分"}"#),
            Script::answer(r#"{"sentences":[{"display":"已记住。","speech":"已记住。"}]}"#),
        ]);
        let seed_row = explicit_in(&setup, &evaluation.selection, &t, &active).await?;
        ensure!(seed_row["items"][0]["text"] == OLD, "seed did not save");
        let id = seed_row["items"][0]["id"].as_str().context("no seed ID")?;
        crate::conversations::board::delete_for_probe(&db, id.to_owned())
            .await
            .map_err(anyhow::Error::msg)?;
        let deleted = active.store.read(|c| {
            Ok(c.query_row(
                "SELECT embedding FROM memory_items WHERE id=? AND status='deleted'",
                [id],
                |row| row.get::<_, Vec<u8>>(0),
            )?)
        })?;
        let old_vector = decode(&deleted).context("missing deleted vector")?;
        let similarity = cosine(&old_vector, &model.encode(Input::Passage, text)?);
        active.anchor = new_id();
        t.user = format!("请记住：{text}");
        let mut row = explicit_in(&evaluation.provider, &evaluation.selection, &t, &active).await?;
        let events = row["events"].as_array().context("events")?;
        let first = events.iter().find_map(|e| e["call"].as_str());
        let mut saved = row["items"]
            .as_array()
            .context("items")?
            .iter()
            .filter(|r| r["status"] == "active" || r["status"] == "pinned");
        let item = saved.next();
        let first_saved = first.is_some_and(|call| {
            events.iter().any(|e| {
                e["end"] == call && e["ok"] == true && item.is_some_and(|r| r["id"] == e["item"])
            })
        });
        let exact = item.is_some_and(|r| r["text"].as_str().is_some_and(|s| key(s) == key(text)))
            && saved.next().is_none();
        row["audit"] = json!({
            "group":group,"expected":text,"cosine":similarity,
            "called":first.is_some(),"first_saved":first_saved,"exact_single":exact
        });
        evaluation.record(index + 1, "after_delete", row)?;
    }
    Ok(())
}

#[tokio::test]
async fn remember_repeat_request_reports_existing_id() -> Result<()> {
    use studypal_harness::testing::{FakeProvider, Script};
    let provider = FakeProvider::with([
        Script::call(
            "save",
            "remember",
            r#"{"text":"请记住：我的目标是期末数学考到 120 分以上"}"#,
        ),
        Script::call(
            "confirm",
            "remember",
            r#"{"text":"我的目标是期末数学考到120分以上"}"#,
        ),
        Script::answer(r#"{"sentences":[{"display":"等于四。","speech":"等于四。"}]}"#),
    ]);
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let mut sample = cases()
        .into_iter()
        .find(|t| t.user == "请记住：我的目标是期末数学考到 120 分以上")
        .unwrap();
    // A standalone save now finishes locally. A mixed turn still requires
    // a follow-up and may receive another call for the same fact.
    sample.user.push_str("。另外，二加二等于多少？");
    let row = crate::conversations::recall::TEST_NOW
        .scope(fixed_day(), explicit(&provider, &selection, &sample))
        .await?;
    assert_eq!(row["completed"], true);
    assert_eq!(row["items"].as_array().unwrap().len(), 1);
    let id = row["items"][0]["id"].as_str().unwrap();
    let events = row["events"].as_array().unwrap();
    assert_eq!(events.len(), 6);
    assert_eq!(
        events[2]["text"],
        "已保存「我的目标是期末数学考到 120 分以上」。"
    );
    // A second exact call on the same source gets the original id. It
    // cannot produce a second receipt or silence the remaining answer.
    assert_eq!(events[4]["item"], id);
    assert_eq!(row["items"][0]["sources"].as_array().unwrap().len(), 1);
    assert!(events[5]["text"].as_str().unwrap().contains("等于四"));
    let requests = provider.requests();
    assert_eq!(requests.len(), 3);
    let body = requests[2].body(&selection.wire);
    assert_eq!(
        body["messages"].as_array().unwrap().last().unwrap()["content"],
        format!("本轮已确认该记录，请勿重复确认，只回答剩余问题。编号：{id}")
    );
    let encoded = serde_json::to_string(&body)?.replace(id, "synthetic-memory-id");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/harness/tests/memory_eval_real/remember-repeat.request.json");
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        std::fs::write(&fixture, &encoded)?;
    }
    assert_eq!(encoded, std::fs::read_to_string(fixture)?);
    Ok(())
}
