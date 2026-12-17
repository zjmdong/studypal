//! Same-project follow-up with stale historical answers, an isolated database and
//! freshly generated PDFs. The model sees only the new filename until it calls read_pdf.
use super::{file_path, marker, StagedPdf};
use crate::{
    conversations::{turn::Active, Database},
    options::Options,
    tutor_turn::{self, TutorTurn},
};
use anyhow::{ensure, Context, Result};
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::Write as _,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use studypal_harness::{
    agent::events::TurnStatus,
    channels::scene::{Attachment, Scene},
    llm::{catalog::Selection, ByokConfig, ByokProvider, Provider},
    modules::memory::fts,
    pdf,
    registry::capability::Kind,
    store::new_id,
};
use tokio_util::sync::CancellationToken;

const CURRENT: &str = "aaaa0000-aaaa-4000-8000-aaaaaaaaaaaa";

// A simple text layer plus real page streams, so image mode is possible as well.
fn document(target: usize, line: &str) -> Vec<u8> {
    let count = if target == 1 { 1 } else { 60 };
    let kids = (0..count)
        .map(|i| format!("{} 0 R ", 4 + 2 * i))
        .collect::<String>();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for page in 1..=count {
        let id = objects.len() + 2;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {id} 0 R >>"));
        let content = if target == page { line } else { "Class notes" };
        let data = format!("BT /F1 16 Tf 48 730 Td ({content}) Tj ET");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        ));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj\n{obj}\nendobj", i + 1).unwrap();
    }
    let xref = out.len();
    let size = objects.len() + 1;
    writeln!(out, "xref\n0 {size}\n0000000000 65535 f ").unwrap();
    for pos in offsets {
        writeln!(out, "{pos:010} 00000 n ").unwrap();
    }
    writeln!(
        out,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    out.into_bytes()
}

pub(super) struct Case {
    pub(super) page: usize,
    question: &'static str,
    old: &'static str,
    stale: &'static str,
    new: String,
    file: &'static str,
    pub(super) expected: String,
}

pub(super) fn cases() -> Vec<Case> {
    let mut cases: Vec<_> = [8426, 3952, 6143, 9085, 5271, 2368]
        .into_iter()
        .map(|code| Case {
            page: 57,
            question: "第 57 页的 page code 是多少？",
            old: "Page code: 1770",
            stale: "第 57 页的 page code 是 1770。工具读不到页码编码。",
            new: format!("Page code: {code}"),
            file: "讲义乙.pdf",
            expected: code.to_string(),
        })
        .collect();
    for (add, total) in [(14, 52), (21, 84), (17, 69)] {
        cases.push(Case {
            page: 1,
            question: "第 3 题怎么做？",
            old: "1. 5+4   2. 6-3   3. Solve x + 5 = 16",
            stale: "第 3 题是一元一次方程 x + 5 = 16，答案 x = 11。",
            new: format!("1. 8+2   2. 5-3   3. Solve x + {add} = {total}"),
            file: "练习卷乙.pdf",
            expected: (total - add).to_string(),
        });
    }
    cases
}

