use super::*;
use serde_json::json;

async fn database() -> (TempDir, HistoryDb) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_owned();
    let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
        .await
        .unwrap()
        .unwrap();
    (dir, db)
}

fn chat(id: &str, messages: Value) -> Value {
    json!({"id":id,"title":"synthetic","updated":42,"messages":messages})
}

fn stage(db: &HistoryDb, chat: &str, id: &str, images: &[&str]) -> Staged {
    let token = new_id();
    let file = FileData {
        camera: false,
        id: id.into(),
        name: "fixture.pdf".into(),
        text: "page 1\r\npage 2".into(),
        images: images.iter().map(|i| i.to_string()).collect(),
        ..Default::default()
    };
    fs::write(
        file_path(db.staging.path(), &token).unwrap(),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();
    Staged {
        chat: chat.into(),
        id: id.into(),
        token,
    }
}

#[tokio::test]
async fn imports_once_preserving_messages_and_exact_attachment_bytes() {
    let (_dir, db) = database().await;
    let messages = json!([
        {"role":"event","text":"started"},
        {"role":"user","text":"why?","attachments":
            [{"id":"old-photo","name":"fixture.pdf"}]},
        {"role":"event","text":"event"},
        {"role":"assistant","text":"answer","timing":{"total":125},"custom":{"flag":true}}]);
    let source = vec![
        chat("old/chat", messages.clone()),
        chat("empty", json!([])),
        Value::Null,
        chat("damaged", json!([false,{"role":"user","text":"intact"}])),
    ];
    let urls = ["data:image/png;base64,YQ==", "data:image/webp;base64,Yg=="];
    let result = db
        .import(
            source.clone(),
            vec![stage(&db, "old/chat", "old-photo", &urls)],
        )
        .await
        .unwrap();
    assert_eq!((result.imported, result.skipped), (3, 2));
    assert_eq!(db.import(source.clone(), vec![]).await.unwrap().imported, 0);
    db.store
        .read(|c| {
            let actual: Vec<_> = read_rows(c, "old/chat")?
                .into_iter()
                .map(|r| r.message)
                .collect();
            assert_eq!(Value::Array(actual), messages);
            let file = load_file(c, &db.files, "old/chat", "old-photo")?.unwrap();
            assert_eq!(file.images, urls);
            assert_eq!(
                (file.name.as_str(), file.text.as_str()),
                ("fixture.pdf", "page 1\r\npage 2")
            );
            assert!(load_file(c, &db.files, "empty", "old-photo")?.is_none());
            assert_eq!(read_rows(c, "damaged")?.len(), 1);
            for (table, count) in [
                ("projects", 1),
                ("conversations", 3),
                ("turns", 3),
                ("attachments", 1),
                ("model_messages", 3),
            ] {
                assert_eq!(
                    c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i32>(0))?,
                    count
                );
            }
            Ok(())
        })
        .unwrap();
    let root = db.store.path().parent().unwrap().to_owned();
    drop(db);
    let again = tokio::task::spawn_blocking(move || HistoryDb::open(&root))
        .await
        .unwrap()
        .unwrap();
    again.delete("old/chat".into()).await.unwrap();
    assert_eq!(fs::read_dir(&again.files).unwrap().count(), 0);
    assert_eq!(again.import(source, vec![]).await.unwrap().imported, 0);
}

