//! Explicit board operations may inspect saved items even while automatic recall is off.
use super::*;
use modules::memory::{
    fts,
    retrieval::{search, Query},
    vectors::{blob, Flat},
    write::{enabled, history},
};
use serde_json::json;
use studypal_harness::embedding::Input;

fn items(c: &Connection, kind: Option<&str>, project: Option<&str>) -> DbResult<Vec<Value>> {
    let mut stmt = c.prepare(
        "SELECT json_object('id',id,'text',text,'type',type,'scope',scope,
             'tags',json(tags),'sources',json(sources),'status',status,
             'pinned',json(CASE status WHEN 'pinned' THEN 'true' ELSE 'false' END),
             'importance',importance,'confidence',confidence,'created_at',created_at,
             'updated_at',updated_at,
             'last_used_at',last_used_at,'use_count',use_count)
         FROM memory_items
         WHERE status IN ('active','pinned') AND valid_from<=?1
           AND (valid_to IS NULL OR valid_to>?1)
           AND (?2 IS NULL OR type=?2) AND (?3 IS NULL OR scope='project:'||?3)
         ORDER BY status='pinned' DESC,updated_at DESC,id",
    )?;
    let mut rows = stmt.query(params![now_ms(), kind, project])?;
    let mut result = vec![];
    while let Some(row) = rows.next()? {
        result.push(serde_json::from_str(&row.get::<_, String>(0)?).map_err(|_| invalid())?)
    }
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn memory_list(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    r#type: Option<String>,
    query: Option<String>,
    project_id: Option<String>,
) -> Cmd<Vec<Value>> {
    crate::embedding::sync(&app, false).await?;
    let db = db.db().await?;
    let index = db.vectors.clone();
    db.read(move |c| {
        let (kind, project) = (r#type.as_deref(), project_id.as_deref());
        let mut rows = items(c, kind, project)?;
        if let Some(text) = query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let vector = if enabled(c)? {
                crate::embedding::current().and_then(|m| m.encode(Input::Query, text).ok())
            } else {
                None
            };
            let q = Query {
                text,
                vector: vector.as_ref(),
                project: project.unwrap_or(""),
                only_project: project,
                matches_only: true,
                kind,
                now: now_ms(),
                limit: 100,
                budget: u64::MAX,
                ..Default::default()
            };
            let hits = search(c, &index.read().unwrap_or_else(|p| p.into_inner()), &q)?;
            let ranks: HashMap<_, _> = hits
                .into_iter()
                .enumerate()
                .map(|(i, h)| (h.id, i))
                .collect();
            let rank = |v: &Value| {
                v["id"]
                    .as_str()
                    .and_then(|id| ranks.get(id))
                    .copied()
                    .unwrap_or(usize::MAX)
            };
            rows.retain(|v| {
                rank(v) != usize::MAX || v["text"].as_str().is_some_and(|s| s.contains(text))
            });
            rows.sort_by_key(rank);
        }
        Ok(rows)
    })
    .await
}

enum Edit {
    Text(String),
    Pin(bool),
    Delete,
}
async fn edit(db: HistoryDb, id: String, op: Edit) -> Cmd<()> {
    let embedding = if let Edit::Text(text) = &op {
        if text.is_empty() || text.chars().count() > 120 {
            return Err("记忆内容应为 1 到 120 个字".into());
        }
        let input = text.clone();
        let store = db.store.clone();
        tokio::task::spawn_blocking(move || {
            if !store.read(|c| Ok(enabled(c)?)).ok()? {
                return None;
            }
            let model = crate::embedding::current()?;
            Some((
                model.version().to_string(),
                model.encode(Input::Passage, &input).ok()?,
            ))
        })
        .await
        .map_err(|_| STORAGE_ERROR)?
    } else {
        None
    };
    let key = id.clone();
    let saved = db
        .store
        .write(move |tx| {
            let tags: String = tx.query_row(
                "SELECT tags FROM memory_items
                 WHERE id=? AND status IN ('active','pinned')",
                [&key],
                |r| r.get(0),
            )?;
            let now = now_ms();
            match op {
                Edit::Text(text) => {
                    history(tx, &key, "manual")?;
                    let encoding = if enabled(tx)? { embedding } else { None };
                    let (version, bytes) = encoding
                        .as_ref()
                        .map(|(name, v)| (Some(name), Some(blob(v))))
                        .unwrap_or_default();
                    tx.execute(
                        "UPDATE memory_items
                         SET text=?,updated_at=?,embed_model=?,embedding=?
                         WHERE id=?",
                        params![text, now, version, bytes, key],
                    )?;
                    fts::index(tx, "item", &key, &format!("{text} {tags}"))?;
                    Ok(Some(encoding.map(|(_, v)| v)))
                }
                Edit::Pin(pin) => {
                    tx.execute(
                        "UPDATE memory_items SET status=?,updated_at=? WHERE id=?",
                        params![if pin { "pinned" } else { "active" }, now, key],
                    )?;
                    Ok(None)
                }
                Edit::Delete => {
                    tx.execute(
                        "UPDATE memory_items SET status='deleted',updated_at=? WHERE id=?",
                        params![now, key],
                    )?;
                    tx.execute("DELETE FROM memory_fts WHERE ref_id=?", [key])?;
                    Ok(Some(None))
                }
            }
        })
        .await
        .map_err(|_| "记忆不存在或无法修改")?;
    if let Some(vector) = saved {
        db.vectors
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .upsert(id, vector);
    }
    Ok(())
}

