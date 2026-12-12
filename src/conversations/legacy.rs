//! Recover the source of photos saved by the 0.3.0 desktop app.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io::{Read, Seek, SeekFrom};

// Migrations are SQL-only. The first startup transaction consumes this marker
// alongside the repairs, so an interruption before commit leaves the work pending.
pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0091_camera_origin",
    logged: &[],
    sql: "INSERT OR IGNORE INTO settings_kv(key,value_json)
          SELECT 'desktop.pending_camera_origin','true'
          WHERE EXISTS (SELECT 1 FROM attachments WHERE origin='upload' AND mime='image/jpeg');",
};

// Some installations already consumed 0091 before an interrupted final
// session was recognised. Queue a separate pass for just that interval.
pub(super) const TAIL_MIGRATION: Migration = Migration {
    id: "desktop/0094_camera_tail",
    logged: &[],
    sql: "INSERT OR IGNORE INTO settings_kv(key,value_json)
          SELECT 'desktop.pending_camera_tail','true'
          WHERE EXISTS (
              SELECT 1 FROM attachments a JOIN turns t ON t.id=a.turn_id
              WHERE a.kind='desktop_file' AND a.origin='upload'
                AND a.mime='image/jpeg' AND t.runtime_id IS NULL
          );",
};

// 0.3.0 puts a worksheet, then an optional crop, BEFORE any attached files.
// Conversations stay 'live' after switching back to text. For sessions with an
// end marker, use its elapsed mm:ss to exclude ordinary text turns. A positive
// endpoint delay also identifies a spoken turn. A crash can leave no marker.
const CANDIDATES: &str = "
    WITH sessions AS (
        SELECT t.conversation_id AS chat, m.created_at AS ended,
               substr(json_extract(m.content_json,'$.text'),length('实时学习已结束 · ')+1) AS elapsed
        FROM display_messages m JOIN turns t ON t.id=m.turn_id
        WHERE m.role='event' AND json_extract(m.content_json,'$.text') LIKE '实时学习已结束 · %:%'
    )
    SELECT a.id, a.turn_id, a.client_id, f.key
    FROM attachments a
    JOIN turns t ON t.id=a.turn_id
    JOIN conversations c ON c.id=t.conversation_id
    JOIN display_messages m ON m.turn_id=t.id AND m.role='user'
    JOIN json_each(m.content_json,'$.attachments') f
    WHERE a.kind='desktop_file' AND a.origin='upload' AND a.mime='image/jpeg'
      AND c.kind='live' AND t.runtime_id IS NULL
      AND f.type='object' AND json_extract(f.value,'$.id')=a.client_id
      AND json_extract(f.value,'$.name')=a.description AND json_type(f.value,'$.camera') IS NULL
      AND ((f.key=0 AND a.description IN ('本轮纸面.jpg','Worksheet.jpg'))
        OR (f.key=1 AND json_type(m.content_json,'$.attachments[0].camera') IS NULL
            AND (json_extract(m.content_json,'$.attachments[0].name'),a.description)
            IN (('本轮纸面.jpg','指尖局部.jpg'),('Worksheet.jpg','Fingertip crop.jpg'))))
      AND NOT EXISTS (
          SELECT 1 FROM model_messages q, json_each(q.content_json,'$.attachments') r
          WHERE q.turn_id=t.id AND q.role='user' AND r.type='object'
            AND json_extract(r.value,'$.id')=a.client_id AND json_type(r.value,'$.camera') IS NOT NULL
      )
      AND ((?1 AND (NOT EXISTS (SELECT 1 FROM sessions WHERE chat=c.id)
        OR EXISTS (SELECT 1 FROM display_messages r WHERE r.turn_id=t.id AND r.role='assistant'
                   AND json_extract(r.content_json,'$.timing.end')>0)
        OR EXISTS (SELECT 1 FROM sessions WHERE chat=c.id
            AND t.started_at BETWEEN ended-1000*(1+60*CAST(elapsed AS INTEGER)
                +CAST(substr(elapsed,-2) AS INTEGER)) AND ended)))
        OR (?2 AND t.started_at > (SELECT max(ended) FROM sessions WHERE chat=c.id)))";

// A name alone is unsafe: the same chat can contain an upload called Worksheet.jpg.
// The old camera encoded baseline JPEG at quality 92, with 4:4:4 sampling, including
// for monochrome pages. Browser uploads kept the original or used quality 90.
// Only inspect the old JSON envelope and JPEG header, never decode image pixels.
fn scene_file(dir: &Path, id: &str) -> Option<bool> {
    let path = file_path(dir, id).ok()?;
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let mut head = [0u8; 512];
    file.read_exact(&mut head).ok()?;
    let mut tail = [0u8; 3];
    file.seek(SeekFrom::End(-3)).ok()?;
    file.read_exact(&mut tail).ok()?;
    // 0.3.0 serialised id, name, text, images, in that order. A newer file
    // ends with a camera flag, which is authoritative even when false.
    if tail != *b"\"]}" {
        return None;
    }
    let head = std::str::from_utf8(&head).ok()?;
    if !head.starts_with("{\"id\":\"") || head.contains("\"camera\"") {
        return None;
    }
    let (_, body) = head.split_once("\"text\":\"\",\"images\":[\"data:image/jpeg;base64,")?;
    let jpeg = STANDARD.decode(body.get(..256)?).ok()?;
    // JFIF APP0, the beginning of libjpeg's quality-92 luma table, and SOF0
    // with unit sampling factors for all three colour components.
    let q92 = [
        0xff, 0xdb, 0, 67, 0, 3, 2, 2, 2, 2, 2, 3, 2, 2, 2, 3, 3, 3, 3, 4, 6,
    ];
    Some(
        jpeg.starts_with(b"\xff\xd8\xff\xe0\x00\x10JFIF")
            && jpeg[20..].starts_with(&q92)
            && jpeg.windows(19).any(|frame| {
                frame.starts_with(&[0xff, 0xc0, 0, 17, 8])
                    && frame[9..] == [3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]
            }),
    )
}

