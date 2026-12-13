//! Independent dev sample for comparing the two retrieval strategies.
//! Run one round per process, serially, with a new external JSONL path.
use super::*;

const QUESTIONS: [(&str, &str); 6] = [
    ("day", "我周四安排了哪些活动？"),
    ("weekend", "我周六要做什么？"),
    ("days", "我每周哪几天去河边采鸟鸣？"),
    ("goal", "我的木偶短片现在打算拍多长？"),
    ("history", "我把木偶短片的目标时长从多长改到了多长？"),
    ("knowledge", "同一介质里，声波频率翻倍，波长会怎么变？"),
];

fn entry(i: usize) -> (&'static str, String) {
    let (kind, text) = match i {
        0 => ("note", "每周四傍晚去河边采鸟鸣。"),
        1 => ("note", "每周六早晨去河边采鸟鸣。"),
        2 => ("note", "每天午后写一篇自然观察日记。"),
        3 => ("note", "每个工作日早上练习木偶操控。"),
        4 => ("note", "周末晚上都要整理录音。"),
        5 => ("goal", "木偶短片的目标时长是九分钟。"),
        6 => ("goal", "河岸风光短片的目标时长是六分钟。"),
        _ => {
            let topics = [
                "泥塑", "水彩", "编织", "篆刻", "皮影", "装帧", "摄影", "陶艺",
            ];
            let topic = topics[i % topics.len()];
            let lesson = i / topics.len() + 1;
            return (
                "note",
                format!("{topic}课第{lesson}次作品的照片存在蓝色相册里。"),
            );
        }
    };
    (kind, text.into())
}

async fn prepare(active: &Active, size: usize) -> Result<()> {
    const BASE: i64 = 1_735_689_600_000;
    let source = Source {
        id: "sample-source".into(),
        text: String::new(),
    };
    seed(active, "study", std::slice::from_ref(&source)).await?;
    let chat = active.chat.clone();
    active.store.write(move |tx| {
        for i in 0..size {
            let id = format!("sample-{i:03}");
            let (kind, text) = entry(i);
            let at = BASE + i as i64 * 60_000;
            tx.execute(
                "INSERT INTO memory_items(id,type,text,scope,sources,created_at,updated_at,valid_from)
                 VALUES(?1,?2,?3,'project:study',json_array(?4),?5,?5,?5)",
                params![id, kind, text, source.id, at],
            )?;
            fts::index(tx, "item", &id, &text)?;
            if i == 5 {
                tx.execute(
                    "INSERT INTO memory_items(id,type,text,scope,sources,created_at,updated_at,
                       valid_from,status,superseded_by,valid_to)
                     VALUES('former','goal','木偶短片的目标时长是六分钟。','project:study',
                       json_array(?1),?2,?3,?2,'superseded',?4,?3)",
                    params![source.id, at - 86_400_000, at, id],
                )?;
            }
        }
        for i in 0..48 {
            let id = format!("lesson-{i:02}");
            let at = BASE + (i as i64 + 200) * 60_000;
            let subject = ["鸟鸣录音", "木偶短片", "河岸风光", "自然观察"][i % 4];
            let topic = format!("{subject}第{}段素材的剪辑练习", i / 4 + 1);
            let summary = json!({
                "topic":topic, "summary":"讨论了素材的切分位置和如何平衡背景声与旁白。",
                "key_points":[], "open":[], "sources":[source.id]
            }).to_string();
            tx.execute(
                "INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                 VALUES(?1,?2,'study',?3,?4,?5)",
                params![id, chat, at - 1000, at, summary],
            )?;
            fts::index(tx, "episode", &id, &topic)?;
        }
        Ok(())
    }).await?;
    let model = super::super::super::current().context("missing E5")?;
    let (store, index) = (active.store.clone(), active.vectors.clone());
    let n = tokio::task::spawn_blocking(move || vectors::rebuild(&store, &index, model)).await??;
    ensure!(n == size + 1 + 48);
    Ok(())
}

#[tokio::test]
#[ignore = "paid dev sample; set STUDYPAL_BOARD_ROUND and a fresh STUDYPAL_BOARD_BENCH"]
async fn memory_board_bench_deepseek() -> Result<()> {
    let round: usize = std::env::var("STUDYPAL_BOARD_ROUND")?.parse()?;
    ensure!(round > 0);
    let ev = live_evaluation("STUDYPAL_BOARD_BENCH")?;
    ensure!(
        ev.selection.provider == Some(ProviderId::DeepSeek)
            && ev.selection.model.id == DEFAULT_MODEL
    );
    let meter = Meter {
        provider: &ev.provider,
        calls: Default::default(),
    };
    for size in [16, 36, 160] {
        let (_dir, mut active) = isolated().await?;
        prepare(&active, size).await?;
        for (kind, ask) in QUESTIONS {
            fresh(&mut active).await?;
            let turn = Turn {
                id: new_id(),
                user: ask.into(),
                project: "study".into(),
                week: 1,
                explicit: false,
            };
            let reply = explicit_in(&meter, &ev.selection, &turn, &active).await?;
            let mut calls = vec![];
            meter.collect(kind, &mut calls);
            ev.record(
                round,
                "board_bench",
                json!({
                    "case":size,"kind":kind,"ask":ask,"chat":active.chat,"calls":calls,
                    "events":reply["events"],"completed":reply["completed"],
                    "elapsed_ms":reply["elapsed_ms"]
                }),
            )?;
        }
    }
    Ok(())
}
