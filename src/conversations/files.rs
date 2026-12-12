//! File board. The renderer supplies opaque row ids, never paths to open or delete.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use std::io::{Cursor, Read, Write};
use std::time::Duration;
use tempfile::TempPath;

fn material(dir: &Path, id: &str) -> DbResult<FileData> {
    let input = std::io::BufReader::new(fs::File::open(file_path(dir, id)?)?);
    serde_json::from_reader(input).map_err(|_| invalid())
}

#[derive(Default)]
struct Filter {
    kind: Option<String>,
    origin: Option<String>,
    project: Option<String>,
    query: Option<String>,
    offset: u32,
    limit: u32,
}

// Only metadata is read, even for older files still waiting for size backfill.
// A legacy rendered PDF has a .pdf name but no original to launch externally.
fn list(c: &Connection, f: Filter) -> DbResult<Vec<Value>> {
    let mut stmt = c.prepare(
        "WITH files AS (
             SELECT a.id, a.description AS name,
                    CASE WHEN a.kind = 'pdf' OR a.description LIKE '%.pdf' THEN 'pdf'
                         WHEN a.mime LIKE 'image/%' THEN 'image'
                         ELSE 'text' END AS category,
                    a.mime, a.origin, a.disk_bytes, c.client_id, c.title,
                    t.started_at, c.project_id
             FROM attachments a
             JOIN turns t ON a.turn_id = t.id
             JOIN conversations c ON c.id = t.conversation_id
             WHERE a.kind IN ('desktop_file', 'pdf') AND c.deleted = 0
               AND (?1 IS NULL OR a.origin = ?1)
               AND (?2 IS NULL OR c.project_id = ?2)
               AND (?3 IS NULL OR instr(lower(a.description), lower(?3)) > 0
                               OR instr(lower(c.title), lower(?3)) > 0)
         )
         SELECT files.*,
                CASE WHEN category = 'pdf' THEN
                    (SELECT nullif(count(*), 0) FROM pdf_pages p WHERE p.attachment_id = files.id)
                END AS pages
         FROM files
         WHERE ?4 IS NULL OR category = ?4
         ORDER BY started_at DESC, id
         LIMIT ?5 OFFSET ?6",
    )?;
    let rows = stmt.query_map(
        params![
            f.origin,
            f.project,
            f.query,
            f.kind,
            f.limit.min(100),
            f.offset
        ],
        |row| {
            Ok(json!({
                "id": row.get::<_, String>("id")?,
                "name": row.get::<_, String>("name")?,
                "kind": row.get::<_, String>("category")?,
                "origin": row.get::<_, String>("origin")?,
                "mime": row.get::<_, String>("mime")?,
                "size": row.get::<_, Option<i64>>("disk_bytes")?,
                "pages": row.get::<_, Option<u32>>("pages")?,
                "conversation_id": row.get::<_, String>("client_id")?,
                "conversation_title": row.get::<_, String>("title")?,
                "project_id": row.get::<_, String>("project_id")?,
                "created_at": row.get::<_, i64>("started_at")?,
            }))
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_files(
    db: State<'_, Database>,
    kind: Option<String>,
    origin: Option<String>,
    project_id: Option<String>,
    query: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Cmd<Vec<Value>> {
    let filter = Filter {
        kind,
        origin,
        project: project_id,
        query,
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(40),
    };
    let db = db.db().await?;
    super::storage::backfill(&db).await?;
    db.read(move |c| list(c, filter)).await
}

// Match at session level. A single matching frame should still show the size,
// count and newest cover for the whole session. Paginate after grouping.
fn sessions(c: &Connection, f: Filter) -> DbResult<Vec<Value>> {
    let mut stmt = c.prepare(
        "WITH frames AS (
             SELECT a.id, a.disk_bytes, c.client_id, c.title, c.project_id, t.started_at,
                    row_number() OVER (
                        PARTITION BY c.id
                        ORDER BY t.started_at DESC, t.seq DESC, a.id
                    ) AS rank,
                    (?2 IS NULL OR instr(lower(c.title), lower(?2)) > 0
                                OR instr(lower(a.description), lower(?2)) > 0) AS matched
             FROM attachments a
             JOIN turns t ON a.turn_id = t.id
             JOIN conversations c ON c.id = t.conversation_id
             WHERE c.deleted = 0 AND a.origin = 'camera' AND a.kind = 'desktop_file'
               AND (?1 IS NULL OR c.project_id = ?1)
         )
         SELECT client_id, title, project_id, count(*) AS count,
                CASE WHEN count(disk_bytes) = count(*) THEN sum(disk_bytes) END AS size,
                max(started_at) AS latest_at,
                max(CASE WHEN rank = 1 THEN id END) AS cover_id
         FROM frames
         GROUP BY client_id, title, project_id
         HAVING max(matched)
         ORDER BY latest_at DESC, client_id
         LIMIT ?3 OFFSET ?4",
    )?;
    let rows = stmt.query_map(
        params![f.project, f.query, f.limit.min(100), f.offset],
        |r| {
            Ok(json!({
                "conversation_id": r.get::<_, String>("client_id")?,
                "conversation_title": r.get::<_, String>("title")?,
                "project_id": r.get::<_, String>("project_id")?,
                "count": r.get::<_, i64>("count")?,
                "size": r.get::<_, Option<i64>>("size")?,
                "latest_at": r.get::<_, i64>("latest_at")?,
                "cover_id": r.get::<_, String>("cover_id")?,
            }))
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn camera_sessions(
    db: State<'_, Database>,
    project_id: Option<String>,
    query: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Cmd<Vec<Value>> {
    let filter = Filter {
        project: project_id,
        query,
        offset: offset.unwrap_or(0),
        limit: limit.unwrap_or(40),
        ..Default::default()
    };
    let db = db.db().await?;
    super::storage::backfill(&db).await?;
    db.read(move |c| sessions(c, filter)).await
}

fn get(c: &Connection, dir: &Path, id: &str, thumb: bool) -> DbResult<Value> {
    let (pdf, chat): (bool, String) = c.query_row(
        "SELECT a.kind = 'pdf', c.client_id
         FROM attachments a
         JOIN turns t ON a.turn_id = t.id
         JOIN conversations c ON c.id = t.conversation_id
         WHERE a.id = ? AND a.kind IN ('desktop_file', 'pdf') AND c.deleted = 0",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut f = material(dir, id)?;
    if pdf {
        let bytes = fs::read(file_path(dir, id)?.with_extension("pdf"))?;
        if !thumb {
            return Ok(json!({
                "id": id, "name": f.name, "conversation_id": chat,
                "data_url": format!("data:application/pdf;base64,{}", STANDARD.encode(bytes)),
            }));
        }
        if f.images.is_empty() {
            f.images = crate::pdf::render(&bytes, &[1]).map_err(|_| invalid())?;
        }
    }
    if !thumb {
        return Ok(json!({
            "id": id, "name": f.name, "conversation_id": chat,
            "images": f.images, "text": f.text,
        }));
    }
    let Some(first) = f.images.first() else {
        return Ok(Value::Null);
    };
    let (_, body) = first.split_once(',').ok_or_else(invalid)?;
    let bytes = STANDARD.decode(body).map_err(|_| invalid())?;
    let image = image::load_from_memory(&bytes)
        .map_err(|_| invalid())?
        .thumbnail(240, 240)
        .to_rgb8();
    let mut output = Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Jpeg)
        .map_err(|_| invalid())?;
    Ok(Value::String(format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(output.into_inner())
    )))
}

async fn read(db: HistoryDb, id: String, thumb: bool) -> Cmd<Value> {
    let dir = db.files.clone();
    let key = id.clone();
    let data = db.read(move |c| get(c, &dir, &key, thumb)).await?;
    if !thumb {
        storage::touch(&db.store, id)
            .await
            .map_err(|_| STORAGE_ERROR)?;
    }
    Ok(data)
}

#[tauri::command]
pub async fn open_file(db: State<'_, Database>, id: String) -> Cmd<Value> {
    read(db.db().await?, id, false).await
}

#[tauri::command]
pub async fn file_thumbnail(db: State<'_, Database>, id: String) -> Cmd<Value> {
    read(db.db().await?, id, true).await
}

const PREVIEW_LIFETIME: Duration = Duration::from_secs(5 * 60);
const PREVIEW_PREFIX: &str = "viewer-";
const RANDOM_CHARS: usize = 24;
const OPEN_ERROR: &str = "无法用系统程序打开此 PDF";

// Neither the original filename nor a renderer-supplied path goes to the OS.
// Only indexed originals have kind=pdf. A legacy image bundle called .pdf does not.
fn pdf_copy(c: &Connection, dir: &Path, id: &str) -> DbResult<TempPath> {
    let source = file_path(dir, id)?.with_extension("pdf");
    let allowed: bool = c.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM attachments a
             JOIN turns t ON a.turn_id = t.id
             JOIN conversations c ON c.id = t.conversation_id
             WHERE a.id = ? AND a.kind = 'pdf' AND a.mime = 'application/pdf'
               AND c.deleted = 0
         )",
        [id],
        |row| row.get(0),
    )?;
    if !allowed || !fs::symlink_metadata(&source)?.is_file() {
        return Err(invalid());
    }
    let mut file = fs::File::open(source)?;
    let mut header = [0u8; 5];
    file.read_exact(&mut header)?;
    if &header != b"%PDF-" {
        return Err(invalid());
    }
    let mut copy = tempfile::Builder::new()
        .prefix(PREVIEW_PREFIX)
        .rand_bytes(RANDOM_CHARS)
        .suffix(".pdf")
        .tempfile_in(dir)?;
    copy.write_all(&header)?;
    std::io::copy(&mut file, &mut copy)?;
    copy.flush()?;
    Ok(copy.into_temp_path())
}

// The launcher may return before the viewer has actually opened the PDF.
// On Windows a viewer can keep the file locked until the student closes it.
fn expire(copy: TempPath) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(PREVIEW_LIFETIME).await;
        loop {
            let path = copy.to_path_buf();
            let result = tokio::task::spawn_blocking(move || fs::remove_file(path)).await;
            match result {
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                _ => break,
            }
        }
    });
}

