//! Each query asks about two distinct, still active rows. Even conflicting
//! goals can coexist in old databases. Retrieve both, independent of order.
use super::*;

#[derive(Deserialize)]
struct Pair {
    id: String,
    old: String,
    decoy: String,
    days: i64,
}

pub(super) fn measure_pairs(model: &LocalModel, now: i64) -> Result<()> {
    let pairs: Vec<Pair> = serde_json::from_str(include_str!("pairs.json"))?;
    let queries = [
        ("r01", "我的期末数学和英语目标分别是多少？"),
        ("r02", "我早饭前怎么复习单词和短语？"),
        ("r03", "我在哪两个场合展示自制潜水艇？"),
        ("r04", "每周五整理哪两种错题本？"),
        ("r05", "我希望怎么讲几何和代数证明？"),
        ("r06", "每天听力和口语各练多久？"),
        ("r07", "我晚饭后要练哪些计算？"),
        ("r08", "我怎么摘录语文和英语作文素材？"),
        ("r09", "暑假前想用英语做哪两件事？"),
        ("r10", "我喜欢用树状图做哪些事？"),
        ("r11", "我准备在哪儿介绍《西游记》？"),
        ("r12", "我背古诗和学文言文的第一步是什么？"),
        ("m01", "解不等式乘除负数时我老忘什么？"),
        ("m02", "听英语听力时哪两组数字容易混？"),
        ("m03", "速度和时间换算各有什么问题？"),
        ("m04", "周六上午和下午各复习什么？"),
        ("m05", "我习惯怎么做语文和英语阅读？"),
        ("m06", "每月打算看多少历史书和科普书？"),
        ("m07", "我睡前要背什么、复习什么？"),
        ("m08", "每周日写哪两科的实验反思卡？"),
        ("m09", "受力图和电路图我习惯怎样用颜色区分？"),
        ("m10", "期中和期末的物理目标分别是什么？"),
        ("m11", "一次函数和图像上的什么容易弄反？"),
        ("m12", "我每天练钢琴和小提琴各多久？"),
        ("a01", "期末数学和期中英语各要考多少分？"),
        ("a02", "周六要复习哪两本必修课本？"),
        ("a03", "科技节和物理社团开放日展示什么？"),
        ("a04", "这学期和下学期分别计划读什么短文？"),
    ];
    ensure!(pairs.len() == queries.len());
    let mut question = Metrics::default();
    let mut board = Metrics::default();
    for (pair, (id, q)) in pairs.into_iter().zip(queries) {
        ensure!(pair.id == id);
        run(model, now, pair, q, &mut question, &mut board)?;
    }
    for (id, old, decoy, q) in [
        (
            "chem",
            "我的化学目标是 85 分。",
            "我的化学目标是 95 分。",
            "我说过的化学目标有哪些？",
        ),
        (
            "geo",
            "我希望地理能考 75 分。",
            "我希望地理能考 90 分。",
            "我提过的地理分数目标有哪些？",
        ),
        (
            "activity",
            "我每周三晚上练听力。",
            "我每周三晚上练口语。",
            "我每周三晚上安排了什么？",
        ),
        (
            "weekday",
            "我每周三晚上练听力。",
            "我每周四晚上练听力。",
            "我每周哪几天晚上练听力？",
        ),
        (
            "time",
            "我每天七点半复习单词。",
            "我每天八点半复习单词。",
            "我每天几点复习单词？",
        ),
        (
            "subject",
            "我的生物目标是 95 分。",
            "我的化学目标是 95 分。",
            "我生物和化学两科目标各是多少？",
        ),
    ] {
        run(
            model,
            now,
            Pair {
                id: id.into(),
                old: old.into(),
                decoy: decoy.into(),
                days: 7,
            },
            q,
            &mut question,
            &mut board,
        )?;
    }
    question.report("paired-question");
    board.report("paired-board");
    Ok(())
}

fn run(
    model: &LocalModel,
    now: i64,
    pair: Pair,
    q: &str,
    question: &mut Metrics,
    board: &mut Metrics,
) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = Store::open_with(
        dir.path().join("test.db"),
        &[CORE_MIGRATIONS, MIGRATIONS].concat(),
    )?;
    let relevant = store.write_blocking(move |tx| {
        let mut ids = vec![];
        for (i, text) in [
            pair.old.as_str(),
            pair.decoy.as_str(),
            "我喜欢用彩笔标出容易漏写的单位。",
            "我每周二晚上练习英文书法。",
            "我每次整理错题先写下解题思路。",
            "我的下一个目标是学会做统计图。",
            "我偏好用图形解释抽象的概念。",
        ]
        .iter()
        .enumerate()
        {
            let id = format!("00000000-0000-7000-8000-{i:012}");
            let at = now - if i == 1 { 60_000 } else { pair.days * 86_400_000 };
            tx.execute(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                 VALUES(?1,?2,'note','project:study',json_array(?1),?3,?3,?3)",
                params![id, text, at],
            )?;
            fts::index(tx, "item", &id, text)?;
            if i < 2 {
                ids.push(id);
            }
        }
        Ok(ids)
    })?;
    let index = Index::default();
    ensure!(vectors::rebuild(&store, &index, model)? == 7);
    let case = Case {
        text: q.into(),
        project: "study".into(),
        relevant,
        split: pair.id,
    };
    let lock = index.read().unwrap();
    measure(&store, model, &lock, now, &[case], question, board)
}
