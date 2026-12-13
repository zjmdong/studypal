use super::*;
use studypal_harness::agent::events::TurnStatus;
use studypal_harness::llm::{
    catalog::{ProviderId, Selection, DEFAULT_MODEL},
    Effort, Message, Reasoning,
};
use studypal_harness::runtime::turn::TurnReport;

pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0003_reasoning",
    logged: &[],
    sql: "ALTER TABLE conversations ADD COLUMN chat_settings TEXT;
         ALTER TABLE turns ADD COLUMN runtime_id TEXT;
         CREATE UNIQUE INDEX runtime_turn ON turns(runtime_id);
         ALTER TABLE turns ADD COLUMN thinking_ms INTEGER;
         ALTER TABLE turns ADD COLUMN thinking_tokens INTEGER;",
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub model: String,
    #[serde(default, with = "effort")]
    pub effort: Option<Effort>,
}
mod effort {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &Option<Effort>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(level) => level.serialize(s),
            None => s.serialize_str("none"),
        }
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Effort>, D::Error> {
        let v = String::deserialize(d)?;
        if v == "none" {
            return Ok(None);
        }
        serde_json::from_value(Value::String(v))
            .map(Some)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone)]
pub struct Active {
    pub(super) revision: i64,
    pub store: Store,
    pub vectors: modules::memory::vectors::Index,
    pub(super) files: PathBuf,
    pub(super) staging: Arc<TempDir>,
    pub has_pdf: bool,
    pub chat: String,
    pub anchor: String,
    pub settings: Settings,
}

pub(super) fn settings(c: &Connection, id: &str) -> DbResult<Settings> {
    let json: Option<String> = c
        .query_row(
            "SELECT chat_settings FROM conversations WHERE client_id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    json.map(|raw| serde_json::from_str(&raw).map_err(|_| invalid()))
        .transpose()
        .map(Option::unwrap_or_default)
}

impl Database {
    pub async fn bind(&self, chat: &str, anchor: String) -> Cmd<Active> {
        let db = self.db().await?;
        let id = chat.to_owned();
        let (settings, has_pdf, revision) = db
            .read(move |c| {
                let saved = settings(c, &id)?;
                let (has_pdf, revision) = c
                    .query_row(
                        "SELECT EXISTS(
                     SELECT 1 FROM attachments a
                     JOIN turns t ON t.id=a.turn_id
                     WHERE t.conversation_id=c.id AND a.kind='pdf'
                 ), attachment_revision
                 FROM conversations c WHERE client_id=?",
                        [&id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or_default();
                Ok((saved, has_pdf, revision))
            })
            .await?;
        Ok(Active {
            revision,
            store: db.store,
            vectors: db.vectors,
            files: db.files,
            staging: db.staging,
            has_pdf,
            chat: chat.into(),
            anchor,
            settings,
        })
    }
}

pub struct Visible {
    pub question: String,
    pub answer: String,
}

impl Active {
    pub fn apply(&self, selection: &mut Selection) {
        if selection.provider == Some(ProviderId::DeepSeek) && selection.model.id == DEFAULT_MODEL {
            if let Some(effort) = self.settings.effort {
                selection.reasoning = Reasoning::Effort(effort);
            }
        }
    }

    pub async fn record(
        &self,
        report: &TurnReport,
        model: &str,
        ms: u64,
        bill: super::stats::Bill,
        steps: Value,
        visible: Visible,
    ) -> Cmd<()> {
        let (chat, anchor, runtime, model) = (
            self.chat.clone(),
            self.anchor.clone(),
            report.turn_id.clone(),
            model.to_owned(),
        );
        let status = match report.status {
            TurnStatus::Completed => "ok",
            TurnStatus::Cancelled => "cancelled",
            TurnStatus::Failed => "error",
        };
        let context = report.ledgers.last().map(|l| l.snapshot(&chat).to_string());
        let usage = (!bill.requests.is_empty()).then_some(report.usage);
        let tokens = report.usage.reasoning;
        let reasoning: String = report
            .messages
            .iter()
            .filter_map(|m| match m {
                Message::Assistant {
                    reasoning_content, ..
                } => Some(reasoning_content.as_str()),
                _ => None,
            })
            .collect();
        // Never replay a half-built tool group or content that was still waiting for audio.
        let replay: Vec<_> = if report.status == TurnStatus::Completed {
            report
                .messages
                .iter()
                .filter(|m| matches!(m, Message::Assistant { .. } | Message::Tool { .. }))
                .collect()
        } else {
            vec![]
        };
        let revision = self.revision;
        let mut metadata = serde_json::json!({
            "reasoning_content": reasoning, "replay": replay,
        });
        if !visible.answer.trim().is_empty() {
            metadata["text"] = Value::String(visible.answer);
        }
        let metadata = metadata.to_string();
        self.store
            .write(move |tx| {
                let id = tx
                    .query_row(
                        "SELECT id FROM conversations WHERE client_id=?",
                        [chat],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?;
                let Some(id) = id else { return Ok(()) };
                let now = now_ms();
                // A live transcript and the last model chunk can cross in transit.
                tx.execute(
                    "INSERT INTO turns(
                         id, conversation_id, seq, started_at, capability, client_id
                     )
                     SELECT ?1, ?2, coalesce(max(seq),0)+1, ?3, 'tutor', ?4
                     FROM turns WHERE conversation_id=?2
                     ON CONFLICT(conversation_id,client_id) DO NOTHING",
                    params![new_id(), id, now, anchor],
                )?;
                let turn: String = tx.query_row(
                    "SELECT id FROM turns WHERE conversation_id=? AND client_id=?",
                    params![id, anchor],
                    |r| r.get(0),
                )?;
                tx.execute(
                    "UPDATE turns SET runtime_id=?, model=?, finished_at=?, status=?,
                            thinking_ms=?, thinking_tokens=?, steps_json=?
                     WHERE id=?",
                    params![
                        runtime,
                        model,
                        now,
                        status,
                        ms as i64,
                        tokens,
                        steps.to_string(),
                        turn
                    ],
                )?;
                tx.execute(
                    "UPDATE turns SET input_tokens=?, cached_tokens=?, output_tokens=?,
                            cost_cny=?, cost_usd=?, context_json=coalesce(?, context_json),
                            request_usage=?
                     WHERE id=?",
                    params![
                        usage.map(|u| u.input_tokens),
                        usage.map(|u| u.cached_tokens),
                        usage.map(|u| u.output_tokens),
                        bill.totals.map(|b| b[0]),
                        bill.totals.map(|b| b[1]),
                        context,
                        Value::Array(bill.requests).to_string(),
                        turn,
                    ],
                )?;
                let stale: bool = tx.query_row(
                    "SELECT c.attachment_revision<>? OR t.attachment_redacted
                     FROM turns t JOIN conversations c ON c.id=t.conversation_id
                     WHERE t.id=?",
                    params![revision, turn],
                    |r| r.get(0),
                )?;
                if stale {
                    tx.execute(
                        "UPDATE turns SET attachment_redacted=1,steps_json=NULL
                                WHERE id=?",
                        [&turn],
                    )?;
                    tx.execute(
                        "UPDATE model_messages SET content_json=json_object('text','附件已删除')
                         WHERE turn_id=? AND seq=1",
                        [&turn],
                    )?;
                    return Ok(());
                }
                // The next live question can arrive before the WebView persists either
                // caption. Keep an existing user row intact (it may carry attachments).
                tx.execute(
                    "INSERT INTO model_messages(id,turn_id,seq,role,content_json)
                     VALUES (?1,?2,0,'user',json_object('text',?3))
                     ON CONFLICT(turn_id,seq) DO NOTHING",
                    params![new_id(), turn, visible.question],
                )?;
                tx.execute(
                    "INSERT INTO model_messages(id, turn_id, seq, role, content_json)
                     VALUES(?1, ?2, 1, 'assistant', json_patch('{\"text\":\"\"}',?3))
                     ON CONFLICT(turn_id,seq) DO UPDATE SET
                         content_json=json_patch(model_messages.content_json,?3)",
                    params![new_id(), turn, metadata],
                )?;
                Ok(())
            })
            .await
            .map_err(|_| STORAGE_ERROR.to_string())
    }
}

#[tauri::command]
pub async fn turn_reasoning(db: State<'_, Database>, turn_id: String) -> Cmd<Value> {
    db.db().await?.read(move|c|{
        Ok(c.query_row("SELECT json_extract(m.content_json,'$.reasoning_content'),thinking_ms,thinking_tokens
            FROM turns t JOIN model_messages m ON m.turn_id=t.id AND m.seq=1
            WHERE t.runtime_id=?1 OR t.id=?1 OR t.client_id=?1",[turn_id],|r|Ok(serde_json::json!({
                "text":r.get::<_,Option<String>>(0)?.unwrap_or_default(),
                "ms":r.get::<_,Option<i64>>(1)?,"tokens":r.get::<_,Option<i64>>(2)?
            })))?)
    }).await
}

