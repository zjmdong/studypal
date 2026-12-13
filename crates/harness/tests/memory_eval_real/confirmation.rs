use super::*;
use studypal_harness::testing::{FakeProvider, Script};

fn request() -> Turn {
    Turn {
        id: "second".into(),
        project: "study".into(),
        week: 1,
        user: "请记住：我每周日下午整理错题本。".into(),
        explicit: true,
    }
}

#[tokio::test]
async fn profile_shows_both_legacy_goals_with_times_in_reverse_order() -> Result<()> {
    let (_dir, active) = isolated().await?;
    seed(&active, "study", &[]).await?;
    active.store.write(|tx|{
        tx.execute_batch("INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
        VALUES ('a','化学目标85分','goal','project:study','[1]',1,1000,1000),
               ('z','化学目标95分','goal','project:study','[1]',1,2000,2000)")?;
        let profile=crate::conversations::recall::profile(tx,"study",3000)?;
        assert_eq!(profile.len(),2);
        for (item,(id,at)) in profile.iter().zip([("z",2000),("a",1000)]) {
            assert_eq!(item.id,id);
            assert!(item.text.contains(&studypal_harness::modules::memory::retrieval::recorded_at(at)));
        }
        Ok(())
    }).await?;
    Ok(())
}

#[tokio::test]
async fn reasserting_an_extracted_habit_keeps_its_id_and_both_sources() -> Result<()> {
    let (_dir, active) = isolated().await?;
    let source = Source {
        id: "first".into(),
        text: "我每周日下午整理错题本。".into(),
    };
    seed(&active, "study", std::slice::from_ref(&source)).await?;
    let provider = FakeProvider::with([Script::answer(
        r#"{"facts":[{"text":"每周日下午整理错题本","type":"habit","quote":"每周日下午整理错题本","sources":["first"],"tags":[]}]}"#,
    )]);
    let writer = Writer {
        accounting: None,
        provider: &provider,
        model: "local",
        store: &active.store,
        index: &active.vectors,
        project: "study",
        encoder: None,
        cancel: &CancellationToken::new(),
    };
    assert_eq!(writer.extract(&[source]).await?, 1);
    let old = items(&active)?[0]["id"].clone();
    let chat = FakeProvider::with([
        Script::call(
            "repeat",
            "remember",
            r#"{"text":"我每周日下午整理错题本。"}"#,
        ),
        Script::answer(
            r#"{"decision":"same","values":[],"target":1,"slot":"每周整理错题本","evidence":"每周日下午整理错题本"}"#,
        ),
        Script::answer(
            r#"{"sentences":[{"display":"之前已经记着了。","speech":"之前已经记着了。"}]}"#,
        ),
    ]);
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let result = explicit_in(&chat, &selection, &request(), &active).await?;
    assert_eq!(result["completed"], true);
    assert_eq!(result["events"][1]["item"], old);
    let current = items(&active)?;
    assert_eq!(current.len(), 1);
    assert_eq!(current[0]["id"], old);
    assert_eq!(current[0]["text"], "每周日下午整理错题本");
    assert_eq!(current[0]["sources"].as_array().unwrap().len(), 2);
    assert_eq!(current[0]["sources"][0], "first");
    let requests = chat.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[1].purpose, studypal_harness::llm::Purpose::Memory);
    let receipt = requests[2].body(&selection.wire);
    let text = receipt["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap();
    assert!(text.contains("之前已经记着了，没有重复保存"));
    Ok(())
}

#[tokio::test]
async fn reply_without_the_required_save_cannot_confirm_it() -> Result<()> {
    let chat = FakeProvider::with([Script::answer(
        r#"{"sentences":[{"display":"已记住。","speech":"已记住。"}]}"#,
    )]);
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let result = explicit(&chat, &selection, &request()).await?;
    assert_eq!(result["completed"], false);
    assert!(result["items"].as_array().unwrap().is_empty());
    assert!(result["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e.get("text").is_none()));
    Ok(())
}

#[tokio::test]
async fn update_receipt_quotes_only_the_committed_predecessor() -> Result<()> {
    const OLD: &str = "我的期末数学目标是 110 分";
    const NEW: &str = "我的期末数学目标改成120分";
    const ADDED: &str = r#"{"sentences":[{"display":"已新增。","speech":"已新增。"}]}"#;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    for deleted in [false, true] {
        let (_dir, db, mut active) = isolated_db().await?;
        seed(&active, "study", &[]).await?;
        let mut turn = request();
        turn.user = format!("请记住：{OLD}");
        let setup = FakeProvider::with([
            Script::call("seed", "remember", &json!({"text":OLD}).to_string()),
            Script::answer(ADDED),
        ]);
        let row = explicit_in(&setup, &selection, &turn, &active).await?;
        let old = row["items"][0]["id"].as_str().context("no seed ID")?;
        if deleted {
            crate::conversations::board::delete_for_probe(&db, old.to_owned())
                .await
                .map_err(anyhow::Error::msg)?;
        }
        active.anchor = new_id();
        turn.user = format!("请记住：{NEW}");
        let save = Script::call("save", "remember", &json!({"text":NEW}).to_string());
        let chat = if deleted {
            FakeProvider::with([save, Script::answer(ADDED)])
        } else {
            FakeProvider::with([
                save,
                Script::answer(
                    r#"{"decision":"update","target":1,"slot":"期末数学目标","evidence":"数学目标改成120分","reason":"explicit_change"}"#,
                ),
                Script::answer(r#"{"yes":true}"#),
            ])
        };
        let result = explicit_in(&chat, &selection, &turn, &active).await?;
        assert_eq!(result["completed"], true);
        let events = result["events"].as_array().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[1]["end"], "save");
        assert_eq!(events[1]["ok"], true);
        let prior = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == old)
            .unwrap();
        if deleted {
            assert_eq!(prior["status"], "deleted");
            assert_eq!(events[2]["text"], "已新增。");
        } else {
            assert_eq!(prior["status"], "superseded");
            assert_eq!(prior["successor"], events[1]["item"]);
            assert_eq!(events[2]["text"], format!("已将「{OLD}」更新为「{NEW}」。"));
            let turns = db.history(&active.chat).await.map_err(anyhow::Error::msg)?;
            let replay = &turns.last().unwrap().replay;
            assert!(
                matches!(replay.last(), Some(studypal_harness::llm::Message::Tool {content,..})
                if content.contains("已更新") && !content.contains(OLD))
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn recall_request_labels_the_original_after_the_current_record() -> Result<()> {
    use studypal_harness::modules::memory::{fts, retrieval::recorded_at};
    let (_dir, active) = isolated().await?;
    seed(&active, "study", &[]).await?;
    active.store.write(|tx| {
        tx.execute_batch(
            "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,valid_to,created_at,updated_at,status,superseded_by)
             VALUES ('new','每周做两次听写练习。','note','project:study',json_array('current'),2000,NULL,2000,2000,'active',NULL),
                    ('old','每周做三次听写练习。','note','project:study',json_array('old'),1000,2000,1000,2000,'superseded','new')"
        )?;
        fts::index(tx, "item", "new", "每周做两次听写练习。")?;
        Ok(())
    }).await?;
    let chat = FakeProvider::with([Script::answer(
        r#"{"sentences":[{"display":"两次。","speech":"两次。"}]}"#,
    )]);
    let mut question = request();
    question.explicit = false;
    question.user = "我现在每周做几次听写练习？".into();
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    explicit_in(&chat, &selection, &question, &active).await?;
    let request = chat.requests()[0].body(&selection.wire);
    let body = serde_json::to_string(&request)?
        .replace(&recorded_at(1000), "earlier-time")
        .replace(&recorded_at(2000), "later-time");
    let current = body.find("有效记忆（").context("current record")?;
    let prior = body
        .find("[旧记录，记录于 earlier-time")
        .context("prior record")?;
    ensure!(current < prior && body[prior..].contains("已更新为「每周做两次听写练习。」"));
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/harness/tests/memory_eval_real/history.request.json");
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        std::fs::write(&fixture, &body)?;
    }
    assert_eq!(body, std::fs::read_to_string(fixture)?);
    Ok(())
}
