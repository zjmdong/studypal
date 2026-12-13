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
async fn board_shows_both_legacy_goals_in_chronological_order() -> Result<()> {
    let (_dir, active) = isolated().await?;
    seed(&active, "study", &[]).await?;
    active.store.write(|tx|{
        tx.execute_batch("INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
        VALUES ('a','化学目标85分','goal','project:study','[1]',1,1000,1000),
               ('z','化学目标95分','goal','project:study','[1]',1,2000,2000)")?;
        use studypal_harness::modules::memory::{retrieval, vectors};
        let board=retrieval::board(tx,&vectors::Flat::default(),&retrieval::Query {
            project:"study",now:3000,budget:u64::MAX,..Default::default()
        })?.entries;
        assert_eq!(board.len(),2);
        for (item,(id,at)) in board.iter().zip([("a",1000),("z",2000)]) {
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
        Script::answer(r#"{"yes":true}"#),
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
    assert_eq!(requests[2].purpose, studypal_harness::llm::Purpose::Memory);
    assert_eq!(result["events"].as_array().unwrap().len(), 3);
    assert_eq!(
        result["events"][2]["text"],
        "保留的原记录是「每周日下午整理错题本」。没有另存新内容。"
    );
    Ok(())
}

#[tokio::test]
async fn a_false_same_cannot_confirm_the_students_unwritten_goal() -> Result<()> {
    const OLD: &str = "我参加的高中物理竞赛初赛目标是105分。";
    const NEW: &str = "我的高中生物竞赛初赛目标是105分。";
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    for mixed in [false, true] {
        let (_dir, mut active) = isolated().await?;
        seed(&active, "study", &[]).await?;
        let save = |text| Script::call("save", "remember", &json!({"text":text}).to_string());
        let setup = FakeProvider::with([
            save(OLD),
            Script::answer(r#"{"sentences":[{"display":"已新增。","speech":"已新增。"}]}"#),
        ]);
        let mut turn = request();
        turn.user = format!("请记住：{OLD}");
        let prior = explicit_in(&setup, &selection, &turn, &active).await?;
        let id = &prior["items"][0]["id"];
        active.anchor = new_id();
        turn.user = format!("请记住：{NEW}");
        if mixed {
            turn.user.push_str("另外，二加二等于多少？");
        }
        // Force both classifiers to be wrong. The local receipt must still
        // report the actual row, while a separate question needs an answer.
        let chat = FakeProvider::with([
            save(NEW),
            Script::answer(
                r#"{"decision":"same","values":["105分"],"target":1,"slot":"竞赛目标","evidence":"生物竞赛初赛目标是105分"}"#,
            ),
            Script::answer(r#"{"yes":true}"#),
            Script::answer(r#"{"sentences":[{"display":"等于四。","speech":"等于四。"}]}"#),
        ]);
        let row = explicit_in(&chat, &selection, &turn, &active).await?;
        assert_eq!(row["completed"], true);
        let current = row["items"].as_array().unwrap();
        assert_eq!(current.len(), 1);
        assert_eq!(&current[0]["id"], id);
        assert_eq!(current[0]["text"], OLD);
        assert_eq!(current[0]["sources"].as_array().unwrap().len(), 2);
        let events = row["events"].as_array().unwrap();
        assert_eq!(events[1]["ok"], true);
        assert_eq!(&events[1]["item"], id);
        assert_eq!(
            events[2]["text"],
            format!("保留的原记录是「{OLD}」。没有另存新内容。")
        );
        assert_eq!(events.len(), 3 + usize::from(mixed));
        let requests = chat.requests();
        assert_eq!(requests.len(), 3 + usize::from(mixed));
        if mixed {
            assert!(events[3]["text"].as_str().unwrap().contains("等于四"));
            let body = requests[3].body(&selection.wire);
            let message = body["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            assert!(message.contains("未另存新内容"));
            assert!(
                !message.contains("已经记着") && !message.contains(OLD) && !message.contains(NEW)
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_new_memory_confirms_the_stored_number_and_skips_deferred_extraction() -> Result<()> {
    let (_dir, mut active) = isolated().await?;
    seed(&active, "study", &[]).await?;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let mut turn = request();
    let save = |text| Script::call("save", "remember", &json!({"text":text}).to_string());
    let old = "我给乡村风车图册安排了38张照片。";
    turn.user = format!("请记住：{old}");
    let setup = FakeProvider::with([save(old)]);
    let prior = explicit_in(&setup, &selection, &turn, &active).await?;
    assert_eq!(prior["completed"], true);
    active.anchor = new_id();
    let new = "我的乡村水井图册计划收录二十六张照片。";
    turn.user = format!("请记住：{new}");
    let chat = FakeProvider::with([
        save("我的乡村水井图册计划收录26张照片。"),
        Script::answer(
            r#"{"decision":"update","target":1,"slot":"图册张数","evidence":"乡村水井图册","reason":"explicit_change"}"#,
        ),
        Script::answer(r#"{"yes":false}"#),
        // The acknowledgement used to be generated and could invent a third number.
        Script::answer(r#"{"sentences":[{"display":"二十四张。","speech":"二十四张。"}]}"#),
    ]);
    let row = explicit_in(&chat, &selection, &turn, &active).await?;
    assert_eq!(row["completed"], true);
    let events = row["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[1]["ok"], true);
    let items = row["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|r| r["status"] == "active"));
    let saved = items.iter().find(|r| r["id"] == events[1]["item"]).unwrap();
    assert_eq!(saved["text"], new);
    assert_eq!(events[2]["text"], format!("已保存「{new}」。"));
    assert_eq!(chat.calls(), 3);
    let writer = Writer {
        accounting: None,
        provider: &chat,
        model: "local",
        store: &active.store,
        index: &active.vectors,
        project: "study",
        encoder: None,
        cancel: &CancellationToken::new(),
    };
    let source = Source {
        id: saved["sources"][0].as_str().unwrap().to_owned(),
        text: turn.user,
    };
    assert_eq!(writer.extract(&[source]).await?, 0);
    assert_eq!(chat.calls(), 3);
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
        .filter_map(|e| e["text"].as_str())
        .all(|s| !s.contains("已记住") && !s.contains("已保存")));
    assert!(result["events"][0]["text"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    Ok(())
}

#[tokio::test]
async fn a_failed_follow_up_has_a_caption_and_never_replays_a_save() -> Result<()> {
    use studypal_harness::llm::ErrorCode;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let transient = || Script::refuse(ErrorCode::Internal, "HTTP 500: private diagnostic");
    for saved in [false, true] {
        let text = if saved {
            "我每周日下午整理错题本。"
        } else {
            "无依据的改写"
        };
        let save = Script::call("first", "remember", &json!({"text":text}).to_string());
        let chat = FakeProvider::with([save, transient(), transient()]);
        let mut turn = request();
        turn.user.push_str("另外，二加二等于多少？");
        let row = explicit(&chat, &selection, &turn).await?;
        assert_eq!(row["completed"], false);
        assert_eq!(row["items"].as_array().unwrap().len(), usize::from(saved));
        let events = row["events"].as_array().unwrap();
        assert_eq!(events[1]["ok"], saved);
        assert_eq!(events.iter().filter(|e| e.get("call").is_some()).count(), 1);
        let captions: Vec<_> = events.iter().filter_map(|e| e["text"].as_str()).collect();
        assert_eq!(captions.len(), 1);
        assert!(!captions[0].is_empty() && !captions[0].contains("diagnostic"));
        assert_eq!(captions[0].contains("已保存"), saved);
        assert_eq!(events.last().unwrap()["error"], "internal");
        let requests = chat.requests();
        if saved {
            // The local receipt has already been displayed. As with any other
            // partial answer, never retry once visible output is committed.
            assert_eq!(requests.len(), 2);
            assert_eq!(captions[0], format!("已保存「{text}」。"));
        } else {
            assert_eq!(requests.len(), 3);
            assert_eq!(requests[1], requests[2]);
        }
    }
    Ok(())
}

#[tokio::test]
async fn retrying_an_empty_response_can_recover_or_correct_a_rejected_quote() -> Result<()> {
    use studypal_harness::llm::ErrorCode;
    const ANSWER: &str = r#"{"sentences":[{"display":"周日下午。","speech":"周日下午。"}]}"#;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let mut turn = request();
    turn.user = "我何时整理错题本？".into();
    turn.explicit = false;
    let fail = || Script::new().error(ErrorCode::Internal, "stream error: unavailable");
    let chat = FakeProvider::with([fail(), Script::answer(ANSWER)]);
    let row = explicit(&chat, &selection, &turn).await?;
    assert_eq!(row["completed"], true);
    assert_eq!(row["events"][0]["text"], "周日下午。");
    assert_eq!(chat.calls(), 2);

    let call = || Script::call("save", "remember", r#"{"text":"我每周日下午整理错题本。"}"#);
    let chat = FakeProvider::with([
        Script::call("bad", "remember", r#"{"text":"另一件事"}"#),
        fail(),
        call(),
        Script::answer(ANSWER),
    ]);
    let row = explicit(&chat, &selection, &request()).await?;
    assert_eq!(row["events"][1]["ok"], false);
    assert_eq!(row["events"][3]["ok"], true);
    assert_eq!(row["completed"], true);
    assert_eq!(row["items"].as_array().unwrap().len(), 1);
    assert_eq!(chat.calls(), 3);
    assert_eq!(row["events"].as_array().unwrap().len(), 5);
    assert_eq!(
        row["events"][4]["text"],
        "已保存「我每周日下午整理错题本。」。"
    );

    let chat = FakeProvider::with([
        call(),
        fail(),
        Script::call("dup", "remember", r#"{"text":"我每周日下午整理错题本。"}"#),
    ]);
    let mut mixed = request();
    mixed.user.push_str("另外，二加二等于多少？");
    let row = explicit(&chat, &selection, &mixed).await?;
    assert_eq!(row["completed"], false);
    assert_eq!(
        row["events"][2]["text"],
        "已保存「我每周日下午整理错题本。」。"
    );
    assert_eq!(row["events"][3]["error"], "internal");
    assert_eq!(chat.calls(), 2);
    Ok(())
}

#[tokio::test]
async fn a_permanent_rejection_has_a_safe_caption_without_retry() -> Result<()> {
    use studypal_harness::llm::ErrorCode;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    for (code, detail) in [
        (ErrorCode::Forbidden, "private diagnostic"),
        (ErrorCode::Internal, "HTTP 400: private diagnostic"),
    ] {
        let chat = FakeProvider::with([Script::refuse(code, detail)]);
        let row = explicit(&chat, &selection, &request()).await?;
        assert_eq!(row["completed"], false);
        assert_eq!(chat.calls(), 1);
        let answer = row["events"][0]["text"].as_str().unwrap();
        assert!(!answer.is_empty() && !answer.contains("diagnostic") && !answer.contains("已保存"));
    }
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
            assert_eq!(events[2]["text"], format!("已保存「{NEW}」。"));
            assert_eq!(chat.calls(), 1);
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
    crate::conversations::recall::TEST_NOW
        .scope(
            fixed_day(),
            explicit_in(&chat, &selection, &question, &active),
        )
        .await?;
    let request = chat.requests()[0].body(&selection.wire);
    let body = serde_json::to_string(&request)?
        .replace(&recorded_at(1000), "earlier-time")
        .replace(&recorded_at(2000), "later-time");
    let current = body
        .find("[note · later-time] 每周做两次听写练习。")
        .context("current record")?;
    let prior = body
        .find("（此前记为：每周做三次听写练习。")
        .context("prior record")?;
    ensure!(current < prior && body[prior..].contains("于 later-time 更新）"));
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/harness/tests/memory_eval_real/history.request.json");
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        std::fs::write(&fixture, &body)?;
    }
    assert_eq!(body, std::fs::read_to_string(fixture)?);
    Ok(())
}

#[tokio::test]
async fn same_board_distinguishes_weekly_period_tonight_and_empty_slot() -> Result<()> {
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let mut prefix = None;
    for (ask, heading) in [
        ("晚上有哪些安排？", Some(("晚上适用的安排共 2 项", true))),
        (
            "今晚有哪些安排？",
            Some(("今晚（星期日）适用的安排共 1 项", false)),
        ),
        ("周二下午有空吗？", None),
        (
            "周二晚上有哪些安排？",
            Some(("周二晚上适用的安排共 2 项", true)),
        ),
        ("我哪几天学素描，分别在什么时段？", None),
    ] {
        let (_dir, active) = isolated().await?;
        seed(&active, "study", &[]).await?;
        active.store.write(|tx| {
            tx.execute_batch(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                 VALUES ('a','每周二晚上学素描','note','project:study',json_array('s1'),1,1,1),
                        ('b','每天晚上散步','note','project:study',json_array('s2'),1,2,2),
                        ('c','每周二早上学素描','note','project:study',json_array('s3'),1,3,3)"
            )?;
            Ok(())
        }).await?;
        let provider = FakeProvider::with([Script::answer(
            r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#,
        )]);
        let question = Turn {
            user: ask.into(),
            explicit: false,
            ..request()
        };
        crate::conversations::recall::TEST_NOW
            .scope(
                fixed_day(),
                explicit_in(&provider, &selection, &question, &active),
            )
            .await?;
        let body = provider.requests()[0].body(&selection.wire);
        let messages = body["messages"].as_array().context("messages")?;
        let rules = messages[0]["content"].as_str().context("rules")?;
        ensure!(rules.contains("按整周") && rules.contains("不概括全天"));
        ensure!(rules.contains("记录较新不代表替换") && rules.contains("清单总数是编号项数"));
        ensure!(rules.contains("逐条照录〔星期·时段〕") && rules.contains("没有清单也要核对原文"));
        let board = messages[1]["content"].as_str().context("board")?;
        ensure!(board.contains("学素描〔周二·早上〕") && board.contains("学素描〔周二·晚上〕"));
        ensure!(messages[2]["content"] == "今天是 2026-12-13，星期日（本机时间）");
        let current = messages.last().context("current turn")?["content"][0]["text"]
            .as_str()
            .context("current text")?;
        assert_eq!(
            current.starts_with("本轮日程范围提示"),
            ask.starts_with("周二") || ask.starts_with("今晚"),
            "{ask}"
        );
        ensure!(current.ends_with(&format!("学生问：{ask}")));
        assert_eq!(
            &messages[..3],
            prefix
                .get_or_insert_with(|| messages[..3].to_vec())
                .as_slice()
        );
        if let Some((scope, includes_tuesday)) = heading {
            let plan = messages[3]["content"].as_str().context("agenda")?;
            ensure!(plan.starts_with(&format!("按记忆推算，{scope}")));
            ensure!(plan.contains("散步") && plan.contains("学素描") == includes_tuesday);
        } else {
            ensure!(messages[3]["role"] == "user");
        }
    }
    Ok(())
}

#[tokio::test]
async fn note_and_event_share_one_board_after_the_project_rules_and_before_episodes() -> Result<()>
{
    use studypal_harness::agent::{context::BOARD_TITLE, devlog::DevLog};
    use studypal_harness::modules::memory::fts;
    let (_dir, active) = isolated().await?;
    seed(&active, "study", &[]).await?;
    let chat_id = active.chat.clone();
    active.store.write(move |tx| {
        tx.execute_batch(
            "UPDATE projects SET instructions='请简短作答' WHERE id='study';
             INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
             VALUES ('n','每天早上晨读古文','note','global',json_array('s'),1,2,2),
                    ('e','校运会','event','project:study',json_array('s'),1,1,1),
                    ('o','不带入的正文','note','project:other',json_array('s'),1,1,1);"
        )?;
        tx.execute(
            "INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
             VALUES('ep',?1,'study',1,2,?2)",
             params![chat_id,json!({"topic":"校运会","summary":"答疑材料","key_points":[],"open":[],"sources":["s"]}).to_string()])?;
        fts::index(tx,"episode","ep","校运会")?;
        Ok(())
    }).await?;
    let chat = FakeProvider::with([Script::answer(
        r#"{"sentences":[{"display":"好。","speech":"好。"}]}"#,
    )]);
    let mut question = request();
    question.user = "周四有哪些安排？校运会呢？".into();
    question.explicit = false;
    let selection = tutor_turn::selection(&settings()).map_err(anyhow::Error::msg)?;
    let log = DevLog::default();
    log.set_enabled(true);
    explicit_recorded_in(
        &chat,
        &selection,
        &question,
        &active,
        log.recorder(&[]).map(Arc::new),
    )
    .await?;
    let body = chat.requests()[0].body(&selection.wire);
    let messages = &body["messages"];
    ensure!(messages[0]["content"]
        .as_str()
        .unwrap()
        .contains("请简短作答"));
    let board = messages[1]["content"].as_str().context("board")?;
    ensure!(
        board.starts_with(BOARD_TITLE) && board.contains("校运会") && board.contains("晨读古文")
    );
    ensure!(!body.to_string().contains("不带入的正文"));
    ensure!(messages[0]["content"]
        .as_str()
        .unwrap()
        .contains("按这份列表列全"));
    ensure!(messages[2]["content"]
        .as_str()
        .is_some_and(|s| s.starts_with("今天是 ") && s.ends_with("（本机时间）")));
    ensure!(messages[3]["content"]=="按记忆推算，周四适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 早上：每天早上晨读古文〔每天·早上〕\n另有 1 条记录未写明时间，见记忆块");
    ensure!(messages[4]["content"]
        .as_str()
        .unwrap()
        .starts_with("[学习片段"));
    let ledger = &log.records()[0].ledgers[0];
    ensure!(
        ledger["agenda_tokens"].as_u64().is_some_and(|n| n > 0)
            && ledger["blocks"][1]["entries"] == json!(["e", "n"])
            && ledger["board_dropped"].is_null()
    );
    Ok(())
}