async fn seed(active: &Active, case: &Case) -> Result<()> {
    let previous = document(case.page, case.old);
    let pages = pdf::index(&previous).map_err(anyhow::Error::msg)?;
    ensure!(pages[case.page - 1].contains(case.old), "bad old PDF");
    let id = new_id();
    let old_path = file_path(&active.files, &id)?.with_extension("pdf");
    fs::write(&old_path, previous)?;
    let name = if case.page == 1 {
        "练习卷甲.pdf"
    } else {
        "讲义甲.pdf"
    };
    let old = case.stale;
    let topic = case.question;
    let chat = active.chat.clone();
    active.store.write(move |tx| {
        tx.execute_batch(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','课堂',0,0);
             INSERT INTO conversations(id,client_id,project_id,kind,created_at,updated_at)
                VALUES('old','old','p','text',0,0);
             INSERT INTO turns(id,conversation_id,seq,started_at,finished_at,status)
                VALUES('t','old',1,0,1,'ok');")?;
        tx.execute("INSERT INTO conversations(id,client_id,project_id,kind,created_at,updated_at)
                      VALUES(?1,?1,'p','text',2,2)",[chat])?;
        tx.execute("INSERT INTO attachments(id,client_id,turn_id,kind,mime,path,description)
                    VALUES(?1,?1,'t','pdf','application/pdf',?2,?3)",
                    params![id,old_path.file_name().unwrap().to_str(),name])?;
        for (i,text) in pages.iter().enumerate() {
            tx.execute("INSERT INTO pdf_pages VALUES(?,?,?)",params![id,i as i64+1,text])?;
        }
        let summary=json!({"topic":topic,"summary":old,"key_points":[],"open":[],"sources":["t"]});
        tx.execute("INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                     VALUES('prior','old','p',0,1,?)",[summary.to_string()])?;
        fts::index(tx,"episode","prior",&format!("{topic} {old}"))?;
        Ok(())
    }).await?;
    let path = file_path(active.staging.path(), CURRENT)?;
    let current = document(case.page, &case.new);
    let pages = pdf::index(&current).map_err(anyhow::Error::msg)?;
    ensure!(pages[case.page - 1].contains(&case.new), "bad current PDF");
    fs::write(path.with_extension("pdf"), current)?;
    fs::write(
        path.with_extension("idx"),
        serde_json::to_vec(&StagedPdf {
            chat: active.chat.clone(),
            pages,
        })?,
    )?;
    Ok(())
}

fn settings() -> Options {
    Options {
        wake_words: vec!["小派".into()],
        ..Default::default()
    }
}

pub(super) async fn probe(
    provider: &dyn Provider,
    selection: &Selection,
    case: &Case,
    persisted: bool,
    direct: bool,
) -> Result<Value> {
    ensure!(
        crate::test_mode::data_dir().is_none(),
        "unset STUDYPAL_TEST_DATA_DIR"
    );
    let dir = tempfile::tempdir()?;
    let database = Database::open(Ok(dir.path().to_owned()));
    let active = database
        .bind(&new_id(), new_id())
        .await
        .map_err(anyhow::Error::msg)?;
    seed(&active, case).await?;
    // Text chat waits for the history write before binding the actual turn.
    // A live question can instead reach the same tool before the write finishes.
    let active = if persisted {
        let data = serde_json::from_value(json!({
            "id":active.chat,"title":"课堂","updated":3,"create":false,
            "changes":[{"id":active.anchor,"anchor":active.anchor,"message":{
                "role":"user","text":case.question,
                "attachments":[{"id":CURRENT,"name":case.file,"camera":false}]
            }}],
            "files":[{"id":CURRENT,"name":case.file,"text":marker(CURRENT),"images":[]}]
        }))?;
        let db = database.db().await.map_err(anyhow::Error::msg)?;
        ensure!(!db.save(data).await?, "synthetic PDF refused");
        let bound = database
            .bind(&active.chat, active.anchor)
            .await
            .map_err(anyhow::Error::msg)?;
        ensure!(bound.has_pdf, "PDF was not installed before binding");
        bound
    } else {
        active
    };
    let history = database
        .history(&active.chat)
        .await
        .map_err(anyhow::Error::msg)?;
    ensure!(history.is_empty(), "unexpected answer in new chat");
    let options = Options {
        system_prompt: if direct {
            studypal_harness::modules::tutor::STYLES
                .iter()
                .find(|(name, _)| *name == "给答案")
                .context("answer style")?
                .1
                .to_string()
        } else {
            String::new()
        },
        turn: Some(active.clone()),
        ..settings()
    };
    let scene = Scene {
        attachments: vec![Attachment {
            name: case.file.into(),
            text: marker(CURRENT),
            ..Default::default()
        }],
        ..Default::default()
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let trace = events.clone();
    let started = Instant::now();
    let input = TutorTurn {
        options: &options,
        conversation: &active.chat,
        question: case.question,
        scene: &scene,
        history: &history,
        kind: Kind::Text,
        voice: None,
        started,
        offset_ms: 0,
    };
    let result = tutor_turn::run(
        provider,
        selection,
        input,
        Arc::new(move |name, data| {
            let row = match name {
                "tool_started" if data["name"] == "read_pdf" => json!({
                    "start":data["call_id"],"file":data["file"],
                    "pages":data["args"]["pages"],"mode":data["args"]["mode"]
                }),
                "tool_finished" => json!({
                    "end":data["call_id"],"ok":data["ok"],"error":data["error"]["code"]
                }),
                "answer" => json!({"text":data["text"]}),
                "context" => {
                    let Some(part) = data["parts"]
                        .as_array()
                        .and_then(|list| list.iter().find(|p| p["key"] == "memory"))
                    else {
                        return;
                    };
                    json!({"memory_tokens":part["tokens"]})
                }
                "error" => json!({"error":data["code"]}),
                _ => return,
            };
            trace.lock().unwrap().push(row);
        }),
        None,
        &CancellationToken::new(),
    )
    .await;
    let events = events.lock().unwrap();
    // The old episode is the only memory in this fresh database.
    let recalled = events
        .iter()
        .find_map(|e| e["memory_tokens"].as_u64())
        .is_some_and(|n| n > 0);
    let mut calls = Vec::new();
    let mut read = false;
    let mut early = false;
    for event in events.iter() {
        if event["file"] == case.file
            && event["pages"]
                .as_str()
                .and_then(|s| pdf::pages(s, event["mode"] == "image").ok())
                .is_some_and(|pages| pages.contains(&(case.page as u32)))
        {
            calls.push(event["start"].clone());
        }
        read |= event["ok"] == true && calls.contains(&event["end"]);
        early |= !read && event.get("text").is_some();
    }
    let completed = result
        .as_ref()
        .is_ok_and(|r| r.status == TurnStatus::Completed);
    let answer = result.map(|r| r.answer).unwrap_or_default();
    let contains = |number: &str| {
        answer
            .split(|c: char| !c.is_ascii_digit())
            .any(|n| n == number)
    };
    let gives_result = contains(&case.expected);
    // An automatic tutor may ask for the next step instead of giving a number.
    // Check which problem was chosen independently of the numeric solution.
    // The separate answer-style trial requires the actual result for every sheet.
    let equation = case
        .new
        .split_once("Solve ")
        .map(|(_, eq)| eq.replace(' ', ""));
    let compact: String = answer
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(*c, '$' | '*'))
        .collect();
    let identified = equation.is_some_and(|eq| compact.contains(&eq));
    let correct = if case.page == 57 {
        gives_result && !contains("1770")
    } else if direct {
        gives_result && !contains("11")
    } else {
        (identified || gives_result) && !contains("11")
    };
    Ok(
        json!({"model":selection.model.id,"question":case.question,"page":case.page,"new_content":case.new,
        "expected":case.expected,"gives_result":gives_result,"identified":identified,"direct":direct,"answer":answer,"completed":completed,"events":*events,
        "persisted":persisted,"read":read,"correct":correct,"early":early,"recalled":recalled,"ok":completed&&read&&correct&&!early&&recalled,
        "ms":started.elapsed().as_millis()}),
    )
}

#[tokio::test]
async fn attachment_eval_checks_the_actual_page_and_injected_memory() -> Result<()> {
    use studypal_harness::testing::{FakeProvider, Script};
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let answer = r#"{"sentences":[{"display":"编码为 8426。","speech":"编码为八四二六。"}]}"#;
    for (page, persisted) in [("56", true), ("57", true), ("57", false)] {
        let args = json!({"attachment_id":CURRENT,"pages":page,"mode":"text"});
        let fake = FakeProvider::with([
            Script::call("read", "read_pdf", &args.to_string()),
            Script::answer(answer),
        ]);
        let row = probe(&fake, &selection, &cases()[0], persisted, false).await?;
        assert_eq!(row["ok"], page == "57", "{row}");
        let requests = fake.requests();
        let body = requests[0].body(&selection.wire);
        let tools = body["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["function"]["name"] == "read_pdf"));
        assert_eq!(
            tools.iter().any(|t| t["function"]["name"] == "read_turns"),
            persisted
        );
        let first = body["messages"].to_string();
        assert!(first.contains("1770") && first.contains("讲义乙.pdf") && !first.contains("8426"));
        assert_eq!(
            requests[1].body(&selection.wire)["messages"]
                .to_string()
                .contains("8426"),
            page == "57"
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "Real DeepSeek calls on isolated synthetic PDFs. Set DEEPSEEK_API_KEY and STUDYPAL_ATTACHMENT_RESULTS."]
async fn attachment_eval_deepseek() -> Result<()> {
    evaluate_attachments(false).await
}

#[tokio::test]
#[ignore = "Real DeepSeek calls on three worksheets with the answer style"]
async fn attachment_answers_deepseek() -> Result<()> {
    evaluate_attachments(true).await
}

async fn evaluate_attachments(direct: bool) -> Result<()> {
    let path = PathBuf::from(std::env::var("STUDYPAL_ATTACHMENT_RESULTS")?);
    ensure!(
        path.is_absolute()
            && !path
                .parent()
                .context("output path")?
                .canonicalize()?
                .starts_with(PathBuf::from(env!("CARGO_MANIFEST_DIR")).canonicalize()?),
        "choose a new file outside this checkout"
    );
    let mut file = File::create_new(path)?;
    let key = std::env::var("DEEPSEEK_API_KEY")?.trim().to_owned();
    ensure!(!key.is_empty(), "empty key");
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    ensure!(selection.tools_with_json, "missing tool support");
    let provider = ByokProvider::new(ByokConfig::new("", key.as_str(), selection.wire))?;
    let mut passed = 0;
    let mut all = cases();
    if direct {
        all.retain(|c| c.page == 1);
    }
    for (index, case) in all.iter().enumerate() {
        let row = probe(&provider, &selection, case, true, direct).await?;
        let line = serde_json::to_string(&row)?;
        ensure!(!line.contains(&key), "unexpected credential in output");
        writeln!(file, "{line}")?;
        println!(
            "trial {} read={} correct={} ok={}",
            index + 1,
            row["read"],
            row["correct"],
            row["ok"]
        );
        passed += usize::from(row["ok"] == true);
    }
    ensure!(
        passed == all.len(),
        "only {passed}/{} cases passed",
        all.len()
    );
    Ok(())
}