#[tauri::command]
pub async fn memory_update(db: State<'_, Database>, id: String, text: String) -> Cmd<()> {
    edit(db.db().await?, id, Edit::Text(text.trim().into())).await
}
#[tauri::command]
pub async fn memory_pin(db: State<'_, Database>, id: String, pinned: bool) -> Cmd<()> {
    edit(db.db().await?, id, Edit::Pin(pinned)).await
}
#[tauri::command]
pub async fn memory_delete(db: State<'_, Database>, id: String) -> Cmd<()> {
    edit(db.db().await?, id, Edit::Delete).await
}
#[cfg(test)]
pub(crate) async fn delete_for_probe(db: &Database, id: String) -> Cmd<()> {
    edit(db.db().await?, id, Edit::Delete).await
}
#[tauri::command]
pub async fn memory_enabled(db: State<'_, Database>) -> Cmd<bool> {
    db.db().await?.read(|c| Ok(enabled(c)?)).await
}

fn skip_past(tx: &Transaction<'_>) -> DbResult<()> {
    tx.execute(
        "INSERT INTO settings_kv(key,value_json)
         SELECT 'memory.cursor.'||conversation_id,CAST(max(seq) AS TEXT)
         FROM turns GROUP BY conversation_id
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
        [],
    )?;
    tx.execute(
        "INSERT INTO settings_kv VALUES('memory.after',?)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
        [now_ms().to_string()],
    )?;
    Ok(())
}

#[tauri::command]
pub async fn set_memory_enabled(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    enabled: bool,
) -> Cmd<()> {
    let data = db.db().await?;
    data.store
        .write(move |tx| {
            if enabled && !self::enabled(tx)? {
                skip_past(tx)?;
            }
            tx.execute(
                "INSERT INTO settings_kv VALUES('memory.enabled',?)
                 ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
                [enabled.to_string()],
            )?;
            Ok(())
        })
        .await
        .map_err(|_| STORAGE_ERROR.to_string())?;
    crate::embedding::sync(&app, true).await
}

async fn clear(db: HistoryDb) -> Cmd<()> {
    db.store
        .write(|tx| {
            tx.execute_batch(
                "DELETE FROM memory_fts;
                 DELETE FROM memory_episodes;
                 DELETE FROM memory_items;
                 DELETE FROM settings_kv WHERE key LIKE 'memory.cursor.%' OR key='memory.profile';",
            )?;
            skip_past(tx)
        })
        .await
        .map_err(|_| STORAGE_ERROR)?;
    *db.vectors.write().unwrap_or_else(|p| p.into_inner()) = Flat::default();
    Ok(())
}
#[tauri::command]
pub async fn memory_clear(db: State<'_, Database>) -> Cmd<()> {
    clear(db.db().await?).await
}

fn export(c: &Connection, format: &str) -> DbResult<String> {
    let items = items(c, None, None)?;
    let mut q = c.prepare("SELECT id,summary_json FROM memory_episodes ORDER BY ended_at,id")?;
    let mut rows = q.query([])?;
    let mut episodes = vec![];
    while let Some(row) = rows.next()? {
        let summary: Value =
            serde_json::from_str(&row.get::<_, String>(1)?).map_err(|_| invalid())?;
        episodes.push(json!({"id":row.get::<_,String>(0)?,"summary":summary}));
    }
    match format.to_ascii_lowercase().as_str() {
        "json" => Ok(json!({"items":items,"episodes":episodes}).to_string()),
        "md" | "markdown" => {
            let mut out = String::from("# 学习记忆\n");
            for item in items {
                out.push_str(&format!(
                    "\n- [{}] {}",
                    item["type"].as_str().unwrap_or_default(),
                    item["text"].as_str().unwrap_or_default()
                ));
            }
            out.push_str("\n\n## 学习片段\n");
            for e in episodes {
                out.push_str(&format!(
                    "\n- {}",
                    e["summary"]["summary"].as_str().unwrap_or_default()
                ));
            }
            Ok(out)
        }
        _ => Err(invalid()),
    }
}
#[tauri::command]
pub async fn memory_export(db: State<'_, Database>, format: String) -> Cmd<String> {
    db.db().await?.read(move |c| export(c, &format)).await
}

