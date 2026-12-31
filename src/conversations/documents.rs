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

#[host::command]
pub async fn prepare_pdf(
    db: State<'_, Database>,
    chat: String,
    name: String,
    data: String,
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
        fs::write(path.with_extension("pdf"), bytes).map_err(|_| STORAGE_ERROR)?;
        fs::write(
            path.with_extension("idx"),
            serde_json::to_vec(&StagedPdf { chat, pages }).map_err(|_| STORAGE_ERROR)?,
        )
        .map_err(|_| STORAGE_ERROR)?;
        Ok(FileData {
            text: marker(&id),
            id,
            name,
            pending_pdf: true,
            ..Default::default()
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

// This local handle is never passed to the model. A new turn can have a different
// tool set, even when it refers to a document in an earlier message.
const PREFIX: &str = "本地 PDF 附件编号 ";
fn marker(key: &str) -> String {
    format!("{PREFIX}{key}")
}

fn handle(file: &crate::cloud::Attachment) -> Option<&str> {
    let key = file.text.strip_prefix(PREFIX)?;
    if file.name.to_ascii_lowercase().ends_with(".pdf") && uuid::Uuid::parse_str(key).is_ok() {
        Some(key)
    } else {
        None
    }
}

pub fn pending(files: &[crate::cloud::Attachment]) -> bool {
    files.iter().any(|f| handle(f).is_some())
}

pub(super) fn preview(
    c: &Connection,
    dir: &Path,
    chat: &str,
    key: &str,
    file: &mut FileData,
) -> DbResult<()> {
    if let Some(pdf) = IndexedPdf::find(c, chat, key)? {
        let path = file_path(dir, &pdf.id)?.with_extension("pdf");
        file.images = crate::pdf::render(&fs::read(path)?, &[1]).map_err(|_| invalid())?;
        file.text.clear();
        file.preview = Some(PagePreview {
            page: 1,
            total: pdf.total,
        });
    }
    Ok(())
}

pub(super) fn for_history(
    c: &Connection,
    chat: &str,
    key: &str,
    mut file: FileData,
) -> DbResult<FileData> {
    if IndexedPdf::find(c, chat, key)?.is_some() {
        // An earlier version stored a description for one provider and page images.
        file.images.clear();
        file.text = marker(key);
    }
    Ok(file)
}

pub(super) fn for_tool(
    c: &Connection,
    chat: &str,
    key: &str,
    mut file: FileData,
) -> DbResult<FileData> {
    if let Some(pdf) = IndexedPdf::find(c, chat, key)? {
        file.images.clear();
        file.text = pdf.description(c, key, &file.name)?;
    }
    Ok(file)
}

struct Material {
    path: PathBuf,
    total: u32,
    description: String,
}

fn staged(active: &turn::Active, key: &str) -> DbResult<StagedPdf> {
    let path = file_path(active.staging.path(), key)?.with_extension("idx");
    let index: StagedPdf = serde_json::from_slice(&fs::read(path)?).map_err(|_| invalid())?;
    if index.chat != active.chat {
        return Err(invalid());
    }
    Ok(index)
}

impl Material {
    fn open(active: &turn::Active, key: &str, name: &str, tools: bool) -> DbResult<Self> {
        active.store.read(|c| {
            if let Some(pdf) = IndexedPdf::find(c, &active.chat, key)? {
                return Ok(Self {
                    path: file_path(&active.files, &pdf.id)?.with_extension("pdf"),
                    total: pdf.total,
                    description: if tools {
                        pdf.description(c, key, name)?
                    } else {
                        String::new()
                    },
                });
            }
            // A typed question in a live session can start before its transcript save.
            let index = staged(active, key)?;
            Ok(Self {
                path: file_path(active.staging.path(), key)?.with_extension("pdf"),
                total: index.pages.len() as u32,
                description: pdf::description(key, name, &index.pages),
            })
        })
    }
    fn present(self, file: &mut crate::cloud::Attachment, tools: bool) -> Cmd<()> {
        file.images.clear();
        if tools {
            file.text = self.description;
        } else {
            let pages: Vec<_> = (1..=self.total.min(6)).collect();
            let bytes = fs::read(self.path).map_err(|_| "找不到 PDF 原件")?;
            file.images = crate::pdf::render(&bytes, &pages).map_err(|_| "无法渲染 PDF")?;
            file.text = if self.total > 6 {
                "只附上了前 6 页".into()
            } else {
                format!("已附上全部 {} 页", self.total)
            };
        }
        Ok(())
    }
}

impl turn::Active {
    pub async fn present(
        &self,
        files: &mut [crate::cloud::Attachment],
        tools: bool,
    ) -> Cmd<HashMap<String, String>> {
        let mut names = HashMap::new();
        for file in files.iter_mut() {
            let Some(key) = handle(file).map(str::to_owned) else {
                continue;
            };
            names.insert(key.clone(), file.name.clone());
            let mut attachment = file.clone();
            let active = self.clone();
            *file = tokio::task::spawn_blocking(move || {
                let material = Material::open(&active, &key, &attachment.name, tools)
                    .map_err(|_| "本对话的 PDF 原件不可用")?;
                material.present(&mut attachment, tools)?;
                Ok::<_, String>(attachment)
            })
            .await
            .map_err(|_| STORAGE_ERROR)??;
        }
        crate::cloud::validate_attachments(files).map_err(|e| e.to_string())?;
        Ok(names)
    }
}

pub struct Documents {
    pub active: Option<turn::Active>,
    pub current: HashSet<String>,
}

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

    fn description(&self, c: &Connection, key: &str, name: &str) -> DbResult<String> {
        let mut stmt =
            c.prepare("SELECT text FROM pdf_pages WHERE attachment_id=? ORDER BY page")?;
        let pages = stmt
            .query_map([&self.id], |r| {
                let text: String = r.get(0)?;
                // Only availability is required. Do not retain every page's contents.
                Ok(if pdf::usable_text(&text) {
                    "text".to_string()
                } else {
                    String::new()
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(pdf::description(key, name, &pages))
    }

    fn text(&self, c: &Connection, pages: &[u32]) -> DbResult<Vec<String>> {
        let mut stmt = c.prepare(
            "SELECT text
             FROM pdf_pages
             WHERE attachment_id = ? AND page = ?",
        )?;
        let mut text = Vec::with_capacity(pages.len());
        for page in pages {
            let raw: String = stmt.query_row(params![self.id, page], |r| r.get(0))?;
            text.push(if pdf::usable_text(&raw) {
                raw
            } else {
                String::new()
            });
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
        let active = self.active.clone().ok_or(ToolError::FileMissing)?;
        let allow_staging = self.current.contains(id);
        let key = id.to_owned();
        let pages = pages.to_vec();
        tokio::task::spawn_blocking(move || {
            let found = active
                .store
                .read(|c| IndexedPdf::find(c, &active.chat, &key))
                .map_err(|_| read_failed())?;
            let Some(file) = found else {
                if !allow_staging {
                    return Err(ToolError::FileMissing);
                }
                let index = staged(&active, &key).map_err(|_| ToolError::FileMissing)?;
                let file = IndexedPdf {
                    id: key.clone(),
                    total: index.pages.len() as u32,
                };
                file.validate(&pages)?;
                if image {
                    let path = file_path(active.staging.path(), &key)
                        .map_err(|_| read_failed())?
                        .with_extension("pdf");
                    let bytes = fs::read(path).map_err(|_| ToolError::FileMissing)?;
                    return crate::pdf::render(&bytes, &pages).map_err(|_| read_failed());
                }
                return pages
                    .iter()
                    .map(|&p| {
                        index
                            .pages
                            .get(p.wrapping_sub(1) as usize)
                            .cloned()
                            .ok_or_else(read_failed)
                    })
                    .collect();
            };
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

    #[test]
    fn legacy_pdf_descriptions_and_thumbnails_do_not_determine_this_turn() {
        let c = Connection::open_in_memory().unwrap();
        let key = new_id();
        c.execute_batch(
            "CREATE TABLE conversations(id,client_id,deleted);
             CREATE TABLE turns(id,conversation_id);
             CREATE TABLE attachments(id,turn_id,client_id,kind);
             CREATE TABLE pdf_pages(attachment_id,page,text);
             INSERT INTO conversations VALUES (1,'chat',0);
             INSERT INTO turns VALUES(2,1);
             INSERT INTO pdf_pages VALUES('file',1,'中英 mixed x²'),('file',2,'◆◆◆');",
        )
        .unwrap();
        c.execute("INSERT INTO attachments VALUES('file',2,?,'pdf')", [&key])
            .unwrap();
        let old = FileData {
            id: key.clone(),
            name: "旧版.pdf".into(),
            text: "只附上了前 6 页".into(),
            images: vec!["stale".into()],
            ..Default::default()
        };
        let file = for_history(&c, "chat", &key, old).unwrap();
        assert_eq!(file.text, marker(&key));
        assert!(file.images.is_empty());
        let fresh = for_tool(&c, "chat", &key, file).unwrap();
        assert!(fresh.text.contains("read_pdf"));
        assert!(fresh.text.contains("image"));
        assert!(!fresh.text.contains("有文字层"));
        let pdf = IndexedPdf::find(&c, "chat", &key).unwrap().unwrap();
        assert_eq!(pdf.text(&c, &[2, 1]).unwrap(), ["", "中英 mixed x²"]);
    }

    #[test]
    fn page_gets_pdf_state_as_fields_that_are_never_stored() {
        let pending = FileData {
            id: "file".into(),
            pending_pdf: true,
            ..Default::default()
        };
        let sent = serde_json::to_value(&pending).unwrap();
        assert_eq!(sent["pending_pdf"], true);
        assert!(sent.get("preview").is_none());
        // The page sends the file back when the question is saved.
        let back: FileData = serde_json::from_value(sent).unwrap();
        assert!(!back.pending_pdf);
        let preview = FileData {
            preview: Some(PagePreview { page: 1, total: 86 }),
            ..back
        };
        let sent = serde_json::to_value(preview).unwrap();
        assert_eq!(sent["preview"], serde_json::json!({"page":1,"total":86}));
        assert_eq!(sent["text"], "");
        assert!(sent.get("pending_pdf").is_none());
    }
}

#[cfg(test)]
mod attachment_eval;
#[cfg(test)]
mod opencode_eval;