// Called by the existing sweep during startup and after deletes. It only
// handles stale viewer copies left by a crash, never the managed originals.
pub(super) fn reap_preview(entry: &fs::DirEntry, name: &str) {
    let Some(token) = name
        .strip_prefix(PREVIEW_PREFIX)
        .and_then(|n| n.strip_suffix(".pdf"))
    else {
        return;
    };
    if token.len() != RANDOM_CHARS || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return;
    }
    let Ok(metadata) = entry.metadata() else {
        return;
    };
    let age = metadata.modified().ok().and_then(|m| m.elapsed().ok());
    if metadata.is_file() && age.is_some_and(|elapsed| elapsed >= PREVIEW_LIFETIME) {
        let _ = fs::remove_file(entry.path());
    }
}

#[tauri::command]
pub async fn open_in_system(db: State<'_, Database>, id: String) -> Cmd<()> {
    let db = db.db().await?;
    let dir = db.files.clone();
    let key = id.clone();
    let copy = db
        .read(move |c| pdf_copy(c, &dir, &key))
        .await
        .map_err(|_| OPEN_ERROR)?;
    storage::touch(&db.store, id)
        .await
        .map_err(|_| STORAGE_ERROR)?;
    tauri::async_runtime::spawn_blocking(move || {
        open::that_detached(&*copy).map_err(|_| OPEN_ERROR)?;
        expire(copy);
        Ok(())
    })
    .await
    .map_err(|_| OPEN_ERROR)?
}

