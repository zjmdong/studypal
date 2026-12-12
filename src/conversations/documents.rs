use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use studypal_harness::pdf::{self, PageSource};
use studypal_harness::registry::tool::ToolError;

pub(super) const MIGRATION:Migration=Migration{
    id:"desktop/0005_pdf",logged:&[],
    sql:"CREATE TABLE pdf_pages(attachment_id TEXT NOT NULL REFERENCES attachments(id) ON DELETE CASCADE,
          page INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(attachment_id,page));",
};

#[derive(Serialize, Deserialize)]
struct StagedPdf {
    chat: String,
    pages: Vec<String>,
}

#[tauri::command]
pub async fn prepare_pdf(
    db: State<'_, Database>,
    chat: String,
    name: String,
    data: String,
    url: String,
) -> Cmd<FileData> {
    if data.len() > pdf::MAX_BYTES.div_ceil(3) * 4 {
        return Err("PDF 最大为 20 MB".into());
    }
    let staging = db.db().await?.staging;
    tokio::task::spawn_blocking(move || {
        let bytes = STANDARD.decode(data).map_err(|_| "文件内容无效")?;
        let pages = pdf::index(&bytes)?;
        let id = new_id();
        let path = file_path(staging.path(), &id).map_err(|_| STORAGE_ERROR)?;
        let tools = studypal_harness::llm::catalog::provider_for(&url)
            == Some(studypal_harness::llm::catalog::ProviderId::DeepSeek);
        let (text, images) = if tools {
            (pdf::description(&id, &name, &pages), vec![])
        } else {
            let first: Vec<_> = (1..=pages.len().min(6) as u32).collect();
            (
                if pages.len() > 6 {
                    "只附上了前 6 页".to_owned()
                } else {
                    String::new()
                },
                crate::pdf::render(&bytes, &first).map_err(|_| "无法渲染 PDF")?,
            )
        };
        fs::write(path.with_extension("pdf"), bytes).map_err(|_| STORAGE_ERROR)?;
        fs::write(
            path.with_extension("idx"),
            serde_json::to_vec(&StagedPdf { chat, pages }).map_err(|_| STORAGE_ERROR)?,
        )
        .map_err(|_| STORAGE_ERROR)?;
        Ok(FileData {
            camera: false,
            id,
            name,
            text,
            images,
        })
    })
    .await
    .map_err(|_| STORAGE_ERROR)?
}

