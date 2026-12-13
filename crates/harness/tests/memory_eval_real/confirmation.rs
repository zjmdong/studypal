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
