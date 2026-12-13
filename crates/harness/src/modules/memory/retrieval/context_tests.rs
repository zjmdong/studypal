use super::*;
use crate::{embedding::DIM, modules::memory::database};

const DAY: i64 = 86_400_000;

fn query() -> Query<'static> {
    Query {
        project: "p",
        text: "geometry",
        now: 100 * DAY,
        budget: 20_000,
        limit: 3,
        ..Default::default()
    }
}

fn ids(board: &Board) -> Vec<&str> {
    board.entries.iter().map(|e| e.id.as_str()).collect()
}

#[test]
fn every_type_in_order_without_a_search_or_pagination() {
    let (_dir, store) = database();
    store
        .write_blocking(|tx| {
            let kinds = ["event", "goal", "habit", "note", "preference", "profile", "strength", "weakness"];
            for kind in kinds.into_iter().rev() {
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                     VALUES(?1,'原文保留',?1,'global','[1]',1,1,9)",
                    [kind],
                )?;
            }
            tx.execute_batch(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status)
                 VALUES('before','原文保留','note','project:p','[1]',0,0,10,'active'),
                       ('after','原文保留','note','project:p','[1]',1,1,10,'pinned'),
                       ('other','不可见','note','project:q','[1]',0,0,0,'pinned'),
                       ('gone','不可见','note','global','[1]',0,0,0,'deleted'),
                       ('expires','不可见','event','global','[1]',0,0,0,'active'),
                       ('later','不可见','note','global','[1]',8640000001,1,1,'active');
                 UPDATE memory_items SET valid_to=8640000000 WHERE id='expires';
                 DROP TABLE memory_fts;",
            )?;
            let q = Query {
                text: "昨天",
                kind: Some("goal"),
                limit: 1,
                offset: 4,
                since: Some(99),
                ..query()
            };
            let index = Flat::default();
            let full = board(tx, &index, &q)?;
            let mut expected = kinds.to_vec();
            expected.splice(3..3, ["before", "after"]);
            assert_eq!(ids(&full), expected);
            assert!(full.entries.iter().all(|e| e.text.ends_with("] 原文保留")));
            assert_eq!(full.entries[3].text, format!("[note · {}] 原文保留", recorded_at(0)));
            let est = TokenEstimator::default();
            let budget = full.entries.iter().map(|e| est.text(&format!("\n{}", e.text))).sum();
            assert_eq!(full.tokens, budget);
            let exact = board(tx, &index, &Query { budget, ..query() })?;
            assert!(!exact.overflow);
            assert_eq!(exact.dropped, 0);
            assert_eq!(ids(&exact), expected);
            Ok(())
        })
        .unwrap();
}

