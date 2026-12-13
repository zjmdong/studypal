//! Final frozen crowded-board evaluation. Only synthetic student inputs are
//! sent. The reference answers are deliberately absent from the input types.
use super::*;
use studypal_harness::{
    agent::devlog::DevLog,
    registry::tool::{MemoryResults, ToolContext},
};

#[derive(Deserialize)]
struct Fixture {
    r03f: Student,
    scenes: Vec<Student>,
    overflow: Vec<Student>,
}
#[derive(Deserialize)]
struct Student {
    id: String,
    items: Vec<Item>,
    #[serde(default)]
    episodes: Vec<Episode>,
    #[serde(default)]
    questions: Vec<Question>,
    ask: Option<String>,
}
#[derive(Deserialize)]
struct Item {
    kind: String,
    text: String,
    request: Option<String>,
    previous: Option<String>,
    age: i64,
    global: bool,
    pinned: bool,
}
#[derive(Deserialize)]
struct Episode {
    topic: String,
    summary: String,
}
#[derive(Deserialize)]
struct Question {
    kind: String,
    ask: String,
}

// Replay the exact tool arguments for notes. Comparison is disabled for
// fixture loading: the frozen rows already specify which items coexist.
// Overflow is a bulk storage fixture, independent of tool behavior.
async fn populate(active: &mut Active, s: Arc<Student>, epoch: i64) -> Result<usize> {
    let source = Source {
        id: new_id(),
        text: s.id.clone(),
    };
    seed(active, "study", std::slice::from_ref(&source)).await?;
    let mut ids = Vec::new();
    for item in &s.items {
        if s.ask.is_none() && item.kind == "note" {
            let req = item.request.as_deref().context("note request")?;
            active.anchor = new_id();
            let tools = crate::conversations::recall::tools(active, req);
            let ctx = ToolContext::new(
                "test",
                "1",
                Arc::new(|_| {}),
                Default::default(),
                Arc::new(MemoryResults::default()),
            );
            let res = tools[1].call(&ctx, json!({"text":item.text})).await;
            ensure!(res.is_ok(), "note failed for {}", s.id);
            ids.push(Some(
                res.card.context("note card")?.data["id"]
                    .as_str()
                    .context("note id")?
                    .to_owned(),
            ));
        } else {
            ids.push(None);
        }
    }
    let saved = ids.iter().flatten().count();
    let chat = active.chat.clone();
    active.store.write(move |tx|{
        for (i,(x,id)) in s.items.iter().zip(ids).enumerate() {
            let at = epoch - x.age*86_400_000 + i as i64*1000;
            let status=if x.pinned {"pinned"} else {"active"};
            let scope=if x.global {"global"} else {"project:study"};
            let id=if let Some(id)=id {
                assert_eq!(tx.execute(
                    "UPDATE memory_items SET scope=?2,status=?3,valid_from=?4,created_at=?4,updated_at=?4
                     WHERE id=?1 AND type='note' AND text=?5",
                    params![id,scope,status,at,x.text])?,1);
                id
            } else {
                let id=new_id();
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,status,sources,valid_from,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?5,json_array(?6),?7,?7,?7)",
                    params![id,x.text,x.kind,scope,status,source.id,at])?;
                fts::index(tx,"item",&id,&x.text)?;
                id
            };
            if let Some(old)=&x.previous {
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,status,sources,valid_from,created_at,updated_at,valid_to,superseded_by)
                     VALUES(?1,?2,?3,?4,'superseded',json_array(?5),?6,?6,?7,?7,?8)",
                    params![new_id(),old,x.kind,scope,source.id,at-86_400_000,at,id])?;
            }
        }
        for (i,e) in s.episodes.iter().enumerate() {
            let id=new_id();
            let at=epoch-60_000+(i as i64)*1000;
            let summary=json!({"topic":e.topic,"summary":e.summary,"key_points":[],
                  "open":[],"sources":[source.id]}).to_string();
            tx.execute(
                "INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                 VALUES(?1,?2,'study',?3,?4,?5)",params![id,chat,at-1000,at,summary])?;
            fts::index(tx,"episode",&id,&format!("{} {}",e.topic,e.summary))?;
        }
        Ok(())
    }).await?;
    let model = super::super::super::current().context("missing E5")?;
    let (store, index) = (active.store.clone(), active.vectors.clone());
    tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await??;
    Ok(saved)
}

async fn trial(ev: &Evaluation, s: Arc<Student>, round: usize, epoch: i64) -> Result<()> {
    let (_dir, mut active) = isolated().await?;
    let saved = populate(&mut active, s.clone(), epoch).await?;
    let before = items(&active)?;
    let overflow = s.ask.as_ref().map(|ask| Question {
        kind: "overflow".into(),
        ask: ask.clone(),
    });
    for q in s.questions.iter().chain(overflow.iter()) {
        fresh(&mut active).await?;
        let turn = Turn {
            id: new_id(),
            week: 1,
            project: "study".into(),
            user: q.ask.clone(),
            explicit: false,
        };
        let meter = Meter {
            provider: &ev.provider,
            calls: Default::default(),
        };
        let log = DevLog::default();
        log.set_enabled(true);
        let mut row = explicit_recorded_in(
            &meter,
            &ev.selection,
            &turn,
            &active,
            log.recorder(&[]).map(Arc::new),
        )
        .await?;
        let unchanged = row["items"].take() == json!(before);
        let mut calls = vec![];
        meter.collect("reply", &mut calls);
        let records = log.records();
        let ledger = records
            .first()
            .and_then(|rec| rec.ledgers.first())
            .context("missing turn ledger")?;
        row["case"] = json!(s.id);
        row["kind"] = json!(q.kind);
        row["ask"] = json!(q.ask);
        row["chat"] = json!(active.chat);
        row["tools_saved"] = json!(saved);
        row["calls"] = json!(calls);
        row["dropped"] = ledger["board_dropped"].clone();
        row["board_tokens"] = ledger["blocks"][1]["tokens"].clone();
        row["agenda_tokens"] = ledger["agenda_tokens"].clone();
        row["available"] = ledger["available"].clone();
        row["unchanged"] = json!(unchanged);
        ev.record(round, "crowded_v1", row)?;
        ensure!(unchanged, "answer mutated its fixture");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "one final batch only, synthetic DeepSeek calls, STUDYPAL_CROWD_RESULTS"]
async fn memory_crowded_v1_deepseek() -> Result<()> {
    let path = PathBuf::from(std::env::var("STUDYPAL_CROWD_RESULTS")?);
    ensure!(path.ends_with("crowded_v1-after.jsonl"));
    let f: Fixture = serde_json::from_str(include_str!("crowded_v1.json"))?;
    ensure!(f.scenes.len() == 20 && f.overflow.len() == 3);
    let cases: Vec<_> = std::iter::once(f.r03f)
        .chain(f.scenes)
        .chain(f.overflow)
        .map(Arc::new)
        .collect();
    let ev = live_evaluation("STUDYPAL_CROWD_RESULTS")?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let epoch = now_ms() - 1_200_000;
    let (cases, ev) = (&cases, &ev);
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, |round| async move {
            for s in cases {
                trial(ev, s.clone(), round, epoch).await?;
            }
            Ok(())
        })
        .await
}
