//! An explicit save takes priority over extraction. If comparison failed in
//! the foreground, reconcile the original save even if extraction omits it.
use super::*;

// Omit only the portion that was actually saved. This also works for a
// paraphrase merged into a different wording and subsequently deleted.
// Mask normalized byte offsets on a character boundary, preserving everything
// else (including punctuation) for verbatim quote validation.
pub(super) fn unconfirmed(c: &Connection, source: &[Source]) -> crate::store::Result<Vec<Source>> {
    let mut stmt = c.prepare(
        "SELECT quote_start,quote_end FROM memory_remembered
         WHERE turn_id=? AND quote_start IS NOT NULL AND quote_end IS NOT NULL",
    )?;
    let mut remaining = Vec::new();
    for item in source {
        let ranges = stmt
            .query_map([&item.id], |r| {
                Ok(r.get::<_, i64>(0)? as usize..r.get::<_, i64>(1)? as usize)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if ranges.is_empty() {
            remaining.push(item.clone());
            continue;
        }
        let mut offset = 0;
        let mut text = String::new();
        for (ch, folded) in normalized(&item.text) {
            let len: usize = folded
                .into_iter()
                .flat_map(char::to_lowercase)
                .map(char::len_utf8)
                .sum();
            if !ranges.iter().any(|r| r.contains(&offset)) {
                text.push(ch);
            }
            offset += len;
        }
        let text = without_request(text.trim());
        if !key(text).is_empty() {
            remaining.push(Source {
                id: item.id.clone(),
                text: text.into(),
            });
        }
    }
    Ok(remaining)
}

// Don't edit a confirmation, a later board edit, or an already resolved change.
const PENDING: &str = "
    SELECT r.turn_id,m.id,m.text,m.created_at
    FROM memory_remembered r JOIN memory_items m ON m.id=r.item_id
    JOIN turns t ON t.id=r.turn_id
    WHERE r.turn_id IN (SELECT value FROM json_each(?1))
      AND m.status='active' AND m.scope=?2 AND m.valid_to IS NULL
      AND NOT EXISTS(SELECT 1 FROM memory_history WHERE item_id=m.id)
      AND json_extract(m.sources,'$[0]')=r.turn_id
      AND NOT EXISTS(SELECT 1 FROM memory_items WHERE superseded_by=m.id)
      AND NOT EXISTS(SELECT 1 FROM settings_kv WHERE key='memory.after'
                         AND t.started_at<=CAST(value_json AS INTEGER))";

impl Writer<'_> {
    pub(super) async fn finish_pending(&self, source: &[Source]) -> anyhow::Result<usize> {
        let ids = json!(source.iter().map(|s| &s.id).collect::<Vec<_>>()).to_string();
        let scope = format!("project:{}", self.project);
        let pending = self.store.read(|c| {
            let mut q = c.prepare(PENDING)?;
            let rows = q.query_map(params![ids, scope], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })?;
        let mut count = 0;
        for (turn, id, text, at) in pending {
            let Some(statement) = source
                .iter()
                .find(|s| s.id == turn && key(&s.text).contains(&key(&text)))
            else {
                continue;
            };
            let vector = self
                .encoder
                .map(|m| m.encode(Input::Query, &text))
                .transpose()?;
            let Decision::Replace(old) = self
                .decide(&text, &statement.text, vector.as_ref(), Some(&id))
                .await?
            else {
                continue;
            };
            if old.revision > at || !old.applies_to(&scope) || self.cancel.is_cancelled() {
                continue;
            }
            let scope = scope.clone();
            let removed = self
                .store
                .write(move |tx| {
                    if !enabled(tx)? || !old.current(tx)? {
                        return Ok(None);
                    }
                    let check = format!(
                        "SELECT EXISTS(SELECT 1 FROM ({PENDING})
                    WHERE id=?3 AND text=?4 AND created_at=?5)"
                    );
                    let unchanged = tx.query_row(
                        &check,
                        params![json!([turn]).to_string(), scope, id, text, at],
                        |r| r.get::<_, bool>(0),
                    )?;
                    if !unchanged {
                        return Ok(None);
                    }
                    // Preserve a global preference's visibility. Keep the saved
                    // revision intact for the foreground tool's undo token.
                    tx.execute(
                        "UPDATE memory_items SET scope=?,type=? WHERE id=?",
                        params![old.scope, old.kind, id],
                    )?;
                    supersede(tx, &old.id, &id, now_ms())?;
                    Ok(Some(old.id))
                })
                .await?;
            if let Some(id) = removed {
                self.index
                    .write()
                    .unwrap_or_else(|p| p.into_inner())
                    .upsert(id, None);
                count += 1;
            }
        }
        Ok(count)
    }
}
