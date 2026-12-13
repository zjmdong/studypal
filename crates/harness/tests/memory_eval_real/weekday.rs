//! Frozen schedule holdout. All facts, including the first, must go through
//! the real tutor. No preloaded rows or previous chat history supply answers.
use super::*;

#[derive(Deserialize)]
struct Schedule {
    id: String,
    category: String,
    turns: Vec<String>,
    ask: String,
    day_ask: String,
}

fn schedules() -> Result<Vec<Schedule>> {
    let cases: Vec<Schedule> = serde_json::from_str(include_str!("holdout_v4.json"))?;
    ensure!(cases.len() == 41);
    for (i, case) in cases.iter().enumerate() {
        ensure!(case.id == format!("w{:02}", i + 1));
        ensure!(case.turns.len() == if i < 2 { 3 } else { 2 });
        ensure!(!case.ask.trim().is_empty() && !case.day_ask.trim().is_empty());
    }
    for (category, count) in [
        ("plain", 16),
        ("additional", 5),
        ("explicit", 10),
        ("natural", 5),
        ("once", 5),
    ] {
        ensure!(cases.iter().filter(|c| c.category == category).count() == count);
    }
    Ok(cases)
}

async fn conversation(
    ev: &Evaluation,
    active: &mut Active,
    user: &str,
    save: bool,
) -> Result<Value> {
    fresh(active).await?;
    let turn = Turn {
        id: new_id(),
        week: 1,
        project: "study".into(),
        user: user.into(),
        explicit: save,
    };
    let meter = Meter {
        provider: &ev.provider,
        calls: Default::default(),
    };
    let trace = pairs::Trace::new(&meter);
    let mut calls = vec![];
    let before = save.then(|| items(active)).transpose()?;
    let mut row = explicit_in(&trace, &ev.selection, &turn, active).await?;
    meter.collect(if save { "command" } else { "reply" }, &mut calls);
    row["chat"] = json!(active.chat);
    row["user"] = json!(user);
    if let Some(before) = before {
        // A later background write must not conceal a missing tool save.
        let immediate = row["items"].take();
        let source = current_source(active).await?;
        let applied = writer(active, &trace, &CancellationToken::new())
            .extract(&[Source {
                id: source.clone(),
                text: user.into(),
            }])
            .await
            .ok();
        meter.collect("extract", &mut calls);
        row["source"] = json!(source);
        row["before"] = json!(before);
        row["immediate"] = immediate;
        row["applied"] = json!(applied);
        row["items"] = json!(items(active)?);
    }
    row["calls"] = json!(calls);
    row["trace"] = json!(trace.take());
    Ok(row)
}

async fn evaluate(ev: &Evaluation, case: &Schedule, row: &mut Value) -> Result<()> {
    let (_dir, mut active) = isolated().await?;
    row["commands"] = Value::Array(Vec::with_capacity(case.turns.len()));
    let commands = row["commands"].as_array_mut().context("command list")?;
    for user in &case.turns {
        commands.push(conversation(ev, &mut active, user, true).await?);
    }
    row["items"] = json!(items(&active)?);
    row["reply"] = conversation(ev, &mut active, &case.ask, false).await?;
    row["day_reply"] = conversation(ev, &mut active, &case.day_ask, false).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "paid final holdout, requires a new external STUDYPAL_WEEKDAY_RESULTS path"]
async fn memory_weekday_deepseek() -> Result<()> {
    const OUTPUT: &str = "STUDYPAL_WEEKDAY_RESULTS";
    let path = PathBuf::from(std::env::var(OUTPUT)?);
    ensure!(path.file_name().and_then(|n| n.to_str()) == Some("holdout_v4-after.jsonl"));
    ensure!(!path.try_exists()?, "holdout_v4 result already exists");
    let cases = schedules()?;
    // live_evaluation also opens with create_new to exclude racing writers.
    let ev = live_evaluation(OUTPUT)?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let (cases, ev) = (&cases, &ev);
    let run = |round| async move {
        for case in cases {
            let mut row = json!({
                "case":case.id, "category":case.category,
                "split":"holdout_v4", "version":"after"
            });
            if evaluate(ev, case, &mut row).await.is_err() {
                // Keep failed trials in the denominator, never log an error body.
                row["error"] = json!("trial_failed");
            }
            ev.record(round, "weekday", row)?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}
