use super::super::{invalid, turn::Active, DbResult};
use rusqlite::{params, Transaction};
use studypal_harness::{
    modules::memory::{
        fts,
        vectors::decode,
        write::{enabled, matching_active, without_request},
    },
    store::now_ms,
};

// A deferred comparison may have linked a predecessor after the tool returned.
// Find it under the same lock as the undo, not in the original undo token.
fn retract(tx: &Transaction<'_>, id: &str, at: i64) -> DbResult<Option<String>> {
    // Keep the turn association so pending extraction cannot recreate this fact.
    if tx.execute(
        "UPDATE memory_items SET status='deleted',updated_at=max(updated_at+1,?3)
         WHERE id=?1 AND updated_at=?2 AND status='active'
           AND superseded_by IS NULL AND valid_to IS NULL",
        params![id, at, now_ms()],
    )? != 1
    {
        return Err(invalid());
    }
    tx.execute(
        "DELETE FROM memory_fts WHERE kind='item' AND ref_id=?",
        [id],
    )?;
    let mut q = tx.prepare(
        "SELECT id, status='superseded' AND valid_to IS NOT NULL
                    AND scope=(SELECT scope FROM memory_items WHERE id=?1)
         FROM memory_items WHERE superseded_by=?1 LIMIT 2",
    )?;
    let mut rows = q.query([id])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let old = row.get(0)?;
    if !row.get::<_, bool>(1)? || rows.next()?.is_some() {
        return Err(invalid());
    }
    Ok(Some(old))
}

