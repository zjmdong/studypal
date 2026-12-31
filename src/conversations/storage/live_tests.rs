//! Use real SQLite saves and begin_live. Only the final notification of the interface
//! is simulated so this also runs headlessly.
use super::*;
use futures_util::FutureExt;

fn frame(chat: &str, key: &str) -> Save {
    serde_json::from_value(json!({
        "id": chat, "title":"课堂", "updated": 1234, "create":true, "live":true,
        "changes": [{
            "id":key, "anchor":key, "message":{
                "role":"user", "text":format!("问题 {key}"),
                "attachments":[{"id":key, "name":"page.jpg", "camera":true}]
            }
        }],
        "files":[{
            "id":key, "name":"page.jpg", "camera":true,
            // One frame must fit when empty even with the 1 MB full threshold.
            "text":"", "images":[format!("data:image/jpeg;base64,{}", "YWFh".repeat(250_000))]
        }]
    }))
    .unwrap()
}

async fn set_limit(db: &HistoryDb, bytes: i64) {
    db.store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO settings_kv(key, value_json)
             VALUES ('storage.limit', ?)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                [bytes.to_string()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

fn assert_frame(db: &HistoryDb, chat: &str, key: &str, saved: bool) {
    db.store
        .read(|c| {
            let exists = load_file(c, &db.files, chat, key)?.is_some();
            assert_eq!(exists, saved);
            for table in ["display_messages", "model_messages"] {
                let sql = format!(
                    "SELECT m.content_json
                 FROM {table} m
                 JOIN turns t ON m.turn_id = t.id
                 JOIN conversations c ON c.id = t.conversation_id
                 WHERE c.client_id = ? AND t.client_id = ? AND m.role = 'user'"
                );
                let raw: String = c.query_row(&sql, params![chat, key], |r| r.get(0))?;
                let msg: Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(msg["text"], format!("问题 {key}"));
                let files = msg["attachments"].as_array();
                assert_eq!(files.map_or(0, Vec::len), usize::from(saved));
                if saved {
                    assert_eq!(msg["attachments"][0]["id"], key);
                }
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn live_overflow_is_deferred_next_session_skips_captures_and_more_space_restores_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_owned();
    let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
        .await
        .unwrap()
        .unwrap();
    let handle = Database {
        opening: futures_util::future::ready(Ok::<_, String>(db.clone()))
            .boxed()
            .shared(),
    };
    let first = frame("first", "a");
    let size = serde_json::to_vec(&first.files[0]).unwrap().len() as i64;
    set_limit(&db, size).await;
    assert!(handle.begin_live("first".into()).await.unwrap());
    assert!(!db.save(first).await.unwrap());
    assert_eq!(db.totals().await.unwrap().state, "full");
    assert!(!db.save(frame("first", "b")).await.unwrap());
    assert_frame(&db, "first", "a", true);
    assert_frame(&db, "first", "b", true);
    let over = db.totals().await.unwrap();
    assert_eq!(over.used, size * 2);
    assert_eq!(over.by_kind.camera, size * 2);
    {
        let mut state = db.storage.state.lock().unwrap();
        assert!(state.event(over).is_none());
        state.live = None;
        let notification = state.event(over).unwrap();
        assert_eq!(notification["state"], "full");
        assert_eq!(notification["used"], size * 2);
        assert!(state.event(over).is_none());
    }

    assert!(!handle.begin_live("second".into()).await.unwrap());
    assert!(!db.save(frame("second", "c")).await.unwrap());
    assert_frame(&db, "second", "c", false);
    assert_eq!(db.totals().await.unwrap().used, size * 2);
    db.storage.state.lock().unwrap().live = None;

    set_limit(&db, size * 4).await;
    assert!(handle.begin_live("third".into()).await.unwrap());
    assert!(!db.save(frame("third", "d")).await.unwrap());
    assert_frame(&db, "third", "d", true);
    assert_frame(&db, "second", "c", false);
    let restored = db.totals().await.unwrap();
    assert_eq!(restored.used, size * 3);
    assert_eq!(restored.state, "ok");
}
