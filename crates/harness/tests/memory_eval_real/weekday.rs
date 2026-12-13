//! Schedule and equal-value trials. All facts, including the first, must go
//! through the real tutor. No preloaded rows or previous chat history.
use super::*;

#[derive(Deserialize)]
struct Schedule {
    id: String,
    category: String,
    turns: Vec<String>,
    ask: String,
    // For equal-value cases the second question asks about the other object.
    day_ask: String,
}

fn schedules(split: &str) -> Result<Vec<Schedule>> {
    let (data, prefix, groups) = match split {
        "holdout_v4" => (
            include_str!("holdout_v4.json"),
            'w',
            &[
                ("plain", 16),
                ("additional", 5),
                ("explicit", 10),
                ("natural", 5),
                ("once", 5),
            ][..],
        ),
        "holdout_v5" | "holdout_v6" => (
            if split == "holdout_v5" {
                include_str!("holdout_v5.json")
            } else {
                include_str!("holdout_v6.json")
            },
            if split == "holdout_v5" { 'u' } else { 'n' },
            &[
                ("plain", 20),
                ("explicit", 8),
                ("natural", 7),
                ("distinct", 10),
            ][..],
        ),
        _ => anyhow::bail!("unknown schedule split"),
    };
    let cases: Vec<Schedule> = serde_json::from_str(data)?;
    ensure!(cases.len() == groups.iter().map(|(_, n)| *n).sum::<usize>());
    for (i, case) in cases.iter().enumerate() {
        ensure!(case.id == format!("{prefix}{:02}", i + 1));
        ensure!(case.turns.len() == if split == "holdout_v4" && i < 2 { 3 } else { 2 });
        ensure!(case.turns.iter().all(|s| !s.trim().is_empty()));
        ensure!(!case.ask.trim().is_empty() && !case.day_ask.trim().is_empty());
    }
    for &(category, count) in groups {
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

async fn run_suite(split: &str, output: &str) -> Result<()> {
    let path = PathBuf::from(std::env::var(output)?);
    let expected = format!("{split}-after.jsonl");
    ensure!(path.file_name().and_then(|n| n.to_str()) == Some(expected.as_str()));
    ensure!(!path.try_exists()?, "{split} result already exists");
    let cases = schedules(split)?;
    // live_evaluation also opens with create_new to exclude racing writers.
    let ev = live_evaluation(output)?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let (cases, ev) = (&cases, &ev);
    let run = |round| async move {
        for case in cases {
            let mut row = json!({
                "case":case.id, "category":case.category,
                "split":split, "version":"after"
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

#[tokio::test]
#[ignore = "paid schedule regression, requires a new external STUDYPAL_WEEKDAY_RESULTS path"]
async fn memory_weekday_deepseek() -> Result<()> {
    run_suite("holdout_v4", "STUDYPAL_WEEKDAY_RESULTS").await
}

#[tokio::test]
#[ignore = "paid final holdout, requires a new external STUDYPAL_V5_RESULTS path"]
async fn memory_holdout_v5_deepseek() -> Result<()> {
    run_suite("holdout_v5", "STUDYPAL_V5_RESULTS").await
}

#[tokio::test]
#[ignore = "paid follow-up holdout, requires a new external STUDYPAL_V6_RESULTS path"]
async fn memory_holdout_v6_deepseek() -> Result<()> {
    run_suite("holdout_v6", "STUDYPAL_V6_RESULTS").await
}
