//! One paid batch, with independent databases and chats. Only the raw texts
//! and questions are deserialized. Reference answers never reach the tutor.
use super::*;
use chrono::{NaiveDate, TimeZone};

#[derive(Deserialize)]
struct Grid {
    items: Vec<Note>,
    questions: Vec<Question>,
}

#[derive(Deserialize)]
struct Note {
    id: String,
    text: String,
}

#[derive(Deserialize)]
struct Question {
    id: String,
    kind: String,
    ask: String,
    date: String,
}

fn noon(date: &str) -> Result<i64> {
    let time = NaiveDate::parse_from_str(date, "%Y-%m-%d")?
        .and_hms_opt(12, 0, 0)
        .context("invalid local noon")?;
    Ok(chrono::Local
        .from_local_datetime(&time)
        .single()
        .context("ambiguous local noon")?
        .timestamp_millis())
}

async fn answer(ev: &Evaluation, grid: Arc<Grid>, q: &Question) -> Result<Value> {
    let (_dir, mut active) = isolated().await?;
    let sources: Vec<_> = grid
        .items
        .iter()
        .map(|n| Source {
            id: format!("source-{}", n.id),
            text: String::new(),
        })
        .collect();
    seed(&active, "study", &sources).await?;
    // Keep the board byte-identical for both calendar dates.
    let base = noon("2026-12-01")?;
    active.store.write(move |tx| {
        for (i, note) in grid.items.iter().enumerate() {
            let at = base + i as i64 * 60_000;
            tx.execute(
                "INSERT INTO memory_items(id,type,text,scope,sources,created_at,updated_at,valid_from)
                 VALUES(?1,'note',?2,'project:study',json_array(?3),?4,?4,?4)",
                params![note.id, note.text, sources[i].id, at],
            )?;
            fts::index(tx, "item", &note.id, &note.text)?;
        }
        Ok(())
    }).await?;
    let model = super::super::super::current().context("missing E5")?;
    let (store, index) = (active.store.clone(), active.vectors.clone());
    ensure!(
        tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await?? == 15
    );
    fresh(&mut active).await?;
    let before = items(&active)?;
    let turn = Turn {
        id: new_id(),
        user: q.ask.clone(),
        project: "study".into(),
        week: 1,
        explicit: false,
    };
    let meter = Meter {
        provider: &ev.provider,
        calls: Default::default(),
    };
    let reply = crate::conversations::recall::TEST_NOW
        .scope(
            noon(&q.date)?,
            explicit_in(&meter, &ev.selection, &turn, &active),
        )
        .await?;
    let mut calls = vec![];
    meter.collect(&q.kind, &mut calls);
    Ok(
        json!({"chat":active.chat,"calls":calls,"completed":reply["completed"],
        "events":reply["events"],"elapsed_ms":reply["elapsed_ms"],"unchanged":items(&active)?==before}),
    )
}

#[tokio::test]
#[ignore = "paid synthetic agenda grid, set STUDYPAL_AGENDA_GRID_RESULTS to a fresh external path"]
async fn memory_agenda_grid_deepseek() -> Result<()> {
    let grid: Arc<Grid> = Arc::new(serde_json::from_str(include_str!("agenda_grid.json"))?);
    ensure!(grid.items.len() == 15 && grid.questions.len() == 41);
    let ev = live_evaluation("STUDYPAL_AGENDA_GRID_RESULTS")?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let (ev, grid) = (&ev, &grid);
    let run = |round| async move {
        for q in &grid.questions {
            let mut row = answer(ev, Arc::clone(grid), q)
                .await
                .unwrap_or_else(|_| json!({"error":"trial_failed"}));
            row["case"] = json!(q.id);
            row["kind"] = json!(q.kind);
            row["date"] = json!(q.date);
            row["ask"] = json!(q.ask);
            ev.record(round, "agenda_grid", row)?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}