/// Writes the export to the Downloads folder and returns the new file's name.
#[tauri::command]
pub async fn memory_save(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    format: String,
) -> Cmd<String> {
    use std::io::Write;
    use tauri::Manager;
    let text = memory_export(db, format.clone()).await?;
    let folder = match crate::test_mode::data_dir() {
        Some(folder) => folder,
        None => app.path().download_dir().map_err(|_| "找不到下载目录")?,
    };
    tokio::task::spawn_blocking(move || {
        let mut file = tempfile::Builder::new()
            .prefix("StudyPal-memory-")
            .suffix(if format == "json" { ".json" } else { ".md" })
            .tempfile_in(folder)
            .map_err(|_| "导出失败")?;
        file.write_all(text.as_bytes()).map_err(|_| "导出失败")?;
        let (_, path) = file.keep().map_err(|_| "导出失败")?;
        let name = path.file_name().unwrap_or_default();
        Ok(name.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| "导出失败")?
}

fn sources(c: &Connection, id: &str) -> DbResult<Vec<Value>> {
    let mut q = c.prepare(
        "SELECT s.value,t.seq,t.client_id,c.client_id,c.title
         FROM memory_items m
         JOIN json_each(m.sources) s
         LEFT JOIN turns t ON t.id=s.value
         LEFT JOIN conversations c ON c.id=t.conversation_id
         WHERE m.id=? AND m.status IN ('active','pinned')
         ORDER BY s.key",
    )?;
    let rows = q.query_map([id], |r| {
        Ok(json!({
            "turn_id": r.get::<_,String>(0)?,
            "seq": r.get::<_,Option<i64>>(1)?,
            "anchor": r.get::<_,Option<String>>(2)?,
            "conversation_id": r.get::<_,Option<String>>(3)?,
            "conversation_title": r.get::<_,Option<String>>(4)?
        }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[tauri::command]
pub async fn memory_sources(db: State<'_, Database>, id: String) -> Cmd<Vec<Value>> {
    db.db().await?.read(move |c| sources(c, &id)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn edits_pin_delete_export_sources_and_clear_preserve_turns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
            .await
            .unwrap()
            .unwrap();
        db.store
            .write(|tx| {
                let p = default_project(tx)?;
                tx.execute(
                    "INSERT INTO conversations(
                         id,client_id,project_id,kind,created_at,updated_at
                     ) VALUES('c','chat',?,'text',0,0)",
                    [p],
                )?;
                tx.execute_batch(
                    r#"INSERT INTO turns(id,conversation_id,seq,started_at)
                       VALUES('t','c',1,0);
                       INSERT INTO memory_items(
                           id,text,type,sources,valid_from,created_at,updated_at
                       ) VALUES('m','复习数学','goal','["t"]',1,1,1);"#,
                )?;
                assert!(enabled(tx)?);
                assert_eq!(sources(tx, "m")?[0]["conversation_id"], "chat");
                Ok(())
            })
            .await
            .unwrap();
        assert!(edit(db.clone(), "m".into(), Edit::Text("".into()))
            .await
            .is_err());
        edit(db.clone(), "m".into(), Edit::Text("练习英语".into()))
            .await
            .unwrap();
        edit(db.clone(), "m".into(), Edit::Pin(true)).await.unwrap();
        db.read(|c| {
            assert_eq!(items(c, Some("goal"), None)?[0]["pinned"], true);
            assert!(items(c, Some("event"), None)?.is_empty());
            assert!(export(c, "json")?.contains("练习英语"));
            assert!(export(c, "markdown")?.contains("练习英语"));
            assert_eq!(fts::search(c, "英语")?.len(), 1);
            Ok(())
        })
        .await
        .unwrap();
        edit(db.clone(), "m".into(), Edit::Delete).await.unwrap();
        db.read(|c| {
            assert!(items(c, None, None)?.is_empty());
            assert!(!export(c, "json")?.contains("英语"));
            Ok(())
        })
        .await
        .unwrap();
        clear(db.clone()).await.unwrap();
        db.read(|c| {
            assert_eq!(
                c.query_row("SELECT count(*) FROM turns", [], |r| r.get::<_, i64>(0))?,
                1
            );
            assert_eq!(
                c.query_row("SELECT count(*) FROM memory_history", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    }
}