pub(super) fn repair(tx: &Transaction<'_>, dir: &Path) -> DbResult<()> {
    let consume = |key: &str| tx.execute("DELETE FROM settings_kv WHERE key=?", [key]);
    let original = consume("desktop.pending_camera_origin")? > 0;
    let tail = consume("desktop.pending_camera_tail")? > 0;
    if !original && !tail {
        return Ok(());
    }
    let mut stmt = tx.prepare(CANDIDATES)?;
    let rows = stmt
        .query_map([original, tail], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, turn, client, index) in rows {
        if scene_file(dir, &id) != Some(true) {
            continue;
        }
        tx.execute("UPDATE attachments SET origin='camera' WHERE id=?", [id])?;
        // Navigation reads display refs and history assembly reads model refs.
        let path = format!("$.attachments[{index}]");
        for table in ["display_messages", "model_messages"] {
            let sql = format!(
                "UPDATE {table} SET content_json=json_set(content_json,?1||'.camera',json('true'))
                 WHERE turn_id=?2 AND role='user' AND json_extract(content_json,?1||'.id')=?3
                   AND json_type(content_json,?1||'.camera') IS NULL"
            );
            tx.execute(&sql, params![path, turn, client])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencv::{core, imgcodecs};
    use serde_json::json;

    // Exercise the actual old encoder settings on a blank synthetic page.
    fn jpeg(quality: i32, sampling: i32) -> String {
        let image =
            core::Mat::new_rows_cols_with_default(8, 8, core::CV_8UC3, core::Scalar::all(240.))
                .unwrap();
        let params = core::Vector::from_slice(&[
            imgcodecs::IMWRITE_JPEG_QUALITY,
            quality,
            imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR,
            sampling,
        ]);
        let mut encoded = core::Vector::new();
        imgcodecs::imencode(".jpg", &image, &mut encoded, &params).unwrap();
        format!(
            "data:image/jpeg;base64,{}",
            STANDARD.encode(encoded.as_slice())
        )
    }

    // The exact 0.3.0 file envelope, before the camera field was introduced.
    #[derive(Serialize)]
    struct OldFile<'a> {
        id: &'a str,
        name: &'a str,
        text: &'a str,
        images: [&'a str; 1],
    }

    fn seed(tx: &Transaction<'_>, files: &Path) -> DbResult<()> {
        tx.execute_batch(
            "INSERT INTO projects(id,name,created_at,updated_at) VALUES('p','Math',0,0);
             INSERT INTO conversations(id,project_id,kind,created_at,updated_at,client_id)
             VALUES('c','p','live',0,0,'chat'),('t','p','text',0,0,'text');",
        )?;
        let page = jpeg(92, imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR_444);
        let browser = jpeg(90, imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR_444);
        let original = jpeg(92, imgcodecs::IMWRITE_JPEG_SAMPLING_FACTOR_420);
        for (seq, attachments) in [
            vec![
                ("cn", "本轮纸面.jpg", &page),
                ("roi", "指尖局部.jpg", &page),
                ("extra", "本轮纸面.jpg", &page),
            ],
            vec![
                ("en", "Worksheet.jpg", &page),
                ("crop", "Fingertip crop.jpg", &page),
            ],
            vec![("spoken-upload", "Worksheet.jpg", &browser)],
            vec![("original", "本轮纸面.jpg", &original)],
            vec![("file-flag", "Worksheet.jpg", &page)],
            vec![("explicit", "Worksheet.jpg", &page)],
            // A second session after the end marker, with no reply or end.
            vec![
                ("after", "本轮纸面.jpg", &page),
                ("manual", "本轮纸面.jpg", &page),
            ],
            vec![("text", "本轮纸面.jpg", &page)],
            vec![("late-upload", "本轮纸面.jpg", &browser)],
        ]
        .into_iter()
        .enumerate()
        {
            let turn = new_id();
            let chat = if seq == 7 { "t" } else { "c" };
            let time = 10_000 + seq as i64 * 1000;
            tx.execute(
                "INSERT INTO turns(id,conversation_id,seq,started_at,capability,client_id)
                 VALUES(?1,?2,?3,?4,'tutor',?1)",
                params![turn, chat, seq as i64 + 1, time],
            )?;
            let mut refs = Vec::new();
            for (id, name, data) in attachments {
                let token = new_id();
                let target = file_path(files, &token)?;
                let file = OldFile {
                    id,
                    name,
                    text: "",
                    images: [data],
                };
                let bytes = if id == "file-flag" {
                    serde_json::to_vec(&FileData {
                        id: id.into(),
                        name: name.into(),
                        images: vec![data.clone()],
                        camera: false,
                        ..Default::default()
                    })
                    .unwrap()
                } else {
                    serde_json::to_vec(&file).unwrap()
                };
                fs::write(&target, bytes)?;
                tx.execute(
                    "INSERT INTO attachments(id,turn_id,kind,mime,path,description,client_id)
                     VALUES(?1,?2,'desktop_file','image/jpeg',?3,?4,?5)",
                    params![token, turn, target.file_name().unwrap().to_str(), name, id],
                )?;
                let mut reference = json!({"id":id,"name":name});
                if id == "explicit" {
                    reference["camera"] = json!(false);
                }
                refs.push(reference);
            }
            let save = |role: &str, message: Value| {
                tx.execute(
                    "INSERT INTO display_messages(id,turn_id,role,content_json,created_at,client_id)
                     VALUES(?1,?2,?3,?4,?5,?1)",
                    params![new_id(),turn,role,message.to_string(),time],
                )
            };
            save(
                "user",
                json!({"role":"user","text":"题目","attachments":refs}),
            )?;
            if seq == 1 || seq == 2 {
                save(
                    "assistant",
                    json!({"role":"assistant","text":"回答","timing":{"end":700}}),
                )?;
            }
            if seq == 5 {
                save(
                    "event",
                    json!({"role":"event","text":"实时学习已结束 · 00:06"}),
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn upgrades_old_live_photos_and_keeps_same_named_uploads_after_storage_migration() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("attachments");
        fs::create_dir_all(&files).unwrap();
        let path = dir.path().join("studypal.db");
        let saved_files = files.clone();
        let mut migrations = CORE_MIGRATIONS.to_vec();
        migrations.push(crate::conversations::MIGRATION);
        let old = Store::open_with(&path, &migrations).unwrap();
        old.write_blocking(move |tx| seed(tx, &files)).unwrap();
        drop(old);
        // Simulate a machine where the first storage migration already ran.
        migrations.extend([
            context::MIGRATION,
            turn::MIGRATION,
            storage::MIGRATION,
            MIGRATION,
        ]);
        let intermediate = Store::open_with(&path, &migrations).unwrap();
        intermediate
            .write_blocking(move |tx| {
                let sql =
                    "UPDATE attachments SET disk_bytes=123,last_used_at=99 WHERE origin='upload'";
                assert_eq!(tx.execute(sql, [])?, 13);
                repair(tx, &saved_files)
            })
            .unwrap();
        // The original migration skipped the unanswered photo after the last end.
        intermediate.read(|c| check(c, false)).unwrap();
        drop(intermediate);
        for _ in 0..2 {
            let db = HistoryDb::open(dir.path()).unwrap();
            db.store.read(|c| check(c, true)).unwrap();
        }
    }

    fn check(c: &Connection, tail: bool) -> DbResult<()> {
        let mut q = c.prepare(
            "SELECT client_id,origin,disk_bytes,last_used_at
             FROM attachments ORDER BY client_id",
        )?;
        let mut rows = q.query([])?;
        let mut photos = Vec::new();
        while let Some(row) = rows.next()? {
            assert_eq!(row.get::<_, i64>(2)?, 123);
            assert_eq!(row.get::<_, i64>(3)?, 99);
            if row.get::<_, String>(1)? == "camera" {
                photos.push(row.get::<_, String>(0)?);
            }
        }
        if tail {
            assert_eq!(photos, ["after", "cn", "crop", "en", "roi"]);
        } else {
            assert_eq!(photos, ["cn", "crop", "en", "roi"]);
        }
        for table in ["display_messages", "model_messages"] {
            let after: String = c.query_row(
                &format!(
                    "SELECT m.content_json FROM {table} m JOIN turns t ON t.id=m.turn_id
                     WHERE t.seq=7 AND m.role='user'"
                ),
                [],
                |r| r.get(0),
            )?;
            let refs = &serde_json::from_str::<Value>(&after).unwrap()["attachments"];
            assert_eq!(refs[0]["camera"].as_bool(), tail.then_some(true));
            assert!(refs[1].get("camera").is_none());
            let raw: String = c.query_row(
                &format!(
                    "SELECT m.content_json FROM {table} m JOIN turns t ON t.id=m.turn_id
                     WHERE t.seq=1 AND m.role='user'"
                ),
                [],
                |r| r.get(0),
            )?;
            let message: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(message["text"], "题目");
            assert_eq!(
                message["attachments"],
                json!([
                    {"id":"cn","name":"本轮纸面.jpg","camera":true},
                    {"id":"roi","name":"指尖局部.jpg","camera":true},
                    {"id":"extra","name":"本轮纸面.jpg"}
                ])
            );
        }
        Ok(())
    }
}
