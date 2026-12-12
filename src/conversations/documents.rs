use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use studypal_harness::pdf::{self, PageSource};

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
        let id:Option<String>=tx.query_row("SELECT a.id FROM attachments a JOIN turns t ON a.turn_id=t.id
            JOIN conversations c ON t.conversation_id=c.id WHERE c.client_id=? AND a.client_id=? AND a.kind='desktop_file'",
            params![chat,key],|r|r.get(0)).optional()?;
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
        }
    }
    Ok(())
}

pub struct Documents(pub Option<turn::Active>);
#[async_trait::async_trait]
impl PageSource for Documents {
    async fn read(&self, id: &str, pages: &[u32], image: bool) -> Cmd<Vec<String>> {
        let active = self.0.clone().ok_or("附件不可用")?;
        let key = id.to_owned();
        let pages = pages.to_vec();
        tokio::task::spawn_blocking(move||{
            let (id,text)=active.store.read(|c|{
                let id:String=c.query_row("SELECT a.id FROM attachments a JOIN turns t ON a.turn_id=t.id
                  JOIN conversations c ON t.conversation_id=c.id WHERE c.client_id=? AND a.client_id=? AND a.kind='pdf'",
                  params![active.chat,key],|r|r.get(0))?;
                let mut stmt=c.prepare("SELECT text FROM pdf_pages WHERE attachment_id=? AND page=?")?;
                let mut text=vec![];
                for n in &pages{text.push(stmt.query_row(params![id,n],|r|r.get::<_,String>(0))?);}
                Ok((id,text))
            }).map_err(|_|"找不到此附件或所选页面")?;
            if image{
                let path=file_path(&active.files,&id).map_err(|_|STORAGE_ERROR)?.with_extension("pdf");
                crate::pdf::render(&fs::read(path).map_err(|_|STORAGE_ERROR)?,&pages).map_err(|_|"无法渲染 PDF".to_string())
            }else{Ok(text)}
        }).await.map_err(|_|STORAGE_ERROR)?
    }
}

impl turn::Active {
    pub async fn pdf_names(&self) -> HashMap<String, String> {
        let active = self.clone();
        tokio::task::spawn_blocking(move||active.store.read(|c|{
            let mut q=c.prepare("SELECT a.client_id,a.description FROM attachments a JOIN turns t ON a.turn_id=t.id
                JOIN conversations c ON t.conversation_id=c.id WHERE c.client_id=? AND a.kind='pdf'")?;
            let rows=q.query_map([active.chat],|r|Ok((r.get(0)?,r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<HashMap<_,_>>>()?)
        })).await.ok().and_then(Result::ok).unwrap_or_default()
    }
}
