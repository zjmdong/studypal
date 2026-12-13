//! Real tutor answers with three matching active rows and, separately, a
//! misleading historical episode. Each question starts from its own database.
use super::*;
use studypal_harness::{
    modules::memory::{fts, vectors},
    store::now_ms,
};

#[derive(Deserialize)]
struct Schedule {
    id: String,
    when: String,
    days: [String; 2],
    tasks: [String; 2],
    questions: [String; 2],
}

async fn arrange(active: &Active, facts: Vec<String>, episode: Option<String>) -> Result<()> {
    let source = Source {
        id: new_id(),
        text: facts.join("。"),
    };
    seed(active, "study", std::slice::from_ref(&source)).await?;
    let chat = active.chat.clone();
    let count = facts.len() + usize::from(episode.is_some());
    let now = now_ms();
    active.store.write(move |tx|{
        for (i,t) in facts.iter().enumerate() {
            let id=new_id();
            let at=now-86_400_000*(4-i as i64);
            tx.execute("INSERT INTO memory_items(id,text,type,scope,sources,created_at,updated_at,valid_from)
              VALUES(?1,?2,'note','project:study',json_array(?3),?4,?4,?4)",params![id,t,source.id,at])?;
            fts::index(tx,"item",&id,t)?;
        }
        if let Some(topic)=episode {
            let id=new_id();
            let summary=json!({"topic":topic,"summary":"小派认为学习安排的记录相互矛盾。","key_points":[],
               "open":["需要学生确认，只能选一天。"],"sources":[source.id]}).to_string();
            tx.execute("INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                VALUES(?1,?2,'study',?3,?4,?5)",params![id,chat,now-2000,now-1000,summary])?;
            fts::index(tx,"episode",&id,&topic)?;
        }
        Ok(())
    }).await?;
    let model = super::super::current().context("missing E5")?;
    let (store, index) = (active.store.clone(), active.vectors.clone());
    let rebuilt =
        tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await??;
    ensure!(rebuilt == count);
    Ok(())
}

async fn ask(ev: &Evaluation, active: &Active, text: &str) -> Result<Value> {
    let t = Turn {
        id: new_id(),
        week: 1,
        project: "study".into(),
        user: text.into(),
        explicit: false,
    };
    let trace = pairs::Trace::new(&ev.provider);
    let mut reply = explicit_in(&trace, &ev.selection, &t, active).await?;
    reply["trace"] = json!(trace.take());
    Ok(reply)
}

async fn run(ev: &Evaluation, round: usize) -> Result<()> {
    let cases: Vec<Schedule> = serde_json::from_str(include_str!("coexist.json"))?;
    for s in cases {
        for (index, question) in s.questions.iter().enumerate() {
            for history in [false, true] {
                let (_dir, active) = isolated().await?;
                let facts = [(0, 0), (0, 1), (1, 0)]
                    .map(|(i, j)| format!("我每{}{}{}。", s.days[i], s.when, s.tasks[j]));
                arrange(
                    &active,
                    facts.to_vec(),
                    history.then(|| format!("{}的安排", s.tasks[0])),
                )
                .await?;
                let result = ask(ev, &active, question).await?;
                ev.record(
                    round,
                    "coexist",
                    json!({"case":s.id,"variant":index,"history":history,"reply":result}),
                )?;
            }
        }
        println!("trial {round} {} recorded", s.id);
    }
    for (id, old, new, question) in [
        (
            "chem",
            "我的化学目标是85分",
            "请记住：我的化学目标改成95分。",
            "我现在的化学目标是多少分？",
        ),
        (
            "bio",
            "我的生物目标是70分",
            "请记住：我的生物目标改成80分。",
            "我现在的生物目标是多少分？",
        ),
        (
            "words",
            "我每天早饭前背十个英语单词",
            "请记住：我背英语单词的计划改成每天睡前背十五个。",
            "我现在每天什么时候背多少个英语单词？",
        ),
    ] {
        let (_dir, mut active) = isolated().await?;
        arrange(&active, vec![old.into()], None).await?;
        let save = ask(ev, &active, new).await?;
        // Ask from a fresh chat. The only bridge is the real memory store.
        active.chat = new_id();
        active.anchor = new_id();
        seed(&active, "study", &[]).await?;
        let reply = ask(ev, &active, question).await?;
        ev.record(
            round,
            "change",
            json!({"case":id,"save":save,"reply":reply}),
        )?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "paid DeepSeek requests, use a new external STUDYPAL_COEXIST_RESULTS path"]
async fn memory_coexist_deepseek() -> Result<()> {
    let ev = live_evaluation("STUDYPAL_COEXIST_RESULTS")?;
    stream::iter((1..=3).map(Ok))
        .try_for_each_concurrent(3, |n| run(&ev, n))
        .await
}