#[test]
fn inline_only_one_previous_version_and_follow_visible_chains_only_on_request() {
    let (_dir, store) = database();
    store
        .write_blocking(|tx| {
            tx.execute_batch(
                "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status,valid_to,superseded_by)
                 VALUES('live','current','goal','project:p','[1]',3000,3000,4000,'active',NULL,NULL),
                       ('prior','middle','goal','project:p','[1]',2000,2000,4000,'superseded',3000,'live'),
                       ('first','geometry','goal','project:p','[1]',1,1,1,'superseded',2000,'prior'),
                       ('away','geometry elsewhere','goal','project:q','[1]',1,1,1,'superseded',5000,'live'),
                       ('gone','geometry gone','goal','project:p','[1]',1,1,1,'deleted',5000,'live');",
            )?;
            let q = query();
            let index = Flat::default();
            let snapshot = board(tx, &index, &q)?;
            assert_eq!(ids(&snapshot), ["live"]);
            let date = recorded_at(3000);
            assert_eq!(
                snapshot.entries[0].text,
                format!("[goal · {date}] current\n（此前记为：middle，于 {date} 更新）")
            );
            assert!(search(tx, &index, &q)?.is_empty());
            let old = search_tool(tx, &index, &Query { kind: Some("history"), ..q })?;
            assert_eq!(old.len(), 1);
            assert_eq!(old[0].id, "first");
            assert!(old[0].line(q.now).contains("现行记录：current"));
            let all = search_tool(
                tx,
                &index,
                &Query {
                    text: "current",
                    kind: Some("history"),
                    ..q
                },
            )?;
            assert_eq!(all.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["prior", "first"]);
            for change in [
                "UPDATE memory_items SET scope='project:q' WHERE id='prior'",
                "UPDATE memory_items SET superseded_by='first' WHERE id='prior'",
                "UPDATE memory_items SET status='deleted' WHERE id='prior'",
                "UPDATE memory_items SET valid_to=3001 WHERE id='live'",
                "UPDATE memory_items SET status='deleted' WHERE id='live'",
            ] {
                tx.execute_batch("SAVEPOINT hidden")?;
                tx.execute(change, [])?;
                assert!(search_tool(tx, &index, &q)?.is_empty());
                assert!(board(tx, &index, &q)?.entries.iter().all(|e| !e.text.contains("此前记为")));
                tx.execute_batch("ROLLBACK TO hidden; RELEASE hidden")?;
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn overflow_protects_raw_rows_then_fills_with_hybrid_matches_beyond_fifty() {
    let (_dir, store) = database();
    store
        .write_blocking(|tx| {
            let q = query();
            let mut index = Flat::default();
            let mut vector = [0.; DIM];
            vector[0] = 1.;
            let add = |id: &str, text: &str, at: i64| -> rusqlite::Result<()> {
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at)
                     VALUES(?1,?2,'note','project:p','[1]',?3,?3,?3)",
                    params![id, text, at],
                )?;
                fts::index(tx, "item", id, text)
            };
            add("pin", "原文固定", 0)?;
            tx.execute("UPDATE memory_items SET status='pinned' WHERE id='pin'", [])?;
            add("recent", "九十天内", 10 * DAY)?;
            add("older", "边界以外", 10 * DAY - 1)?;
            add("vector", "医药研究", 1)?;
            index.upsert("vector".into(), Some(vector));
            add("oversized", &format!("geometry {}", "长".repeat(100)), 2)?;
            index.upsert("oversized".into(), Some(vector));
            for i in 0..60 {
                add(&format!("lex{i:02}"), "geometry", 3)?;
            }
            let unexpected = |_: &str| -> Option<Vector> { panic!("board needs no vector") };
            let full = board_with_encoder(tx, &index, &q, unexpected)?;
            assert_eq!(full.entries.len(), 65);
            let required = board_with_encoder(tx, &index, &Query { budget: 1, ..q }, unexpected)?;
            assert!(required.overflow);
            assert_eq!(ids(&required), ["pin", "recent"]);
            assert!(required.tokens > 1);
            assert_eq!(required.dropped, 63);
            let est = TokenEstimator::default();
            let cost = |id: &str| {
                let e = full.entries.iter().find(|e| e.id == id).unwrap();
                est.text(&format!("\n{}", e.text))
            };
            let budget = required.tokens + cost("vector") + cost("lex00");
            let small = board_with_encoder(tx, &index, &Query { budget, ..q }, |text| {
                assert_eq!(text, "geometry");
                Some(vector)
            })?;
            assert_eq!(ids(&small), ["pin", "vector", "lex00", "recent"]);
            assert_eq!(small.tokens, budget);
            assert_eq!(small.dropped, 61);
            let budget = full.tokens - cost("older");
            let broad = board_with_encoder(
                tx,
                &index,
                &Query {
                    budget,
                    vector: Some(&vector),
                    ..q
                },
                unexpected,
            )?;
            assert_eq!(broad.dropped, 1);
            assert_eq!(broad.entries.len(), 64);
            assert_eq!(broad.tokens, budget);
            assert!(!ids(&broad).contains(&"older"));
            Ok(())
        })
        .unwrap();
}

#[test]
fn episode_candidates_are_scoped_before_both_rankings_and_budgeting() {
    let (_dir, store) = database();
    store
        .write_blocking(|tx| {
            tx.execute_batch(
                "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','数学',0,0),('q','物理',0,0);
                 INSERT INTO conversations(id,project_id,kind,created_at,updated_at) VALUES('c','p','text',0,0),('d','q','text',0,0);
                 INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                 VALUES('there','d','p',1,2,'{}');",
            )?;
            let mut index = Flat::default();
            let vector = [1.; DIM];
            for i in 0..60 {
                let id = format!("crowd{i:02}");
                tx.execute(
                    "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at,status)
                     VALUES(?1,'geometry','note','project:p','[1]',1,1,1,'pinned')",
                    [&id],
                )?;
                fts::index(tx, "item", &id, "geometry")?;
                index.upsert(id, Some(vector));
            }
            index.upsert("there".into(), Some(vector));
            fts::index(tx, "episode", "there", "geometry")?;
            for i in 1..=4 {
                let id = format!("local{i}");
                tx.execute(
                    "INSERT INTO memory_episodes(id,conversation_id,project_id,started_at,ended_at,summary_json)
                     VALUES(?1,'c','q',1,?2,json_object('topic',?2,'sources',json_array('private')))",
                    params![id, i],
                )?;
                fts::index(tx, "episode", &id, "geometry")?;
                index.upsert(id, Some(vector));
            }
            let q = query();
            assert_eq!(board(tx, &index, &q)?.entries.len(), 60);
            for query in [
                q,
                Query {
                    text: "",
                    vector: Some(&vector),
                    ..query()
                },
            ] {
                let hits = episodes(tx, &index, &query)?;
                assert_eq!(hits.len(), 3);
                for hit in &hits {
                    assert_eq!(hit.kind, "episode");
                    assert_eq!(hit.scope, "project:p");
                    assert!(hit.id.starts_with("local"));
                    assert!(!hit.context_line().contains("private"));
                }
                let budget = TokenEstimator::default().text(&hits[0].context_line());
                assert_eq!(episodes(tx, &index, &Query { budget, ..query })?.len(), 1);
            }
            tx.execute("UPDATE conversations SET deleted=1 WHERE id='c'", [])?;
            assert!(episodes(tx, &index, &query())?.is_empty());
            let tool = search_tool(
                tx,
                &index,
                &Query {
                    kind: Some("episode"),
                    only_project: Some("q"),
                    ..query()
                },
            )?;
            assert_eq!(tool.len(), 1);
            assert_eq!(tool[0].id, "there");
            Ok(())
        })
        .unwrap();
}

#[test]
fn day_and_period_change_only_the_derived_message_not_the_board() {
    let (_dir, store) = database();
    store.write_blocking(|tx| {
        tx.execute_batch(
            "INSERT INTO memory_items(id,type,scope,text,valid_from,created_at,updated_at,sources,status)
             VALUES ('a','note','project:p','周二傍晚排练。',1,1,1,'[1]','active'),
                    ('b','note','global','每个工作日早上练字。',1,2,2,'[1]','pinned'),
                    ('c','note','global','每天午后读书。',1,3,3,'[1]','active'),
                    ('d','habit','project:p','晚上口算。',1,4,4,'[1]','active'),
                    ('e','event','project:p','周末上午上课。',1,5,5,'[1]','active'),
                    ('f','goal','project:p','英语八十分。',1,6,6,'[1]','active'),
                    ('g','note','project:q','周二画画。',1,7,7,'[1]','active'),
                    ('h','note','global','周二晚上写歌。',1,8,8,'[1]','deleted');
             INSERT INTO memory_items(id,type,scope,text,valid_from,valid_to,created_at,updated_at,sources,status,superseded_by)
             VALUES ('old','note','project:p','周日晚上排练。',0,1,0,1,'[1]','superseded','a');"
        )?;
        let index = Flat::default();
        let read = |text| board(tx, &index, &Query{text,..query()});
        let base = read("排练在哪几天？")?;
        assert!(base.agenda.is_none());
        assert_eq!(base.entries.len(),6);
        assert!(base.entries.iter().any(|x| x.text.contains("周二傍晚排练。〔周二·傍晚〕\n（此前记为：周日晚上排练。，于 ")));
        let weekday = read("我周二做什么？")?;
        let evening = read("晚上做什么？")?;
        let weekend = read("礼拜天上午呢？")?;
        for other in [&weekday,&evening,&weekend] {
            assert_eq!(ids(&base),ids(other));
            assert_eq!(base.tokens, other.tokens);
            assert!(base.entries.iter().zip(&other.entries).all(|(a,b)|a.text==b.text));
        }
        assert_eq!(weekday.agenda.unwrap(),
            "按记忆推算，周二适用的安排共 4 项（请全部列出，不要合并或删减）：\n1. 早上：每个工作日早上练字。〔周一至周五·早上〕\n2. 午后：每天午后读书。〔每天·午后〕\n3. 傍晚：周二傍晚排练。〔周二·傍晚〕\n4. 晚上：晚上口算。〔未写星期·晚上〕\n另有 1 条记录未写明时间，见记忆块");
        assert_eq!(evening.agenda.unwrap(),
            "按记忆推算，晚上适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 晚上：晚上口算。〔未写星期·晚上〕\n另有 1 条记录未写明时间，见记忆块");
        assert_eq!(weekend.agenda.unwrap(),
            "按记忆推算，周日上午适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 上午：周末上午上课。〔周六至周日·上午〕\n另有 1 条记录未写明时间，见记忆块");
        assert!(read("周三上午")?.agenda.is_none());
        assert!(read("凌晨")?.agenda.is_none());
        assert!(read("周二上午")?.agenda.is_none());
        // Keep the protected original and never bring dropped rows back via the agenda.
        let tiny = board(tx,&index,&Query {text:"周二",budget:1,..query()})?;
        assert_eq!(ids(&tiny),["b"]);
        assert_eq!(tiny.dropped,5);
        assert_eq!(tiny.agenda.unwrap(),"按记忆推算，周二适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 早上：每个工作日早上练字。〔周一至周五·早上〕");
        Ok(())
    }).unwrap();
}

#[test]
fn local_clock_resolves_relative_questions_without_changing_the_board() {
    let (_dir, store) = database();
    store.write_blocking(|tx| {
        tx.execute_batch(
            "INSERT INTO memory_items(id,type,scope,text,valid_from,created_at,updated_at,sources,status)
             VALUES ('a','note','project:p','周四下午打羽毛球。',1,1,1,'[1]','active'),
                    ('b','note','project:p','每周四晚上练听力。',1,2,2,'[1]','active'),
                    ('c','note','project:p','每周四晚上做生物题。',1,3,3,'[1]','active'),
                    ('d','note','project:p','每周一早上读书。',1,4,4,'[1]','active'),
                    ('e','note','project:p','每周一晚上下棋。',1,5,5,'[1]','active'),
                    ('f','note','project:p','周日晚上练球。',1,6,6,'[1]','active'),
                    ('g','note','project:p','周二中午练字。',1,7,7,'[1]','active');"
        )?;
        let index = Flat::default();
        let read = |day, text| {
            let now = midnight(NaiveDate::from_ymd_opt(2026,12,day).unwrap()).unwrap();
            board(tx, &index, &Query { now, text, ..query() })
        };
        let sunday = midnight(NaiveDate::from_ymd_opt(2026,12,13).unwrap()).unwrap();
        assert_eq!(calendar_line(sunday).unwrap(), "今天是 2026-12-13，星期日（本机时间）");
        let base = read(13,"周四下午要做什么？")?;
        assert_eq!(base.agenda.as_deref(),Some("按记忆推算，周四下午适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 下午：周四下午打羽毛球。〔周四·下午〕"));
        for (day, ask, scope, activities) in [
            (13,"今天","今天（星期日）",&["练球"][..]),
            (13,"今晚","今晚（星期日）",&["练球"]),
            (13,"明天","明天（星期一）",&["读书","下棋"]),
            (13,"明早","明早（星期一）",&["读书"]),
            (13,"明晚","明晚（星期一）",&["下棋"]),
            (13,"后天","后天（星期二）",&["练字"]),
            (14,"昨天","昨天（星期日）",&["练球"]),
            (16,"明天下午","明天（星期四）下午",&["打羽毛球"]),
            (16,"明晚","明晚（星期四）",&["练听力","做生物题"]),
            (16,"下周四下午","周四下午",&["打羽毛球"]),
        ] {
            let result=read(day,ask)?;
            assert!(base.entries.iter().map(|e| &e.text).eq(result.entries.iter().map(|e| &e.text)));
            let message=result.agenda.unwrap();
            assert!(message.starts_with(&format!("按记忆推算，{scope}适用的安排共 {} 项", activities.len())), "{message}");
            assert!(activities.iter().all(|a| message.contains(a)), "{message}");
            assert!(!message.contains("另有"));
        }
        assert!(read(13,"大后天")?.agenda.is_none());
        assert!(read(16,"今晚")?.agenda.is_none());
        Ok(())
    }).unwrap();
}

#[test]
fn agenda_supplements_only_visible_originals_once_and_omits_empty_message() {
    let (_dir, store) = database();
    store.write_blocking(|tx| {
        tx.execute_batch(
            "INSERT INTO memory_items(id,type,scope,text,valid_from,created_at,updated_at,sources,status)
             VALUES ('a','note','project:p','下星期四晚上演讲。',1,1,1,'[1]','active'),
                    ('b','note','global','周四早画速写。',1,2,2,'[1]','active'),
                    ('c','note','global','每天做口算从早上改成晚上。',1,3,3,'[1]','active'),
                    ('d','note','project:p','礼拜四练球，周二不练了。',1,4,4,'[1]','active'),
                    ('e','note','project:q','本周四晚上唱歌。',1,5,5,'[1]','active');
             INSERT INTO memory_items(id,type,scope,text,valid_from,valid_to,created_at,updated_at,sources,status,superseded_by)
             VALUES ('old','note','project:p','本周日晚上演讲。',0,1,0,1,'[1]','superseded','a');"
        )?;
        let index = Flat::default();
        let read = |text| board(tx, &index, &Query{text,..query()});
        let sunday = read("周日有什么？")?;
        assert!(sunday.agenda.is_none());
        assert!(sunday.entries[0].text.contains("本周日晚上演讲。"));
        assert_eq!(read("礼拜四")?.agenda.unwrap(),
            "按记忆推算，周四适用的安排共 1 项（请全部列出，不要合并或删减）：\n1. 早上：周四早画速写。〔周四·早上〕\n另有 2 条记录原文提到周四，但时间未能识别，请对照原文判断是否适用：\n- 下星期四晚上演讲。\n- 礼拜四练球，周二不练了。\n另有 1 条记录未写明时间，见记忆块");
        assert_eq!(read("晚上")?.agenda.unwrap(),
            "没有能确定适用的安排\n另有 2 条记录原文提到晚上，但时间未能识别，请对照原文判断是否适用：\n- 下星期四晚上演讲。\n- 每天做口算从早上改成晚上。\n另有 1 条记录未写明时间，见记忆块");
        let old_day = read("周二下午")?.agenda.unwrap();
        assert!(old_day.starts_with("没有能确定适用的安排\n另有 1 条记录原文提到周二"));
        assert!(!old_day.contains("共 0 项"));
        assert!(!read("周四下午")?.agenda.unwrap().contains("画速写"));
        Ok(())
    }).unwrap();
}