pub async fn warn(app: &tauri::AppHandle, chat: &str) -> Cmd<()> {
    use tauri::Manager;
    let db = app.state::<Database>().db().await?;
    let muted: bool = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(
             SELECT 1 FROM settings_kv WHERE key='thinking.muted' AND value_json='true'
         )",
                [],
                |r| r.get(0),
            )?)
        })
        .await?;
    if !muted {
        let _ = app.emit(
            "thinking_warning",
            serde_json::json!({
                "conversation_id":chat,
                "text":"开启思考后，实时学习的回答会明显变慢"
            }),
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn mute_thinking_warning(db: State<'_, Database>, muted: bool) -> Cmd<()> {
    db.db()
        .await?
        .store
        .write(move |tx| {
            tx.execute(
                "INSERT INTO settings_kv VALUES('thinking.muted',?)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                [muted.to_string()],
            )?;
            Ok(())
        })
        .await
        .map_err(|_| STORAGE_ERROR.to_string())
}

#[tauri::command]
pub async fn set_conversation_settings(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    live: State<'_, crate::session::Sessions>,
    id: String,
    settings: Settings,
) -> Cmd<()> {
    if id.is_empty() || settings.model.len() > 200 || settings.model.chars().any(char::is_control) {
        return Err("对话或模型无效".into());
    }
    let data = db.db().await?;
    let key = id.clone();
    let enabled =
        settings.effort.is_some() && (settings.model.is_empty() || settings.model == DEFAULT_MODEL);
    let value = serde_json::to_string(&settings).map_err(|_| STORAGE_ERROR.to_string())?;
    let changed = data
        .store
        .write(move |tx| {
            let was_on = self::settings(tx, &key)?.effort.is_some();
            tx.execute(
                "UPDATE conversations SET chat_settings=? WHERE client_id=?",
                params![value, key],
            )?;
            tx.execute(
                "INSERT INTO settings_kv VALUES('chat.last',?)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                [value],
            )?;
            Ok(enabled && !was_on)
        })
        .await
        .map_err(|_| STORAGE_ERROR.to_string())?;
    if changed && live.is_live(&id).await {
        warn(&app, &id).await?;
    }
    Ok(())
}