#[tauri::command]
pub async fn delete_file(db: State<'_, Database>, window: WebviewWindow, id: String) -> Cmd<()> {
    storage::delete(db.db().await?, window, vec![id]).await
}

#[tauri::command]
pub async fn delete_files(
    db: State<'_, Database>,
    window: WebviewWindow,
    ids: Vec<String>,
) -> Cmd<()> {
    storage::delete(db.db().await?, window, ids).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Instant, SystemTime};

    #[test]
    fn deletes_only_selected_attachment_in_both_histories() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let files = db.files.clone();
        db.store
            .write_blocking(move |tx| {
                let project = default_project(tx)?;
                let data = serde_json::from_value(json!({
                    "id":"chat", "title":"数学", "updated":1797000000000_i64, "create":true,
                    "changes":[{"id":"q","anchor":"q","message":{
                        "role":"user","text":"题目","attachments":[{"id":"a"},{"id":"b"}]
                    }}],
                    "files":[
                        {"id":"a","name":"notes.txt","text":"one","images":[]},
                        {"id":"b","name":"next.txt","text":"two","images":[]}
                    ]
                }))
                .unwrap();
                write_chat(tx, &project, &files, data)?;
                let rows = list(
                    tx,
                    Filter {
                        kind: Some("text".into()),
                        query: Some("notes".into()),
                        project: Some(project),
                        limit: 1,
                        ..Default::default()
                    },
                )?;
                assert_eq!(rows.len(), 1);
                let id = rows[0]["id"].as_str().unwrap();
                assert_eq!(get(tx, &files, id, false)?["text"], "one");
                assert!(get(tx, &files, id, true)?.is_null());
                removal::remove_many(tx, &[id.into()])?;
                for table in ["display_messages", "model_messages"] {
                    let row: String =
                        tx.query_row(&format!("SELECT content_json FROM {table}"), [], |r| {
                            r.get(0)
                        })?;
                    let data: Value = serde_json::from_str(&row).unwrap();
                    assert_eq!(data["text"], "题目\n附件已删除");
                    assert_eq!(data["attachments"], json!([{"id":"b"}]));
                }
                assert!(get(tx, &files, id, false).is_err());
                assert!(removal::remove_many(tx, &["../bad".into()]).is_err());
                Ok(())
            })
            .unwrap();
        db.store
            .write_blocking(move |tx| sweep(tx, &db.files))
            .unwrap();
    }

    // The board must work with no materialised files. The last upload uses
    // the camera's usual name to ensure origin is never inferred from it.
    fn seed(tx: &Transaction<'_>) -> DbResult<()> {
        tx.execute_batch(
            "INSERT INTO projects(id, name, created_at, updated_at)
             VALUES ('p1', 'Math', 0, 0), ('p2', 'Other', 0, 0);
             INSERT INTO conversations(
                 id, project_id, title, kind, created_at, updated_at, client_id, deleted
             )
             VALUES ('a', 'p1', 'Algebra', 'live', 1, 2, 'chat-a', 0),
                    ('b', 'p2', 'Geometry', 'live', 2, 3, 'chat-b', 0),
                    ('c', 'p2', 'Deleted', 'live', 3, 4, 'chat-c', 1);
             INSERT INTO turns(id, conversation_id, seq, started_at)
             VALUES ('a1','a',1,1), ('a2','a',2,2), ('b1','b',1,3), ('c1','c',1,4);
             INSERT INTO attachments(
                 id, turn_id, kind, mime, path, description, origin, disk_bytes, last_used_at
             )
             VALUES ('1','a1','desktop_file','image/jpeg','1','Old.jpg','camera',10,1),
                    ('2','a2','desktop_file','image/jpeg','2','Worksheet.jpg','camera',20,2),
                    ('3','a2','desktop_file','image/jpeg','3','Tip.jpg','camera',30,2),
                    ('4','b1','desktop_file','image/jpeg','4','Page.jpg','camera',40,3),
                    ('5','c1','desktop_file','image/jpeg','5','Page.jpg','camera',50,4),
                    ('6','b1','desktop_file','image/jpeg','6','Worksheet.jpg','upload',60,3),
                    ('7','a2','pdf','application/pdf','7','Algebra.pdf','upload',200,2);
             INSERT INTO pdf_pages(attachment_id, page, text)
             VALUES ('7', 1, 'one'), ('7', 2, 'two');",
        )?;
        Ok(())
    }

    #[test]
    fn origin_and_query_use_metadata_and_paginate_after_grouping() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        db.store
            .write_blocking(|tx| {
                seed(tx)?;
                let all = || Filter {
                    limit: 40,
                    ..Default::default()
                };
                let camera = || Filter {
                    origin: Some("camera".into()),
                    ..all()
                };
                let upload = || Filter {
                    origin: Some("upload".into()),
                    ..all()
                };
                assert_eq!(list(tx, all())?.len(), 6);
                assert_eq!(list(tx, camera())?.len(), 4);
                let pdfs = list(
                    tx,
                    Filter {
                        kind: Some("pdf".into()),
                        ..upload()
                    },
                )?;
                assert_eq!(pdfs.len(), 1);
                assert_eq!(pdfs[0]["size"], 200);
                assert_eq!(pdfs[0]["pages"], 2);
                assert_eq!(pdfs[0]["origin"], "upload");
                let named = list(
                    tx,
                    Filter {
                        query: Some("worksheet".into()),
                        ..upload()
                    },
                )?;
                assert_eq!(named.len(), 1);
                assert_eq!(named[0]["id"], "6");
                let page = list(
                    tx,
                    Filter {
                        limit: 1,
                        offset: 1,
                        ..camera()
                    },
                )?;
                assert_eq!(page[0]["id"], "2");
                let groups = sessions(tx, all())?;
                assert_eq!(groups.len(), 2);
                assert_eq!(groups[0]["conversation_id"], "chat-b");
                assert_eq!(groups[0]["size"], 40);
                let expected = json!({
                    "conversation_id":"chat-a", "conversation_title":"Algebra",
                    "project_id":"p1", "latest_at":2, "count":3, "size":60, "cover_id":"2",
                });
                for filter in [
                    Filter {
                        offset: 1,
                        limit: 1,
                        ..all()
                    },
                    Filter {
                        project: Some("p1".into()),
                        ..all()
                    },
                    Filter {
                        query: Some("OLD".into()),
                        ..all()
                    },
                    Filter {
                        query: Some("algebra".into()),
                        ..all()
                    },
                ] {
                    assert_eq!(sessions(tx, filter)?, vec![expected.clone()]);
                }
                assert!(sessions(tx, Filter { offset: 2, ..all() })?.is_empty());
                assert!(sessions(
                    tx,
                    Filter {
                        query: Some("Deleted".into()),
                        ..all()
                    }
                )?
                .is_empty());
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn system_preview_is_a_private_pdf_copy_with_crash_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let files = db.files.clone();
        db.store
            .write_blocking(move |tx| {
                seed(tx)?;
                let id = new_id();
                let original = file_path(&files, &id)?.with_extension("pdf");
                fs::write(&original, b"%PDF-1.7\n%%EOF")?;
                for rejected in [
                    "../notes.pdf",
                    original.to_str().unwrap(),
                    "file:///notes.pdf",
                    &id,
                ] {
                    assert!(pdf_copy(tx, &files, rejected).is_err());
                }
                tx.execute(
                    "INSERT INTO attachments(
                     id, turn_id, kind, mime, path, description, origin, disk_bytes, last_used_at
                 )
                 VALUES (?, 'a1', 'desktop_file', 'text/plain', 'p', 'fake.pdf', 'upload', 10, 1)",
                    [&id],
                )?;
                assert!(pdf_copy(tx, &files, &id).is_err());
                tx.execute(
                    "UPDATE attachments SET kind = 'pdf', mime = 'application/pdf' WHERE id = ?",
                    [&id],
                )?;
                let copy = pdf_copy(tx, &files, &id)?;
                assert_ne!(&*copy, &original);
                assert_eq!(fs::read(&copy)?, fs::read(&original)?);
                sweep(tx, &files)?;
                assert!(copy.exists());
                fs::File::options()
                    .write(true)
                    .open(&copy)?
                    .set_modified(SystemTime::now() - PREVIEW_LIFETIME - Duration::from_secs(5))?;
                sweep(tx, &files)?;
                assert!(!copy.exists());
                assert!(original.exists());
                fs::write(&original, b"not a PDF")?;
                assert!(pdf_copy(tx, &files, &id).is_err());
                fs::write(&original, b"%PDF-1.7\n%%EOF")?;
                tx.execute("UPDATE conversations SET deleted = 1 WHERE id = 'a'", [])?;
                assert!(pdf_copy(tx, &files, &id).is_err());
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn opening_updates_last_use_but_thumbnail_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
            .await
            .unwrap()
            .unwrap();
        let files = db.files.clone();
        let id = db
            .store
            .write(move |tx| {
                seed(tx)?;
                let id = new_id();
                let data = json!({
                    "id":"upload", "name":"note.txt", "text":"hello", "images":[], "camera":false
                });
                fs::write(file_path(&files, &id)?, data.to_string())?;
                tx.execute(
                    "INSERT INTO attachments(
                     id, turn_id, kind, mime, path, description, origin, disk_bytes, last_used_at
                 )
                 VALUES (?, 'a1', 'desktop_file', 'text/plain', 'note', 'note', 'upload', 5, 1)",
                    [&id],
                )?;
                Ok(id)
            })
            .await
            .unwrap();
        let last_used = || {
            db.store
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT last_used_at FROM attachments WHERE id = ?",
                        [&id],
                        |row| row.get::<_, i64>(0),
                    )?)
                })
                .unwrap()
        };
        assert!(read(db.clone(), id.clone(), true).await.unwrap().is_null());
        assert_eq!(last_used(), 1);
        let file = read(db.clone(), id.clone(), false).await.unwrap();
        assert_eq!(file["text"], "hello");
        assert!(last_used() > 1);
    }

    #[test]
    fn board_5000_metadata_rows() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        db.store
            .write_blocking(|tx| {
                tx.execute_batch(
                    "INSERT INTO projects(id, name, created_at, updated_at)
                 VALUES ('p', 'Math', 1, 1);
                 WITH RECURSIVE n(i) AS (
                     SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100
                 )
                 INSERT INTO conversations(
                     id, project_id, title, kind, created_at, updated_at, client_id
                 )
                 SELECT 'c'||i, 'p', 'Class '||i, 'live', 1, 1, 'chat-'||i FROM n;
                 WITH RECURSIVE n(i) AS (
                     SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000
                 )
                 INSERT INTO turns(id, conversation_id, seq, started_at)
                 SELECT 't'||i, 'c'||(1 + (i-1)/50), 1 + (i-1)%50, i FROM n;
                 INSERT INTO attachments(
                     id, turn_id, kind, mime, path, description, origin, disk_bytes, last_used_at
                 )
                 SELECT 'f'||id, id, 'desktop_file', 'image/jpeg', id,
                        'Page.jpg', 'camera', 4096, started_at
                 FROM turns;",
                )?;
                Ok(())
            })
            .unwrap();
        db.store
            .read(|c| {
                let page = || Filter {
                    limit: 40,
                    ..Default::default()
                };
                let start = Instant::now();
                let rows = list(c, page())?;
                let list_ms = start.elapsed();
                let start = Instant::now();
                let groups = sessions(c, page())?;
                let group_ms = start.elapsed();
                eprintln!("board 5000: list={list_ms:?}, sessions={group_ms:?}");
                assert_eq!(rows.len(), 40);
                assert_eq!(groups.len(), 40);
                assert_eq!(groups[0]["count"], 50);
                assert_eq!(groups[0]["size"], 50 * 4096);
                assert_eq!(groups[0]["cover_id"], "ft5000");
                Ok(())
            })
            .unwrap();
    }
}