pub(super) async fn restore(active: &Active, token: &str) -> anyhow::Result<()> {
    let (id, prior, at): (String, String, i64) = serde_json::from_str(token)?;
    anyhow::ensure!(
        matches!(prior.as_str(), "" | "active" | "pinned"),
        "invalid status"
    );
    let remember = prior.is_empty();
    let key = id.clone();
    let restored = active
        .store
        .write(move |tx| {
            if !enabled(tx)? {
                return Err(invalid());
            }
            let item = if remember {
                let Some(old) = retract(tx, &key, at)? else {
                    return Ok(None);
                };
                old
            } else {
                key
            };
            let (scope, text, tags, bytes): (String, String, String, Option<Vec<u8>>) = tx
                .query_row(
                    "SELECT scope,text,tags,embedding FROM memory_items WHERE id=?",
                    [&item],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?;
            // A newer save of this fact wins. Roll the whole undo back on conflict.
            if matching_active(tx, &scope, without_request(&text))?.is_some() {
                return Err(invalid());
            }
            let changed = if remember {
                tx.execute(
                    "UPDATE memory_items SET status='active',valid_to=NULL,superseded_by=NULL,
                     updated_at=max(updated_at+1,?1) WHERE id=?2 AND status='superseded'",
                    params![now_ms(), item],
                )?
            } else {
                tx.execute(
                    "UPDATE memory_items SET status=?,updated_at=max(updated_at+1,?)
                     WHERE id=? AND updated_at=? AND status='deleted'",
                    params![prior, now_ms(), item, at],
                )?
            };
            if changed != 1 {
                return Err(invalid());
            }
            let tags: Vec<String> = serde_json::from_str(&tags).map_err(|_| invalid())?;
            fts::index(tx, "item", &item, &format!("{text} {}", tags.join(" ")))?;
            Ok(Some((item, bytes.as_deref().and_then(decode))))
        })
        .await?;
    let mut index = active.vectors.write().unwrap_or_else(|p| p.into_inner());
    if remember {
        index.upsert(id, None);
    }
    if let Some((item, vector)) = restored {
        index.upsert(item, vector);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Active;
    use crate::conversations::{recall, Database};
    use serde_json::json;
    use std::sync::Arc;
    use studypal_harness::{
        llm::ErrorCode,
        registry::tool::{MemoryResults, ToolContext},
        testing::{FakeProvider, Script},
    };

    const OLD: &str = "我的期末数学目标是110分";
    const NEW: &str = "我的期末数学目标改成120分";
    const REPLACE: &str = r#"{"decision":"update","target":1,"slot":"期末数学目标","evidence":"数学目标改成120分","reason":"explicit_change"}"#;

    async fn save_pair(
        next: &str,
        script: Script,
        confirmation: Option<&str>,
    ) -> (tempfile::TempDir, Active, ToolContext, String, String) {
        assert!(crate::test_mode::data_dir().is_none());
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(Ok(dir.path().to_owned()));
        let chat = json!({"id":"test","title":"synthetic","updated":42,"messages":[]});
        db.db()
            .await
            .unwrap()
            .import(vec![chat], vec![])
            .await
            .unwrap();
        let mut active = db.bind("test", "first".into()).await.unwrap();
        let ctx = ToolContext::new(
            "test",
            "1",
            Arc::new(|_| {}),
            Default::default(),
            Arc::new(MemoryResults::default()),
        );
        let first = recall::tools(&active, &format!("请记住：{OLD}"))[1]
            .call(&ctx, json!({"text":OLD}))
            .await;
        active.anchor = "second".into();
        let provider =
            FakeProvider::with(std::iter::once(script).chain(confirmation.map(Script::answer)));
        let comparison = recall::Comparison {
            provider: &provider,
            model: "local",
            notify: Arc::new(|_, _| {}),
            flash: false,
            recorder: None,
        };
        let second = recall::for_turn(&active, &format!("请记住：{next}"), &[], Some(comparison))
            [1]
        .call(&ctx, json!({"text":next}))
        .await;
        assert_eq!(provider.calls(), 1 + usize::from(confirmation.is_some()));
        (
            dir,
            active,
            ctx,
            first.undo_token.unwrap(),
            second.undo_token.unwrap(),
        )
    }

    fn current(active: &Active) -> Vec<String> {
        active
            .store
            .read(|c| {
                let mut q = c.prepare(
                    "SELECT text FROM memory_items WHERE status='active' ORDER BY rowid",
                )?;
                let rows = q.query_map([], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
    }

    #[tokio::test]
    async fn explicit_replacement_and_undo_restore_one_searchable_goal() {
        let (_dir, active, ctx, old, new) =
            save_pair(NEW, Script::answer(REPLACE), Some(r#"{"yes":true}"#)).await;
        let tools = recall::tools(&active, "");
        assert_eq!(current(&active), [NEW]);
        let args = json!({"query":"数学目标"});
        let before = tools[0].call(&ctx, args.clone()).await.content;
        // One live board goal, plus a labelled prior version for this query.
        let (live, history) = before
            .split_once("[旧记录 · ")
            .expect("matching prior goal");
        assert!(live.contains(NEW) && !live.contains(OLD));
        assert!(history.contains(OLD) && history.contains(&format!("现行记录：{NEW}")));
        tools[1].undo(&ctx, &new).await.unwrap();
        assert!(tools[1].undo(&ctx, &new).await.is_err());
        assert!(tools[1].undo(&ctx, &old).await.is_err());
        assert_eq!(current(&active), [OLD]);
        let after = tools[0].call(&ctx, args).await.content;
        assert!(after.contains(OLD) && !after.contains(NEW));
        assert!(!after.contains("[旧记录 · "));
    }

    #[tokio::test]
    async fn undo_after_a_veto_only_removes_the_new_fact() {
        let (_dir, active, ctx, _, new) =
            save_pair(NEW, Script::answer(REPLACE), Some(r#"{"yes":false}"#)).await;
        assert_eq!(current(&active), [OLD, NEW]);
        recall::tools(&active, "")[1]
            .undo(&ctx, &new)
            .await
            .unwrap();
        assert_eq!(current(&active), [OLD]);
    }

    #[tokio::test]
    async fn failed_comparison_or_evidence_mismatch_keeps_both_facts() {
        for (text, reply) in [
            (NEW, Script::refuse(ErrorCode::Timeout, "timeout")),
            ("我的期末英语目标改成120分", Script::answer(REPLACE)),
            ("我的期末数学目标是120分", Script::answer(REPLACE)),
        ] {
            let (_dir, active, _, _, _) = save_pair(text, reply, None).await;
            assert_eq!(current(&active), [OLD, text]);
        }
    }
}