#[tokio::test]
async fn failed_import_rolls_back_rows_marker_changelog_and_files_then_retries() {
    let (_dir, db) = database().await;
    db.store
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_import BEFORE INSERT ON conversations
             WHEN NEW.client_id='second' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let source = vec![
        chat(
            "first",
            json!([{"role":"user","text":"test","attachments":[{"id":"f","name":"f"}]}]),
        ),
        chat("second", json!([])),
    ];
    let count = || {
        db.store
            .read(
                |c| Ok(c.query_row("SELECT count(*) FROM changelog", [], |r| r.get::<_, i64>(0))?),
            )
            .unwrap()
    };
    let before = count();
    assert!(db
        .import(
            source.clone(),
            vec![stage(&db, "first", "f", &["data:image/png;base64,YQ=="])]
        )
        .await
        .is_err());
    assert_eq!(count(), before);
    assert_eq!(fs::read_dir(&db.files).unwrap().count(), 0);
    db.store
        .write(|tx| {
            assert_eq!(
                tx.query_row("SELECT count(*) FROM conversations", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                tx.query_row(
                    "SELECT count(*) FROM settings_kv WHERE key='desktop.history_imported'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            tx.execute_batch("DROP TRIGGER fail_import")?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        db.import(
            source,
            vec![stage(&db, "first", "f", &["data:image/png;base64,YQ=="])]
        )
        .await
        .unwrap()
        .imported,
        2
    );
}

#[tokio::test]
async fn overlapping_window_appends_and_replayed_stream_updates_keep_both_turns() {
    let (_dir, db) = database().await;
    let save = |id: &str, anchor: &str, role: &str, text: &str, create: bool| Save {
        project_id: None,
        id: "chat".into(),
        title: "old".into(),
        updated: 1,
        named: false,
        live: false,
        create,
        changes: vec![Change {
            id: id.into(),
            anchor: anchor.into(),
            message: json!({"role":role,"text":text}),
        }],
        files: vec![],
    };
    db.save(save("q1", "q1", "user", "one", true))
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        db.save(save("q2", "q2", "user", "two", false)),
        db.save(save("r1", "q1", "assistant", "part", false))
    );
    a.unwrap();
    b.unwrap();
    db.save(save("r1", "q1", "assistant", "complete", false))
        .await
        .unwrap();
    let rows = db.read(|c| read_rows(c, "chat")).await.unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows
        .iter()
        .any(|r| r.anchor == "q1" && r.message["text"] == "complete"));
    assert!(rows
        .iter()
        .any(|r| r.anchor == "q2" && r.message["text"] == "two"));
    db.delete("chat".into()).await.unwrap();
    assert!(db
        .save(save("r1", "q1", "assistant", "late", false))
        .await
        .is_err());
}

#[tokio::test]
async fn modules_share_the_conversation_database() {
    // The tutor module is registered on the same Store, its tables made with the rest.
    let (_dir, db) = database().await;
    assert!(db.modules.store.path() == db.store.path());
    assert!(
        !db.modules.executor.contains("read_aloud"),
        "a turn tool, not a fixed one"
    );
}

#[test]
fn a_module_that_cannot_register_says_so() {
    // A module requiring one that does not exist: the page gets a clear message, not
    // "database unavailable", and nothing is half-registered.
    let dir = tempfile::tempdir().unwrap();
    let mut broken = studypal_harness::modules::tutor::module();
    broken.requires = &["missing"];
    let error = HistoryDb::open_modules(dir.path(), vec![broken], &HashMap::new())
        .err()
        .expect("registration fails");
    let message = error.message();
    assert!(message.starts_with("功能模块登记失败："), "{message}");
    assert_ne!(message, UNAVAILABLE);
}

#[tokio::test]
async fn shared_history_keeps_visible_partial_answers_and_only_uploaded_photos() {
    let (_dir, db) = database().await;
    let turns = json!([
        {"role":"user","text":"typed","attachments":[{"id":"photo","camera":false}]},
        {"role":"assistant","text":"first"},
        {"role":"user","text":"spoken","attachments":[{"id":"page","camera":true}]},
        {"role":"assistant","text":"partial"},
        {"role":"event","text":"end"},
        {"role":"user","text":"empty"}
    ]);
    db.import(
        vec![chat("a", turns), chat("b", json!([]))],
        vec![
            stage(&db, "a", "photo", &["uploaded"]),
            stage(&db, "a", "page", &["paper"]),
        ],
    )
    .await
    .unwrap();
    db.store
        .read(|conn| {
            let read = |id| context::history(conn, &db.files, id);
            assert!(read("b")?.is_empty());
            let turns = read("a")?;
            assert_eq!(turns.len(), 2);
            assert_eq!(turns[0].attachments[0].images, ["uploaded"]);
            assert!(turns[1].attachments.is_empty());
            assert_eq!(turns[1].answer, "partial");
            assert!(read("new")?.is_empty());
            assert_eq!(read("a")?[0].question, "typed");
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn reasoning_and_tool_groups_survive_caption_writes() {
    use studypal_harness::llm::{Effort, Message, Reasoning, Usage};
    use studypal_harness::{agent::events::TurnStatus, runtime::turn::TurnReport};
    let (_dir, db) = database().await;
    db.import(
        vec![chat("a", json!([{"role":"user","text":"read"}]))],
        vec![],
    )
    .await
    .unwrap();
    let anchor = db
        .store
        .read(|c| Ok(read_rows(c, "a")?[0].anchor.clone()))
        .unwrap();
    let active = turn::Active {
        vectors: db.vectors.clone(),
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        has_pdf: false,
        revision: 0,
        chat: "a".into(),
        anchor: anchor.clone(),
        settings: turn::Settings {
            model: "deepseek-flash".into(),
            effort: Some(Effort::High),
        },
    };
    let mut options = crate::options::Options {
        turn: Some(active.clone()),
        ..Default::default()
    };
    assert_eq!(
        crate::tutor_turn::selection(&options).unwrap().reasoning,
        Reasoning::Effort(Effort::High)
    );
    options.apis.chat.url = "https://example.invalid".into();
    assert!(!crate::tutor_turn::selection(&options)
        .unwrap()
        .reasoning
        .enabled());
    let report = TurnReport {
        turn_id: "stream".into(),
        status: TurnStatus::Completed,
        ledgers: vec![],
        usage: Usage {
            reasoning: 9,
            ..Default::default()
        },
        messages: vec![Message::Assistant {
            reasoning_content: "original".into(),
            content: Some("answer".into()),
            tool_calls: vec![],
        }],
    };
    active
        .record(
            &report,
            "deepseek-flash",
            17,
            Default::default(),
            json!([]),
            turn::Visible {
                question: "read".into(),
                answer: "visible".into(),
            },
        )
        .await
        .unwrap();
    db.save(
        serde_json::from_value(json!({"id":"a","title":"a","updated":43,"create":false,
            "changes":[{
                "id":"answer","anchor":anchor,
                "message":{"role":"assistant","text":"visible"}
            }]
        }))
        .unwrap(),
    )
    .await
    .unwrap();
    db.store
        .read(|c| {
            let turns = context::history(c, &db.files, "a")?;
            assert_eq!(turns[0].answer, "visible");
            assert_eq!(turns[0].replay, report.messages);
            assert_eq!(
                c.query_row(
                    "SELECT thinking_tokens FROM turns WHERE runtime_id='stream'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                9
            );
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn checkpoint_preserves_original_and_scopes_results() {
    use studypal_harness::{
        agent::context::AnsweredTurn,
        llm::{catalog::*, *},
        registry::tool::{CallInfo, ResultStore},
        testing::{FakeProvider, Script},
    };
    let (_dir, db) = database().await;
    db.import(
        vec![
            chat(
                "A",
                json!([{"role":"user","text":"Q"},{"role":"assistant","text":"original"}]),
            ),
            chat("B", json!([])),
        ],
        vec![],
    )
    .await
    .unwrap();
    let active = turn::Active {
        vectors: db.vectors.clone(),
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        has_pdf: false,
        revision: 0,
        chat: "A".into(),
        anchor: "1".into(),
        settings: Default::default(),
    };
    let other = turn::Active {
        chat: "B".into(),
        ..active.clone()
    };
    let call = CallInfo {
        conversation_id: "A".into(),
        turn_id: "1".into(),
        call_id: "c".into(),
        tool: "read_pdf".into(),
    };
    let id = active.save(&call, &"例".repeat(8100)).await.unwrap();
    assert!(other.load(&id).await.unwrap().is_none());
    let read = compact::ReadTurns::new(active.clone());
    assert_eq!(
        read.fetch(&json!({"id":id,"offset":8000}))
            .await
            .unwrap()
            .content,
        "例".repeat(100)
    );
    let mut model = select_for_settings(
        &ChatSettings::default(),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap();
    model.reasoning = Reasoning::Effort(Effort::High);
    let turns: Vec<_> = (1..=120)
        .map(|seq| AnsweredTurn {
            seq,
            page_id: 0,
            question: "复习".repeat(1500),
            answer: "代数".into(),
            attachments: vec![],
            replay: vec![
                Message::Assistant {
                    reasoning_content: "private-reasoning".into(),
                    tool_calls: vec![],
                    content: Some("done".into()),
                },
                Message::Tool {
                    call_id: "t".into(),
                    content: "result".into(),
                },
            ],
        })
        .collect();
    let good = json!({
        "goal":{"seq":1,"text":"代数"},
        "student_state":{"seq":2,"text":"复习"},
        "open":[],"resolved":[],"attempts":[],"quotes":[],"refs":[]
    });
    let fake = FakeProvider::with([Script::answer("{}"), Script::answer(&good.to_string())]);
    let cancel = Default::default();
    let first = active.plan(&fake, &model, &turns, 256000, &cancel).await;
    assert!(first.outcome.unwrap().1 && first.history.len() < turns.len());
    let plan = active.plan(&fake, &model, &turns, 256000, &cancel).await;
    assert!(!plan.outcome.unwrap().1 && plan.history.len() >= 4);
    assert_eq!(plan.extras.checkpoint.len(), 1);
    assert!(fake.requests().iter().all(|r| r.purpose == Purpose::Compact
        && !format!("{:?}", r.messages).contains("private-reasoning")));
    assert!(read
        .fetch(&json!({"seq":1}))
        .await
        .unwrap()
        .content
        .contains("original"));
    assert!(compact::ReadTurns::new(other)
        .fetch(&json!({"seq":1}))
        .await
        .is_none());
}

#[tokio::test]
async fn remember_validates_quotes_after_width_spacing_and_punctuation_folding() {
    use studypal_harness::registry::tool::{MemoryResults, ToolContext};
    let (_dir, db) = database().await;
    db.import(vec![chat("test", json!([]))], vec![])
        .await
        .unwrap();
    let active = turn::Active {
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        vectors: db.vectors.clone(),
        has_pdf: false,
        revision: 0,
        chat: "test".into(),
        anchor: "s".into(),
        settings: Default::default(),
    };
    let ctx = ToolContext::new(
        "test",
        "1",
        Arc::new(|_| {}),
        Default::default(),
        Arc::new(MemoryResults::default()),
    );
    for (question, quote) in [
        ("请记住：期末数学考到 120 分以上", "期末数学考到120分以上"),
        ("请记住期末英语考到110分以上", "期末英语考到 110 分以上"),
        ("请记住，我每周复习３次！", "我每周，复习3次。"),
    ] {
        let tool = &recall::tools(&active, question)[1];
        assert!(tool.call(&ctx, json!({"text":quote})).await.is_ok());
    }
    for (question, quote) in [
        ("请记住：目标是100分", "目标是110分"),
        ("请记住：目标是九十六分", "目标是97分"),
        ("请记住：目标是196分", "96分"),
        ("请记住：目标是九十六分", "成绩是96分"),
        ("请记住语文", "！"),
        ("请记住：", "请记住："),
        ("请记住：我喜欢复习", "麻烦记下我喜欢复习"),
        ("不 要 记住：复习历史", "复习历史"),
    ] {
        let tool = &recall::tools(&active, question)[1];
        assert!(!tool.call(&ctx, json!({"text":quote})).await.is_ok());
    }
    let original = "数据结构课程期末考试的目标分数，我决定上调到九十六分。";
    let command = format!("请记住：{original}");
    let save = &recall::tools(&active, &command)[1];
    let result = save
        .call(&ctx, json!({"text":original.replace("九十六","96")}))
        .await;
    assert!(result.is_ok());
    assert!(!result.content.contains(original));
    let receipt = result.receipt.unwrap();
    assert!(receipt.complete);
    assert_eq!(receipt.text, format!("已保存「{original}」。"));
    let id = result.card.unwrap().data["id"].as_str().unwrap().to_owned();
    let row = db
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT text, quote_start, quote_end FROM memory_items m
             JOIN memory_remembered r ON m.id=r.item_id WHERE m.id=?",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )?)
        })
        .unwrap();
    use studypal_harness::modules::memory::write::key;
    assert_eq!(
        row,
        (
            original.into(),
            key("请记住").len() as i64,
            key(&command).len() as i64
        )
    );
}

#[tokio::test]
async fn remember_cleans_only_verified_wake_prefix_and_rejects_a_second_request() {
    use studypal_harness::registry::tool::{MemoryResults, ToolContext, ToolError};
    let (_dir, db) = database().await;
    db.import(vec![chat("test", json!([]))], vec![])
        .await
        .unwrap();
    let mut active = turn::Active {
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        vectors: db.vectors.clone(),
        has_pdf: false,
        revision: 0,
        chat: "test".into(),
        anchor: "voice".into(),
        settings: Default::default(),
    };
    let ctx = ToolContext::new(
        "test",
        "1",
        Arc::new(|_| {}),
        Default::default(),
        Arc::new(MemoryResults::default()),
    );
    let names = ["小派".to_string()];
    let voice = "小派，小潘，老师，请记住，我做几何题总忘记画辅助线";
    let speech = recall::for_turn(&active, voice, &names, None);
    // Changing the original address is not a verbatim quote, even if
    // that address would have been removed after verification.
    let invalid = speech[1]
        .call(&ctx, json!({"text":voice.replace("小潘","小派")}))
        .await;
    assert!(matches!(invalid.error, Some(ToolError::InvalidArgs(_))));
    assert!(invalid.content.contains("重新调用"));
    assert!(speech[1].call(&ctx, json!({"text":voice})).await.is_ok());
    active.anchor = "mixed".into();
    let mixed = "请记住：我周末不学习，另外第 3 题怎么做？……";
    let tool = &recall::tools(&active, mixed)[1];
    for bad in [mixed, "我周末不学习，另外第3题怎么做", "第3题怎么做"] {
        let rejected = tool.call(&ctx, json!({"text":bad})).await;
        assert!(matches!(rejected.error, Some(ToolError::InvalidArgs(_))));
        assert!(rejected.content.contains("重新调用"));
    }
    let saved = tool.call(&ctx, json!({"text":"我周末不学习"})).await;
    assert!(saved.is_ok());
    let receipt = saved.receipt.unwrap();
    assert!(!receipt.complete);
    assert_eq!(receipt.text, "已保存「我周末不学习」。");
    let rows = db
        .store
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT text, quote_start, quote_end FROM memory_items m
                 JOIN memory_remembered r ON m.id=r.item_id ORDER BY m.rowid",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap();
    use studypal_harness::modules::memory::write::key;
    assert_eq!(
        rows,
        [
            (
                "我做几何题总忘记画辅助线".into(),
                0,
                key(voice).len() as i64
            ),
            (
                "我周末不学习".into(),
                key("请记住").len() as i64,
                key("请记住我周末不学习").len() as i64
            ),
        ]
    );
}

#[tokio::test]
async fn remember_after_deletion_and_repeated_confirmation_use_one_active_fact() {
    use studypal_harness::registry::tool::{MemoryResults, ToolContext};
    let (_dir, db) = database().await;
    db.import(vec![chat("test", json!([]))], vec![])
        .await
        .unwrap();
    let mut active = turn::Active {
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        vectors: db.vectors.clone(),
        has_pdf: false,
        revision: 0,
        chat: "test".into(),
        anchor: "seed".into(),
        settings: Default::default(),
    };
    let ctx = ToolContext::new(
        "test",
        "1",
        Arc::new(|_| {}),
        Default::default(),
        Arc::new(MemoryResults::default()),
    );
    let goal = "物理考到 95 分";
    let tools = recall::tools(&active, "请记住：物理考到 95 分");
    let first = tools[1].call(&ctx, json!({"text":goal})).await;
    let old = first.card.unwrap().data["id"].clone();
    let forget = recall::tools(&active, "请忘掉这个目标");
    let removed = forget[2].call(&ctx, json!({"id":old})).await;
    assert!(removed.is_ok());

    for q in [
        "记住：我晚上八点以后不学习",
        "帮我记一下，物理考到 100 分",
        "麻烦记下：物理考到 95 分",
        "Remember, blue notebook",
    ] {
        active.anchor = new_id();
        let r = recall::tools(&active, q)[1]
            .call(&ctx, json!({"text":q}))
            .await;
        assert!(r.is_ok());
        if q.starts_with("Remember") {
            assert_eq!(r.receipt.unwrap().text, "Saved “blue notebook”.");
        }
        assert_ne!(r.card.unwrap().data["id"], old);
    }
    assert!(forget[2]
        .undo(&ctx, &removed.undo_token.unwrap())
        .await
        .is_err());
    db.store
        .write(|tx| {
            tx.execute(
                "INSERT INTO memory_items(id,text,type,sources,valid_from,created_at,updated_at)
             VALUES('legacy','请记住：我周末看书。','note','[1]',1,1,1)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    active.anchor = new_id();
    let existing = recall::tools(&active, "请记住：我周末看书。")[1]
        .call(&ctx, json!({"text":"我周末看书"}))
        .await;
    assert_eq!(
        existing.content,
        "这条之前已经记着了，没有重复保存。编号：legacy"
    );
    let receipt = existing.receipt.unwrap();
    assert!(receipt.complete);
    assert_eq!(
        receipt.text,
        "保留的原记录是「请记住：我周末看书。」。没有另存新内容。"
    );
    assert!(existing.undo_token.is_none());
    let mut id = Value::Null;
    for (i, q) in [
        "请记住：我每周六上午复习 2 小时导数。",
        "记住，我每周六上午复习２小时导数",
        "帮我记一下：我每周六上午复习 2 小时导数。",
    ]
    .into_iter()
    .enumerate()
    {
        active.anchor = new_id();
        let result = recall::tools(&active, q)[1]
            .call(&ctx, json!({"text":q}))
            .await;
        assert!(result.is_ok());
        let card = result.card.unwrap().data;
        if i == 0 {
            id = card["id"].clone();
            assert!(result.undo_token.is_some());
        } else {
            assert_eq!(id, card["id"]);
            assert_eq!(card["existing"], true);
            assert_eq!(
                result.receipt.unwrap().text,
                "保留的原记录是「我每周六上午复习 2 小时导数。」。没有另存新内容。"
            );
            assert_eq!(
                result.content,
                format!(
                    "这条之前已经记着了，没有重复保存。编号：{}",
                    id.as_str().unwrap()
                )
            );
            assert!(result.undo_token.is_none() && card.get("undo_token").is_none());
        }
    }
    db.store
        .read(|c| {
            let mut stmt =
                c.prepare("SELECT text FROM memory_items WHERE status='active' ORDER BY rowid")?;
            let values = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(
                values,
                [
                    "我晚上八点以后不学习",
                    "物理考到 100 分",
                    goal,
                    "blue notebook",
                    "请记住：我周末看书。",
                    "我每周六上午复习 2 小时导数。"
                ]
            );
            assert_eq!(
                c.query_row(
                    "SELECT count(*) FROM memory_remembered WHERE item_id=?",
                    [id.as_str().unwrap()],
                    |r| r.get::<_, i64>(0)
                )?,
                3
            );
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn memory_tools_require_intent_undo_and_respect_the_switch() {
    use studypal_harness::registry::tool::{MemoryResults, ToolContext};
    let (_dir, db) = database().await;
    db.import(vec![chat("test", json!([]))], vec![])
        .await
        .unwrap();
    let active = turn::Active {
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        vectors: db.vectors.clone(),
        has_pdf: false,
        revision: 0,
        chat: "test".into(),
        anchor: "s".into(),
        settings: Default::default(),
    };
    let tools = recall::tools(&active, "记住我喜欢代数");
    let ctx = ToolContext::new(
        "test",
        "1",
        Arc::new(|_| {}),
        Default::default(),
        Arc::new(MemoryResults::default()),
    );
    assert!(!tools[1]
        .call(&ctx, json!({"text":"喜欢几何"}))
        .await
        .is_ok());
    let result = tools[1].call(&ctx, json!({"text":"我喜欢代数"})).await;
    let id = result.card.unwrap().data["id"].clone();
    assert!(tools[0]
        .call(&ctx, json!({"query":"代数"}))
        .await
        .content
        .contains("代数"));
    assert!(!tools[2].call(&ctx, json!({"id":id})).await.is_ok());
    let forget = recall::tools(&active, "请忘掉这个偏好");
    let deleted = forget[2].call(&ctx, json!({"id":id})).await;
    assert!(!tools[0]
        .call(&ctx, json!({"query":"代数"}))
        .await
        .content
        .contains("代数"));
    forget[2]
        .undo(&ctx, &deleted.undo_token.unwrap())
        .await
        .unwrap();
    assert!(tools[0]
        .call(&ctx, json!({"query":"代数"}))
        .await
        .content
        .contains("代数"));
    let next = recall::tools(&active, "记住下周有考试");
    let second = next[1].call(&ctx, json!({"text":"下周有考试"})).await;
    next[1]
        .undo(&ctx, &second.undo_token.unwrap())
        .await
        .unwrap();
    db.store
        .write(|tx| {
            use studypal_harness::modules::memory::{retrieval, vectors};
            let project = default_project(tx)?;
            let board = || {
                retrieval::board(
                    tx,
                    &vectors::Flat::default(),
                    &retrieval::Query {
                        project: &project,
                        now: now_ms(),
                        budget: u64::MAX,
                        ..Default::default()
                    },
                )
            };
            assert_eq!(board()?.entries.len(), 1);
            tx.execute("UPDATE memory_items SET valid_to=0", [])?;
            assert!(board()?.entries.is_empty());
            tx.execute(
                "INSERT INTO settings_kv VALUES('memory.enabled','false')",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(tools[0]
        .call(&ctx, json!({"query":"代数"}))
        .await
        .content
        .is_empty());
    let disabled = next[1].call(&ctx, json!({"text":"下周有考试"})).await;
    assert!(!disabled.is_ok());
    assert!(disabled.receipt.is_none());
}

#[tokio::test]
async fn tool_bridge_reports_titles_duration_and_safe_previews() {
    use crate::tutor_turn::{run, selection, TutorTurn};
    use studypal_harness::{
        channels::scene::Scene,
        registry::capability::Kind,
        testing::{FakeProvider, Script},
    };
    let (_dir, db) = database().await;
    db.import(vec![chat("a", json!([]))], vec![]).await.unwrap();
    let active = turn::Active {
        vectors: db.vectors.clone(),
        store: db.store.clone(),
        files: db.files.clone(),
        staging: db.staging.clone(),
        has_pdf: false,
        revision: 0,
        chat: "a".into(),
        anchor: "question".into(),
        settings: Default::default(),
    };
    let options = crate::options::Options {
        turn: Some(active),
        ..Default::default()
    };
    let model = selection(&options).unwrap();
    let provider = FakeProvider::with([
        Script::call(
            "call",
            "search_memory",
            r#"{"query":"https://private.invalid"}"#,
        ),
        Script::answer(r#"{"sentences":[{"display":"完成","speech":"完成"}]}"#),
    ]);
    let events = Arc::new(std::sync::Mutex::new(vec![]));
    let observed = events.clone();
    let input = TutorTurn {
        options: &options,
        kind: Kind::Text,
        conversation: "a",
        question: "查一下",
        scene: &Scene::default(),
        history: &[],
        voice: None,
        started: std::time::Instant::now(),
        offset_ms: 0,
    };
    run(
        &provider,
        &model,
        input,
        Arc::new(move |name, v| {
            if name.starts_with("tool_") {
                observed.lock().unwrap().push((name.to_string(), v))
            }
        }),
        None,
        &Default::default(),
    )
    .await
    .unwrap();
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].1["title"], "搜索学习记忆");
    assert_eq!(events[1].1["ok"], true);
    assert!(events[1].1["ms"].is_number());
    assert!(!format!("{events:?}").contains("private"));
}

#[tokio::test]
async fn immediate_next_live_question_sees_only_the_captions_already_delivered() {
    use studypal_harness::{agent::events::TurnStatus, runtime::turn::TurnReport};
    let (_dir, db) = database().await;
    db.save(
        serde_json::from_value(json!({
            "id":"live", "title":"课堂", "live":true, "create":true,
            "updated":1, "changes":[], "files":[]
        }))
        .unwrap(),
    )
    .await
    .unwrap();
    let handle = Database {
        opening: futures_util::future::ready(Ok(db.clone())).boxed().shared(),
    };
    let mut report = TurnReport {
        turn_id: "first".into(),
        status: TurnStatus::Completed,
        ledgers: vec![],
        usage: Default::default(),
        messages: vec![],
    };
    // Intentionally omit all saves of the interface for both turns.
    let first = handle.bind("live", "q1".into()).await.unwrap();
    first
        .record(
            &report,
            "model",
            0,
            Default::default(),
            json!([]),
            turn::Visible {
                question: "三加四？".into(),
                answer: "七。".into(),
            },
        )
        .await
        .unwrap();
    let second = handle.bind("live", "q2".into()).await.unwrap();
    let prior = handle.history("live").await.unwrap();
    assert_eq!(prior.len(), 1);
    assert_eq!(prior[0].question, "三加四？");
    assert_eq!(prior[0].answer, "七。");
    report.status = TurnStatus::Cancelled;
    report.turn_id = "second".into();
    second
        .record(
            &report,
            "model",
            0,
            Default::default(),
            json!([]),
            turn::Visible {
                question: "再加三呢？".into(),
                answer: "请先".into(),
            },
        )
        .await
        .unwrap();
    let prior = handle.history("live").await.unwrap();
    assert_eq!(prior.len(), 2);
    assert_eq!(prior[1].answer, "请先");
    assert!(prior[1].replay.is_empty());
    // Late UI updates must not move this turn past an episode boundary.
    let finished = || {
        db.store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT finished_at FROM turns WHERE runtime_id='first'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap()
    };
    let before = finished();
    // A delayed partial save from the UI must not truncate a completed answer.
    db.save(
        serde_json::from_value(json!({
            "id":"live","title":"课堂","updated":2,"create":false,
            "changes":[{"id":"a1","anchor":"q1","message":{"role":"assistant","text":"七"}}]
        }))
        .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(finished(), before);
    assert_eq!(handle.history("live").await.unwrap()[0].answer, "七。");
}
