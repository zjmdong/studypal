//! Answer-only regression on isolated H-104 synthetic snapshots. Each row
//! describes a single database after the original writer finished. No answer,
//! expectation, source conversation or user profile is sent as chat history.
//! Use only synthetic inputs. Run this test alone, once per external
//! <split>-input.json, with the standard paid-test key and pinned E5 fixture.
use super::*;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Question {
    role: String,
    text: String,
}

#[derive(Deserialize)]
struct Saved {
    id: String,
    text: String,
    kind: String,
    tags: Vec<String>,
    sources: Vec<String>,
    scope: String,
    created_at: i64,
    updated_at: i64,
    valid_to: Option<i64>,
    status: String,
    successor: Option<String>,
}

#[derive(Deserialize)]
struct Snapshot {
    split: String,
    case: String,
    line: usize,
    round: usize,
    episode: Option<String>,
    items: Vec<Saved>,
    questions: Vec<Question>,
}

fn inputs() -> Result<Vec<Arc<Snapshot>>> {
    let path = PathBuf::from(std::env::var("STUDYPAL_REPLAY_INPUT")?);
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    ensure!(path.is_absolute() && !path.canonicalize()?.starts_with(workspace));
    let snapshots: Vec<Snapshot> = serde_json::from_slice(&std::fs::read(&path)?)?;
    let split = &snapshots.first().context("no replay cases")?.split;
    let (n, questions) = match split.as_str() {
        "holdout" | "holdout_v2" => (180, 270),
        "holdout_v3" => (180, 300),
        "holdout_v4" => (123, 246),
        "holdout_v6" => (135, 270),
        "coexist" => (81, 81),
        _ => anyhow::bail!("unknown replay split"),
    };
    ensure!(path.ends_with(format!("{split}-input.json")));
    ensure!(snapshots.len() == n);
    ensure!(snapshots.iter().map(|x| x.questions.len()).sum::<usize>() == questions);
    for (i, s) in snapshots.iter().enumerate() {
        ensure!(&s.split == split && s.line == i + 1 && (1..=3).contains(&s.round));
        ensure!((1..=20).contains(&s.items.len()) && (1..=3).contains(&s.questions.len()));
        ensure!(s
            .questions
            .iter()
            .all(|q| !q.text.is_empty() && q.text.chars().count() <= 180));
    }
    Ok(snapshots.into_iter().map(Arc::new).collect())
}

async fn restore(active: &Active, s: Arc<Snapshot>) -> Result<()> {
    let sources: Vec<_> = s
        .items
        .iter()
        .flat_map(|item| item.sources.iter())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|id| Source {
            id: id.clone(),
            text: String::new(),
        })
        .collect();
    ensure!(!sources.is_empty());
    seed(active, "study", &sources).await?;
    let chat = active.chat.clone();
    let n = s.items.len() + usize::from(s.episode.is_some());
    let now = now_ms();
    active.store.write(move |tx| {
        for item in &s.items {
            tx.execute(
                "INSERT INTO memory_items(id,text,type,scope,tags,sources,created_at,updated_at,valid_from,valid_to,status)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?7,?9,?10)",
                params![
                    item.id, item.text, item.kind, item.scope, json!(item.tags).to_string(),
                    json!(item.sources).to_string(), item.created_at, item.updated_at,
                    item.valid_to, item.status,
                ],
            )?;
            if item.status == "active" {
                fts::index(tx, "item", &item.id, &format!("{} {}", item.text, item.tags.join(" ")))?;
            }
        }
        // Install links only after all referenced rows exist.
        for item in &s.items {
            if let Some(next) = &item.successor {
                tx.execute(
                    "UPDATE memory_items SET superseded_by=?1 WHERE id=?2",
                    params![next, item.id],
                )?;
            }
        }
        if let Some(topic) = &s.episode {
            let id = new_id();
            let summary = json!({
                "topic":topic, "summary":"小派认为学习安排的记录相互矛盾。", "key_points":[],
                "open":["需要学生确认，只能选一天。"], "sources":[sources[0].id]
            }).to_string();
            tx.execute(
                "INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                 VALUES(?1,?2,'study',?3,?4,?5)",
                params![id, chat, now - 2000, now - 1000, summary],
            )?;
            fts::index(tx, "episode", &id, topic)?;
        }
        Ok(())
    }).await?;
    let model = super::super::super::current().context("missing E5")?;
    let (store, index) = (active.store.clone(), active.vectors.clone());
    ensure!(
        tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await?? == n
    );
    Ok(())
}

async fn respond(ev: &Evaluation, s: Arc<Snapshot>) -> Result<Value> {
    let (_dir, mut active) = isolated().await?;
    restore(&active, s.clone()).await?;
    let before = items(&active)?;
    let mut answers = Vec::new();
    let meter = Meter {
        provider: &ev.provider,
        calls: Default::default(),
    };
    for question in &s.questions {
        fresh(&mut active).await?;
        let turn = Turn {
            id: new_id(),
            user: question.text.clone(),
            project: "study".into(),
            week: 1,
            explicit: false,
        };
        let reply = explicit_in(&meter, &ev.selection, &turn, &active).await?;
        let mut calls = vec![];
        meter.collect(&question.role, &mut calls);
        answers.push(json!({"role":question.role,"chat":active.chat,"reply":reply,"calls":calls}));
    }
    Ok(json!({"items":before,"answers":answers}))
}

#[tokio::test]
#[ignore = "paid synthetic H-104 answer replay; set STUDYPAL_REPLAY_INPUT and a fresh STUDYPAL_REPLAY_RESULTS"]
async fn memory_board_replay_deepseek() -> Result<()> {
    let data = inputs()?;
    let ev = live_evaluation("STUDYPAL_REPLAY_RESULTS")?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let (data, ev) = (&data, &ev);
    let run = |round| async move {
        for s in data.iter().filter(|s| s.round == round) {
            let mut out = respond(ev, s.clone())
                .await
                .unwrap_or_else(|_| json!({"error":"replay_failed"}));
            out["split"] = json!(s.split);
            out["case"] = json!(s.case);
            out["line"] = json!(s.line);
            ev.record(round, "board_replay", out)?;
        }
        Ok(())
    };
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, run)
        .await
}
