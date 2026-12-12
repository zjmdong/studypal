//! File board. The renderer supplies opaque row ids, never paths to open or delete.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use std::io::Cursor;

fn material(dir: &Path, id: &str) -> DbResult<FileData> {
    let input = std::io::BufReader::new(fs::File::open(file_path(dir, id)?)?);
    serde_json::from_reader(input).map_err(|_| invalid())
}

fn size(dir: &Path, id: &str, kind: &str) -> DbResult<u64> {
    if kind == "pdf" {
        return Ok(fs::metadata(file_path(dir, id)?.with_extension("pdf"))?.len());
    }
    let f = material(dir, id)?;
    let mut bytes = f.text.len();
    for img in f.images {
        if let Some((_, s)) = img.split_once(',') {
            bytes += s.trim_end_matches('=').len() * 3 / 4;
        }
    }
    Ok(bytes as u64)
}

#[derive(Default)]
struct Filter {
    kind: Option<String>,
    project: Option<String>,
    query: Option<String>,
    offset: u32,
    limit: u32,
}
fn list(c: &Connection, dir: &Path, f: Filter) -> DbResult<Vec<Value>> {
    let mut stmt=c.prepare("WITH files AS (
        SELECT a.id,a.description AS name,CASE WHEN a.kind='pdf' OR a.description LIKE '%.pdf' THEN 'pdf'
          WHEN a.mime LIKE 'image/%' THEN 'image' ELSE 'text' END AS category,
          a.mime,c.client_id,c.title,t.started_at,a.kind,c.project_id FROM attachments a
          JOIN turns t ON a.turn_id=t.id JOIN conversations c ON c.id=t.conversation_id
          WHERE a.kind IN ('desktop_file','pdf') AND c.deleted=0)
        SELECT *, (SELECT count(*) FROM pdf_pages p WHERE p.attachment_id=files.id) FROM files
          WHERE (?1 IS NULL OR category=?1) AND (?2 IS NULL OR project_id=?2)
          AND (?3 IS NULL OR instr(lower(name),lower(?3))>0 OR instr(lower(title),lower(?3))>0)
          ORDER BY started_at DESC,id LIMIT ?4 OFFSET ?5")?;
    let mut rows = stmt.query(params![
        f.kind,
        f.project,
        f.query,
        f.limit.min(100),
        f.offset
    ])?;
    let mut result = vec![];
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let bytes = size(dir, &id, &row.get::<_, String>(7)?);
        let count: i64 = row.get(9)?;
        result.push(json!({"id":id,"name":row.get::<_,String>(1)?,"kind":row.get::<_,String>(2)?,
            "mime":row.get::<_,String>(3)?,"size":bytes.ok(),"conversation_id":row.get::<_,String>(4)?,
            "conversation_title":row.get::<_,String>(5)?,"created_at":row.get::<_,i64>(6)?,
            "project_id":row.get::<_,String>(8)?,"pages":(count>0).then_some(count)}));
    }
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_files(
    db: State<'_, Database>,
    kind: Option<String>,
    project_id: Option<String>,
    query: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Cmd<Vec<Value>> {
    let db = db.db().await?;
    let dir = db.files.clone();
    db.read(move |c| {
        list(
            c,
            &dir,
            Filter {
                kind,
                project: project_id,
                query,
                offset: offset.unwrap_or(0),
                limit: limit.unwrap_or(40),
            },
        )
    })
    .await
}

fn get(c: &Connection, dir: &Path, id: &str, thumb: bool) -> DbResult<Value> {
    let (pdf, chat): (bool, String) = c.query_row(
        "SELECT a.kind='pdf',c.client_id FROM attachments a
        JOIN turns t ON a.turn_id=t.id JOIN conversations c ON c.id=t.conversation_id
        WHERE a.id=? AND a.kind IN ('desktop_file','pdf') AND c.deleted=0",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut f = material(dir, id)?;
    if pdf {
        let bytes = fs::read(file_path(dir, id)?.with_extension("pdf"))?;
        if !thumb {
            return Ok(
                json!({"id":id,"name":f.name,"conversation_id":chat,"data_url":format!("data:application/pdf;base64,{}",STANDARD.encode(bytes))}),
            );
        }
        if f.images.is_empty() {
            f.images = crate::pdf::render(&bytes, &[1]).map_err(|_| invalid())?;
        }
    }
    if !thumb {
        return Ok(
            json!({"id":id,"name":f.name,"conversation_id":chat,"images":f.images,"text":f.text}),
        );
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

async fn read(db: &Database, id: String, thumb: bool) -> Cmd<Value> {
    let db = db.db().await?;
    let dir = db.files.clone();
    db.read(move |c| get(c, &dir, &id, thumb)).await
}

#[tauri::command]
pub async fn open_file(db: State<'_, Database>, id: String) -> Cmd<Value> {
    read(&db, id, false).await
}
#[tauri::command]
pub async fn file_thumbnail(db: State<'_, Database>, id: String) -> Cmd<Value> {
    read(&db, id, true).await
}

pub(super) fn remove(tx: &Transaction<'_>, id: &str) -> DbResult<(String, String)> {
    let (turn,chat,client,key,seq):(String,String,String,String,i64)=tx.query_row(
        "SELECT t.id,c.id,c.client_id,a.client_id,t.seq FROM attachments a JOIN turns t ON a.turn_id=t.id
        JOIN conversations c ON c.id=t.conversation_id WHERE a.id=? AND a.kind IN ('desktop_file','pdf')",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    for table in ["display_messages", "model_messages"] {
        let mut stmt = tx.prepare(&format!(
            "SELECT id,content_json FROM {table} WHERE turn_id=?"
        ))?;
        let mut rows = stmt.query([&turn])?;
        while let Some(row) = rows.next()? {
            let mut data: Value =
                serde_json::from_str(&row.get::<_, String>(1)?).map_err(|_| invalid())?;
            let Some(files) = data["attachments"].as_array_mut() else {
                continue;
            };
            let before = files.len();
            files.retain(|f| f["id"] != key);
            if files.len() == before {
                continue;
            }
            let text = data["text"].as_str().unwrap_or_default();
            data["text"] = json!(format!("{text}\n附件已删除").trim());
            tx.execute(
                &format!("UPDATE {table} SET content_json=? WHERE id=?"),
                params![data.to_string(), row.get::<_, String>(0)?],
            )?;
        }
    }
    // Retire entire tool groups so a call cannot be replayed without its result.
    tx.execute(
        "UPDATE model_messages SET content_json=json_remove(content_json,'$.replay')
        WHERE turn_id IN(SELECT id FROM turns WHERE conversation_id=? AND seq>=?)
        AND instr(json_extract(content_json,'$.replay'),?)>0",
        params![chat, seq, key],
    )?;
    tx.execute(
        "DELETE FROM tool_results WHERE conversation_id=? AND instr(content,?)>0",
        params![chat, key],
    )?;
    tx.execute(
        "DELETE FROM checkpoints WHERE conversation_id=? AND to_seq>=?",
        params![chat, seq],
    )?;
    tx.execute("DELETE FROM attachments WHERE id=?", [id])?;
    Ok((client, key))
}

#[tauri::command]
pub async fn delete_file(db: State<'_, Database>, window: WebviewWindow, id: String) -> Cmd<()> {
    let data = db.db().await?;
    let (chat, key) = data
        .store
        .write(move |tx| remove(tx, &id))
        .await
        .map_err(|_| "附件不存在或无法删除")?;
    if let Ok(path) = file_path(data.staging.path(), &key) {
        for ext in ["pdf", "idx"] {
            let _ = fs::remove_file(path.with_extension(ext));
        }
    }
    data.clean().await.map_err(|_| STORAGE_ERROR)?;
    notify(&window, &chat, "save");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deletes_only_selected_attachment_in_both_histories() {
        let dir = tempfile::tempdir().unwrap();
        let db = HistoryDb::open(dir.path()).unwrap();
        let files = db.files.clone();
        db.store.write_blocking(move|tx|{
            let p=default_project(tx)?;
            let data=serde_json::from_value(json!({"id":"chat","title":"数学","updated":1797000000000_i64,"create":true,
                "changes":[{"id":"q","anchor":"q","message":{"role":"user","text":"题目","attachments":[{"id":"a"},{"id":"b"}]}}],
                "files":[{"id":"a","name":"notes.txt","text":"one","images":[]},{"id":"b","name":"next.txt","text":"two","images":[]}]})).unwrap();
            write_chat(tx,&p,&files,data)?;
            let rows=list(tx,&files,Filter{kind:Some("text".into()),query:Some("notes".into()),project:Some(p),limit:1,..Default::default()})?;
            assert_eq!(rows.len(),1);
            let id=rows[0]["id"].as_str().unwrap();
            assert_eq!(get(tx,&files,id,false)?["text"],"one");
            assert!(get(tx,&files,id,true)?.is_null());
            remove(tx,id)?;
            for table in ["display_messages","model_messages"]{
                let row:String=tx.query_row(&format!("SELECT content_json FROM {table}"),[],|r|r.get(0))?;
                let data:Value=serde_json::from_str(&row).unwrap();
                assert_eq!(data["text"],"题目\n附件已删除");assert_eq!(data["attachments"],json!([{"id":"b"}]));
            }
            assert!(get(tx,&files,id,false).is_err());
            assert!(remove(tx,"../bad").is_err());
            Ok(())
        }).unwrap();
        db.store
            .write_blocking(move |tx| sweep(tx, &db.files))
            .unwrap();
    }
}
