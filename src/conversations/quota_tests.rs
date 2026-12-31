//! Exercise the actual first- and second-write checks with tiny local limits.
//! The public setting still accepts only the supported GB presets.
use super::*;
use serde_json::json;

async fn open(dir: &TempDir) -> HistoryDb {
    let path = dir.path().to_owned();
    let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
        .await
        .unwrap()
        .unwrap();
    storage::backfill(&db).await.unwrap();
    db
}

async fn limit(db: &HistoryDb, bytes: i64) {
    db.store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO settings_kv(key, value_json)
                 VALUES('storage.limit', ?)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                [bytes.to_string()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

fn question(chat: &str, anchor: &str, keys: &[&str]) -> Save {
    let refs: Vec<_> = keys
        .iter()
        .map(|key| {
            json!({
                "id": key, "name": "笔记.txt",
            })
        })
        .collect();
    let files: Vec<_> = keys
        .iter()
        .map(|key| {
            json!({
                "id": key, "name": "笔记.txt", "text": "x=2，为什么？",
                "images": [], "camera": false,
            })
        })
        .collect();
    serde_json::from_value(json!({
        "id": chat, "create": true, "updated": 12345, "title": "练习",
        "changes": [{
            "id": anchor, "anchor": anchor,
            "message": {
                "role": "user", "text": format!("问题 {anchor}"), "attachments": refs
            }
        }],
        "files": files,
    }))
    .unwrap()
}

fn json_size(save: &Save) -> i64 {
    serde_json::to_vec(&save.files[0]).unwrap().len() as i64
}

fn assert_usage(db: &HistoryDb, count: i64, bytes: i64) {
    db.store
        .read(|c| {
            let actual = c.query_row(
                "SELECT count(*), coalesce(sum(disk_bytes), 0) FROM attachments",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )?;
            assert_eq!(actual, (count, bytes));
            Ok(())
        })
        .unwrap();
}

fn assert_question(db: &HistoryDb, chat: &str, anchor: &str, ids: &[&str]) {
    db.store
        .read(|c| {
            for table in ["display_messages", "model_messages"] {
                let sql = format!(
                    "SELECT m.content_json
                 FROM {table} m
                 JOIN turns t ON m.turn_id = t.id
                 JOIN conversations c ON c.id = t.conversation_id
                 WHERE c.client_id = ? AND t.client_id = ? AND m.role = 'user'"
                );
                let raw: String = c.query_row(&sql, params![chat, anchor], |r| r.get(0))?;
                let message: Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(message["text"], format!("问题 {anchor}"), "{table}");
                let actual: Vec<_> = message["attachments"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| a["id"].as_str().unwrap())
                    .collect();
                assert_eq!(actual, ids, "{table}");
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn one_byte_over_preserves_history_full_allows_text_and_raising_restores_uploads() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir).await;
    let mut first = question("chat", "q1", &["a"]);
    let bytes = json_size(&first);
    first.changes.push(Change {
        id: "answer".into(),
        anchor: "q1".into(),
        message: json!({"role":"assistant", "text":"上一轮回答"}),
    });
    limit(&db, bytes * 2 - 1).await;
    assert!(!db.save(first).await.unwrap());
    let refused = storage::save_result(&db, question("chat", "q2", &["b"]))
        .await
        .unwrap_err();
    assert_eq!(
        serde_json::to_value(refused).unwrap()["code"],
        "storage_full"
    );
    assert_question(&db, "chat", "q2", &[]);
    assert_question(&db, "chat", "q1", &["a"]);
    assert_usage(&db, 1, bytes);

    limit(&db, bytes).await;
    assert!(db.save(question("chat", "q3", &["c"])).await.unwrap());
    assert!(!db.save(question("chat", "q4", &[])).await.unwrap());
    assert_question(&db, "chat", "q3", &[]);
    assert_question(&db, "chat", "q4", &[]);
    assert_usage(&db, 1, bytes);

    limit(&db, bytes * 2).await;
    assert!(!db.save(question("chat", "q2", &["b"])).await.unwrap());
    assert_question(&db, "chat", "q2", &["b"]);
    assert_usage(&db, 2, bytes * 2);

    // Reducing the limit below current usage, saving and restarting must not evict.
    limit(&db, 1).await;
    assert!(db.save(question("chat", "q5", &["e"])).await.unwrap());
    assert_usage(&db, 2, bytes * 2);
    drop(db);
    let db = open(&dir).await;
    assert_usage(&db, 2, bytes * 2);
    assert_question(&db, "chat", "q5", &[]);
    db.store
        .read(|c| {
            assert!(read_rows(c, "chat")?
                .iter()
                .any(|r| r.message["text"] == "上一轮回答"));
            for key in ["a", "b"] {
                assert_eq!(
                    load_file(c, &db.files, "chat", key)?.unwrap().text,
                    "x=2，为什么？"
                );
            }
            for key in ["c", "e"] {
                assert!(load_file(c, &db.files, "chat", key)?.is_none());
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn repeated_and_mixed_saves_charge_only_new_files_and_keep_existing_references() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir).await;
    let first = question("chat", "q1", &["a"]);
    let bytes = json_size(&first);
    limit(&db, bytes).await;
    assert!(!db.save(first).await.unwrap());
    assert!(!db.save(question("chat", "q1", &["a"])).await.unwrap());
    assert_usage(&db, 1, bytes);

    // A delayed change of the interface can include both a saved reference and a new upload.
    let mut mixed = question("chat", "q1", &["a", "b"]);
    mixed.files.remove(0);
    assert!(db.save(mixed).await.unwrap());
    assert_question(&db, "chat", "q1", &["a"]);
    assert_usage(&db, 1, bytes);

    // The same change may be replayed with the old file body included too.
    assert!(db.save(question("chat", "q1", &["a", "b"])).await.unwrap());
    assert_question(&db, "chat", "q1", &["a"]);
    assert_usage(&db, 1, bytes);

    // A client id already used in another conversation is not a free attachment.
    assert!(db.save(question("other", "q1", &["a"])).await.unwrap());
    assert_question(&db, "other", "q1", &[]);
    assert_question(&db, "chat", "q1", &["a"]);
    limit(&db, bytes * 2).await;
    assert!(!db.save(question("chat", "q1", &["a", "b"])).await.unwrap());
    assert_question(&db, "chat", "q1", &["a", "b"]);
    assert_usage(&db, 2, bytes * 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_simultaneous_uploads_cannot_both_take_the_last_slot() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir).await;
    let bytes = json_size(&question("A", "first", &["a"]));
    limit(&db, bytes).await;
    let ready = Arc::new(tokio::sync::Barrier::new(2));
    let start = |save| {
        let db = db.clone();
        let ready = ready.clone();
        tokio::spawn(async move {
            ready.wait().await;
            db.save(save).await.unwrap()
        })
    };
    let a = start(question("A", "first", &["a"]));
    let b = start(question("B", "second", &["b"]));
    let (a, b) = tokio::join!(a, b);
    let (a_full, b_full) = (a.unwrap(), b.unwrap());
    assert_ne!(a_full, b_full);
    assert_usage(&db, 1, bytes);
    assert_question(&db, "A", "first", if a_full { &[] } else { &["a"] });
    assert_question(&db, "B", "second", if b_full { &[] } else { &["b"] });
    assert_eq!(fs::read_dir(&db.files).unwrap().count(), 1);
}

#[tokio::test]
async fn legacy_origin_comes_from_matching_display_attachment_with_turn_time_and_file_size() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let sizes =
        tokio::task::spawn_blocking(move || {
            // A pre-storage database. No origin, disk_bytes or last_used_at columns.
            let mut migrations = CORE_MIGRATIONS.to_vec();
            migrations.extend([MIGRATION, context::MIGRATION]);
            let store = Store::open_with(root.join("studypal.db"), &migrations).unwrap();
            let dir = root.join("attachments");
            fs::create_dir_all(&dir).unwrap();
            store.write_blocking(move |tx| {
            let project = default_project(tx)?;
            tx.execute(
                "INSERT INTO conversations(
                     id, project_id, title, kind, created_at, updated_at, client_id
                 )
                 VALUES ('chat', ?, '旧会话', 'live', 1200, 9999, 'legacy')",
                [project],
            )?;
            tx.execute(
                "INSERT INTO turns(id, conversation_id, seq, started_at, client_id)
                 VALUES ('turn', 'chat', 1, 2345, 'question')",
                [],
            )?;
            // Only the first entry has a positive camera flag. The other two
            // use familiar camera names but are uploads.
            let visible = json!({
                "role":"user", "text":"旧问题", "attachments":[
                    {"id":"a", "name":"custom.jpeg", "camera":true},
                    {"id":"b", "name":"本轮纸面.jpg"},
                    {"id":"c", "name":"Worksheet.jpg", "camera":false}
                ]
            });
            tx.execute(
                "INSERT INTO display_messages(
                     id, turn_id, role, content_json, created_at, client_id
                 )
                 VALUES ('m', 'turn', 'user', ?, 3456, 'q')",
                [visible.to_string()],
            )?;
            let mut sizes = Vec::new();
            for reference in visible["attachments"].as_array().unwrap() {
                let id = new_id();
                let path = file_path(&dir, &id)?;
                let key = reference["id"].as_str().unwrap();
                let name = reference["name"].as_str().unwrap();
                let object = json!({
                    "id":key, "name":name, "images":["data:image/jpeg;base64,YQ=="], "text":""
                });
                fs::write(&path, object.to_string())?;
                sizes.push(fs::metadata(&path)?.len() as i64);
                tx.execute(
                    "INSERT INTO attachments(
                         id, turn_id, kind, mime, path, description, client_id
                     )
                     VALUES (?, 'turn', 'desktop_file', 'image/jpeg', ?, ?, ?)",
                    params![id, path.file_name().unwrap().to_str(), name, key],
                )?;
            }
            Ok(sizes)
        }).unwrap()
        })
        .await
        .unwrap();

    let db = open(&dir).await;
    db.store
        .read(|c| {
            let mut q = c.prepare(
                "SELECT origin, disk_bytes, last_used_at
             FROM attachments ORDER BY client_id",
            )?;
            let mut rows = q.query([])?;
            for (origin, size) in ["camera", "upload", "upload"].into_iter().zip(sizes) {
                let row = rows.next()?.unwrap();
                assert_eq!(row.get::<_, String>(0)?, origin);
                assert_eq!(row.get::<_, i64>(1)?, size);
                assert_eq!(row.get::<_, i64>(2)?, 2345);
            }
            assert!(rows.next()?.is_none());
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn pdf_exact_limit_counts_original_materialised_json_and_utf8_page_index() {
    // Mimic the staging contract. No real document, service or PDF renderer is needed.
    let bytes = b"%PDF-1.7\nsynthetic\n%%EOF";
    let pages = ["代数 α", "x + y = 2", "", "中文课件"];
    let index_size = pages.iter().map(|page| page.len() as i64).sum::<i64>();
    for one_short in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let db = open(&dir).await;
        let key = new_id();
        let mut save = question("pdf", "read", &[&key]);
        save.files[0].name = "讲义.pdf".into();
        save.changes[0].message["attachments"][0]["name"] = json!("讲义.pdf");
        let json_bytes = json_size(&save);
        let total = json_bytes + bytes.len() as i64 + index_size;
        let path = file_path(db.staging.path(), &key).unwrap();
        fs::write(path.with_extension("pdf"), bytes).unwrap();
        fs::write(
            path.with_extension("idx"),
            json!({"chat":"pdf", "pages":pages}).to_string(),
        )
        .unwrap();
        limit(&db, total - i64::from(one_short)).await;
        assert_eq!(db.save(save).await.unwrap(), one_short);
        if one_short {
            assert_question(&db, "pdf", "read", &[]);
            assert_usage(&db, 0, 0);
            assert_eq!(fs::read_dir(&db.files).unwrap().count(), 0);
            continue;
        }
        assert_question(&db, "pdf", "read", &[&key]);
        assert_usage(&db, 1, total);
        db.store
            .read(|c| {
                let id: String =
                    c.query_row("SELECT id FROM attachments WHERE kind = 'pdf'", [], |r| {
                        r.get(0)
                    })?;
                let path = file_path(&db.files, &id)?;
                assert_eq!(fs::metadata(&path)?.len() as i64, json_bytes);
                assert_eq!(fs::read(path.with_extension("pdf"))?, bytes.as_slice());
                let indexed: i64 = c.query_row(
                    "SELECT sum(length(cast(text AS blob))) FROM pdf_pages
                 WHERE attachment_id = ?",
                    [id],
                    |r| r.get(0),
                )?;
                assert_eq!(indexed, index_size);
                Ok(())
            })
            .unwrap();
        drop(db);
        assert_usage(&open(&dir).await, 1, total);
    }
}