pub(super) fn install(
    tx: &Transaction<'_>,
    staging: &Path,
    dir: &Path,
    chat: &str,
    ids: &[String],
) -> DbResult<()> {
    for key in ids {
        let Ok(path) = file_path(staging, key) else {
            continue;
        };
        let idx = path.with_extension("idx");
        if !idx.is_file() {
            continue;
        }
        let file: StagedPdf = serde_json::from_slice(&fs::read(idx)?).map_err(|_| invalid())?;
        if file.chat != chat {
            return Err(invalid());
        }
        let id: Option<String> = tx
            .query_row(
                "SELECT a.id
                 FROM attachments a
                 JOIN turns t ON a.turn_id = t.id
                 JOIN conversations c ON t.conversation_id = c.id
                 WHERE c.client_id = ? AND a.client_id = ? AND a.kind = 'desktop_file'",
                params![chat, key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            fs::copy(
                path.with_extension("pdf"),
                file_path(dir, &id)?.with_extension("pdf"),
            )?;
            tx.execute(
                "UPDATE attachments SET kind='pdf',mime='application/pdf' WHERE id=?",
                [&id],
            )?;
            let mut insert = tx.prepare("INSERT INTO pdf_pages VALUES(?,?,?)")?;
            for (i, text) in file.pages.iter().enumerate() {
                insert.execute(params![id, i as i64 + 1, text])?;
            }
            let size = storage::measure(tx, dir, &id, true)?;
            tx.execute(
                "UPDATE attachments SET disk_bytes=? WHERE id=?",
                params![size, id],
            )?;
        }
    }
    Ok(())
}

pub struct Documents(pub Option<turn::Active>);

struct IndexedPdf {
    id: String,
    total: u32,
}

impl IndexedPdf {
    fn find(c: &Connection, chat: &str, key: &str) -> DbResult<Option<Self>> {
        Ok(c.query_row(
            "SELECT a.id, (SELECT count(*) FROM pdf_pages WHERE attachment_id = a.id)
             FROM attachments a
             JOIN turns t ON a.turn_id = t.id
             JOIN conversations c ON t.conversation_id = c.id
             WHERE c.client_id = ? AND c.deleted = 0 AND a.client_id = ? AND a.kind = 'pdf'",
            params![chat, key],
            |r| {
                Ok(Self {
                    id: r.get(0)?,
                    total: r.get(1)?,
                })
            },
        )
        .optional()?)
    }

    fn validate(&self, pages: &[u32]) -> Result<(), ToolError> {
        if let Some(&page) = pages.iter().find(|&&page| page > self.total) {
            return Err(ToolError::PageOutOfRange {
                page,
                total: self.total,
            });
        }
        Ok(())
    }

    fn text(&self, c: &Connection, pages: &[u32]) -> DbResult<Vec<String>> {
        let mut stmt = c.prepare(
            "SELECT text
             FROM pdf_pages
             WHERE attachment_id = ? AND page = ?",
        )?;
        let mut text = Vec::with_capacity(pages.len());
        for page in pages {
            text.push(stmt.query_row(params![self.id, page], |r| r.get(0))?);
        }
        Ok(text)
    }
}

fn read_failed() -> ToolError {
    ToolError::Failed("无法读取 PDF".into())
}

#[async_trait::async_trait]
impl PageSource for Documents {
    async fn read(&self, id: &str, pages: &[u32], image: bool) -> Result<Vec<String>, ToolError> {
        let active = self.0.clone().ok_or(ToolError::FileMissing)?;
        let key = id.to_owned();
        let pages = pages.to_vec();
        tokio::task::spawn_blocking(move || {
            let file = active
                .store
                .read(|c| IndexedPdf::find(c, &active.chat, &key))
                .map_err(|_| read_failed())?
                .ok_or(ToolError::FileMissing)?;
            let path = file_path(&active.files, &file.id)
                .map_err(|_| read_failed())?
                .with_extension("pdf");
            if !path.try_exists().map_err(|_| read_failed())? {
                return Err(ToolError::FileMissing);
            }
            file.validate(&pages)?;
            let id = file.id.clone();
            active
                .store
                .write_blocking(move |tx| {
                    tx.execute(
                        "UPDATE attachments SET last_used_at=max(last_used_at+1,?) WHERE id=?",
                        params![now_ms(), id],
                    )?;
                    Ok(())
                })
                .map_err(|_| read_failed())?;
            if image {
                let bytes = fs::read(path).map_err(|error| match error.kind() {
                    std::io::ErrorKind::NotFound => ToolError::FileMissing,
                    _ => read_failed(),
                })?;
                crate::pdf::render(&bytes, &pages).map_err(|_| read_failed())
            } else {
                active
                    .store
                    .read(|c| file.text(c, &pages))
                    .map_err(|_| read_failed())
            }
        })
        .await
        .map_err(|_| read_failed())?
    }
}

impl turn::Active {
    pub async fn pdf_names(&self) -> HashMap<String, String> {
        let active = self.clone();
        tokio::task::spawn_blocking(move || {
            active.store.read(|c| {
                let mut q = c.prepare(
                    "SELECT a.client_id, a.description
                     FROM attachments a
                     JOIN turns t ON a.turn_id = t.id
                     JOIN conversations c ON t.conversation_id = c.id
                     WHERE c.client_id = ? AND a.kind = 'pdf'",
                )?;
                let rows = q.query_map([active.chat], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<rusqlite::Result<HashMap<_, _>>>()?)
            })
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_attachment_and_bad_page_are_distinct() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE conversations(id, client_id, deleted);
             CREATE TABLE turns(id, conversation_id);
             CREATE TABLE attachments(id, turn_id, client_id, kind);
             CREATE TABLE pdf_pages(attachment_id, page, text);
             INSERT INTO conversations VALUES (1, 'class', 0);
             INSERT INTO turns VALUES (1, 1);
             INSERT INTO attachments VALUES ('file', 1, 'lecture', 'pdf');
             INSERT INTO pdf_pages VALUES ('file', 1, 'page one'), ('file', 2, '');",
        )
        .unwrap();
        let find = |chat| IndexedPdf::find(&db, chat, "lecture").unwrap();
        assert!(find("other").is_none());
        let pdf = find("class").unwrap();
        pdf.validate(&[2, 1]).unwrap();
        assert_eq!(pdf.text(&db, &[2, 1]).unwrap(), ["", "page one"]);
        assert_eq!(
            pdf.validate(&[1, 12, 3]),
            Err(ToolError::PageOutOfRange { page: 12, total: 2 })
        );
        db.execute("DELETE FROM attachments", []).unwrap();
        assert!(find("class").is_none());
    }
}
