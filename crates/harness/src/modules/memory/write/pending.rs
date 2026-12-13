//! Omit facts already handled by the tool. Keep other facts from the same turn.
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
