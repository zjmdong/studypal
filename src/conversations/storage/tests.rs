use super::*;

#[test]
fn exact_limits_and_warning_reset() {
    for n in [2, 5, 10, 20, 50] {
        assert_eq!(validate(n * GB).unwrap(), n * GB);
    }
    for n in [-1, 0, 2 * GB + 1, 3 * GB, 51 * GB] {
        assert!(validate(n).is_err());
    }
    let stats = |used| {
        Stats::new(
            100 * FULL_RESERVE,
            Breakdown {
                text: used * FULL_RESERVE,
                ..Default::default()
            },
        )
    };
    assert!(stats(99).allows(FULL_RESERVE));
    assert!(!stats(99).allows(FULL_RESERVE + 1));
    assert!(!stats(0).allows(-1));
    assert!(!stats(100).allows(0));
    let mut state = StateData::default();
    let mut event = |used| state.event(stats(used)).map(|e| e["state"].clone());
    assert_eq!(event(89), None);
    assert_eq!(event(90), Some(json!("near")));
    assert_eq!(event(85), Some(json!("ok")));
    assert_eq!(event(91), None);
    assert_eq!(event(84), Some(json!("ok")));
    assert_eq!(event(90), Some(json!("near")));
    assert_eq!(event(100), Some(json!("full")));
    assert_eq!(event(101), None);
}

#[test]
fn last_partial_megabyte_is_full_for_stats_and_events() {
    let remaining = |bytes| {
        Stats::new(
            2 * GB,
            Breakdown {
                image: 2 * GB - bytes,
                ..Default::default()
            },
        )
    };
    let mut state = StateData::default();
    for (bytes, expected) in [
        (1_000_000, "near"),
        (1_911, "full"),
        (2 * GB, "ok"),
        (999_999, "full"),
    ] {
        let s = remaining(bytes);
        assert_eq!(s.state, expected);
        let event = state.event(s).unwrap();
        assert_eq!(event["state"], expected);
        assert_eq!(event["used"], 2 * GB - bytes);
    }
}

fn seed(tx: &Transaction<'_>, now: i64) -> DbResult<()> {
    tx.execute_batch(
        "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','Math',1,1);
         INSERT INTO conversations(id,project_id,title,kind,created_at,updated_at,client_id)
         VALUES ('c','p','Class','live',1,1,'chat'),('b','p','Busy','live',1,1,'busy');",
    )?;
    for (seq, (key, chat, origin, age)) in [
        ("active", "b", "camera", 1),
        ("old", "c", "camera", 1),
        ("new", "c", "camera", 2),
        ("recent", "c", "upload", WEEK - 1),
        ("edge", "c", "upload", WEEK),
        ("early", "c", "upload", WEEK + 1),
    ]
    .into_iter()
    .enumerate()
    {
        tx.execute(
            "INSERT INTO turns(id,conversation_id,seq,started_at)
             VALUES (?1,?2,?3,?3)",
            params![key, chat, seq as i64 + 1],
        )?;
        tx.execute(
            "INSERT INTO attachments(
                 id,turn_id,kind,mime,path,description,origin,disk_bytes,last_used_at,client_id
             )
             VALUES (?1,?1,'desktop_file','image/jpeg',?1,'a.jpg',?2,10,?3,?1)",
            params![key, origin, now - age],
        )?;
    }
    Ok(())
}

#[tokio::test]
async fn refused_lists_and_failed_cleaning_have_their_own_codes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_owned();
    let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
        .await
        .unwrap()
        .unwrap();
    let code = |error: CommandError| serde_json::to_value(error).unwrap()["code"].clone();
    let unknown = confirmed(&db, "unknown".into()).await.unwrap_err();
    assert_eq!(code(unknown), "plan_expired");

    let tracker = db.storage.clone();
    let token = db
        .store
        .write(move |tx| {
            let now = 2 * WEEK;
            seed(tx, now)?;
            tx.execute_batch(
                "CREATE TRIGGER stuck BEFORE DELETE ON attachments
                 BEGIN SELECT raise(ABORT, 'stuck'); END;",
            )?;
            let plan = plan(tx, &tracker, Some(10), now)?;
            Ok(plan["token"].as_str().unwrap().to_owned())
        })
        .await
        .unwrap();
    let failed = confirmed(&db, token).await.unwrap_err();
    assert_eq!(code(failed), "clean_failed");
    assert_eq!(serde_json::to_value(FULL).unwrap()["code"], "storage_full");
    // Errors that are only shown are still plain strings.
    let plain = CommandError::from(STORAGE_ERROR);
    assert_eq!(serde_json::to_value(plain).unwrap(), STORAGE_ERROR);
}

#[test]
fn plans_are_read_only_ordered_and_require_a_fresh_single_use_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let db = HistoryDb::open(dir.path()).unwrap();
    let tracker = db.storage.clone();
    db.store
        .write_blocking(move |tx| {
            let now = 2 * WEEK;
            seed(tx, now)?;
            tracker
                .state
                .lock()
                .unwrap()
                .asking
                .insert("busy".into(), 1);
            let preview = plan(tx, &tracker, Some(50), now)?;
            assert_eq!(preview["remaining"], 40);
            assert_eq!(preview["enough"], true);
            assert_eq!(preview["groups"].as_array().unwrap().len(), 1);
            let expired = preview["token"].as_str().unwrap().to_owned();
            tracker
                .state
                .lock()
                .unwrap()
                .proposals
                .get_mut(&expired)
                .unwrap()
                .created -= EXPIRY;
            assert!(consume(tx, &tracker, expired)?.is_none());
            let result = plan(tx, &tracker, Some(10), now)?;
            let token = result["token"].as_str().unwrap().to_owned();
            assert_eq!(result["enough"], false);
            assert_eq!(
                result["groups"],
                json!([
                    {"reason":"camera","count":2,"bytes":20},
                    {"reason":"unused","count":2,"bytes":20}
                ])
            );
            {
                let state = tracker.state.lock().unwrap();
                let ordered = state.proposals[&token]
                    .files
                    .iter()
                    .map(|row| row.id.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(ordered, ["old", "new", "early", "edge"]);
            }
            assert_eq!(stats(tx)?.used, 60);
            tx.execute(
                "UPDATE attachments SET last_used_at=? WHERE id='edge'",
                [now],
            )?;
            let (deleted, bytes) = consume(tx, &tracker, token.clone())?.unwrap();
            assert_eq!((deleted.len(), bytes), (3, 30));
            assert!(consume(tx, &tracker, token)?.is_none());
            assert_eq!(stats(tx)?.used, 30);
            Ok(())
        })
        .unwrap();
}
