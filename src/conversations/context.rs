use super::*;
use studypal_harness::agent::context::{AnsweredTurn, CONVERSATION_LIMIT};
use studypal_harness::channels::scene::Attachment;
use studypal_harness::llm::tokens::TokenEstimator;

// Upgrade existing desktop rows without duplicating binary attachments or timing data.
pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0002_context",
    logged: &[],
    sql: "INSERT OR IGNORE INTO model_messages(id,turn_id,seq,role,content_json)
          SELECT id,turn_id,role='assistant',role,
          json_object('text',json_extract(content_json,'$.text'),
          'attachments',json_extract(content_json,'$.attachments'))
          FROM display_messages WHERE role IN ('user','assistant') ORDER BY rowid DESC;",
};

impl Database {
    pub async fn history(&self, id: &str) -> Cmd<Vec<AnsweredTurn>> {
        let db = self.db().await?;
        let dir = db.files.clone();
        let id = id.to_owned();
        db.read(move |conn| history(conn, &dir, &id)).await
    }
}

fn camera(file: &Value) -> bool {
    file["camera"].as_bool().unwrap_or_else(|| {
        // Older versions used localized generated names and had no origin flag.
        matches!(
            file["name"].as_str(),
            Some("本轮纸面.jpg" | "指尖局部.jpg" | "Worksheet.jpg" | "Fingertip crop.jpg")
        )
    })
}

pub(super) fn history(conn: &Connection, dir: &Path, id: &str) -> DbResult<Vec<AnsweredTurn>> {
    let mut stmt = conn.prepare(
        "SELECT t.seq,q.content_json,a.content_json FROM conversations c
        JOIN turns t ON t.conversation_id=c.id
        JOIN model_messages q ON q.turn_id=t.id AND q.seq=0 AND q.role='user'
        JOIN model_messages a ON a.turn_id=t.id AND a.seq=1 AND a.role='assistant'
        WHERE c.client_id=?1 AND c.deleted=0 ORDER BY t.seq DESC",
    )?;
    let mut rows = stmt.query([id])?;
    let mut turns = Vec::new();
    let mut files_pending = true;
    let est = TokenEstimator::default();
    let mut cost = 0;
    while let Some(r) = rows.next()? {
        let parse = |i: usize| {
            serde_json::from_str::<Value>(&r.get::<_, String>(i)?).map_err(|_| invalid())
        };
        let (q, a) = (parse(1)?, parse(2)?);
        let question = q["text"].as_str().ok_or_else(invalid)?;
        let answer = a["text"].as_str().ok_or_else(invalid)?;
        if answer.trim().is_empty() {
            continue;
        }
        let mut attachments = Vec::new();
        if files_pending {
            for file in q["attachments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| !camera(f))
            {
                if let Some(key) = file["id"].as_str() {
                    if let Some(f) = load_file(conn, dir, id, key)? {
                        attachments.push(Attachment {
                            name: f.name,
                            images: f.images,
                            text: f.text,
                        });
                    }
                }
            }
            files_pending = attachments.is_empty();
        }
        turns.push(AnsweredTurn {
            replay: match a.get("replay") {
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| invalid())?,
                None => vec![],
            },
            seq: r.get::<_, u32>(0)?.into(),
            page_id: 0,
            question: question.to_owned(),
            answer: answer.to_owned(),
            attachments,
        });
        // Lower bound only. The assembler accounts for JSON, tools and images as a group.
        cost += est.text(question) + est.text(answer);
        if cost >= u64::from(CONVERSATION_LIMIT) {
            break;
        }
    }
    turns.reverse();
    Ok(turns)
}
