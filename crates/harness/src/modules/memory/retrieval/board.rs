//! The board is a stable snapshot. Only an overflow may invoke relevance ranking.
use super::{super::schedule::Recurrence, fuse, recorded_at, Flat, Query};
use crate::{agent::context::Entry, embedding::Vector, llm::tokens::TokenEstimator};
use rusqlite::{params, Connection};

pub struct Board {
    pub entries: Vec<Entry>,
    /// Question-dependent text is never part of the stable board prefix.
    pub agenda: Option<String>,
    /// The question can be narrowly scoped even when there is no agenda.
    pub single_period: bool,
    /// Per-entry estimates include the leading newline but not the common header.
    pub tokens: u64,
    pub overflow: bool,
    pub dropped: usize,
}

struct Item {
    entry: Entry,
    cost: u64,
    keep: bool,
    at: i64,
    placement: Placement,
}

enum Placement {
    Confirmed(u8, String),
    Mention(String, String),
    Untimed,
    Outside,
}

// Only current originals participate, and only after scope and budget selection.
// A stable sort retains board order among entries for the same time of day.
fn agenda(items: &[Item], heading: &str) -> Option<String> {
    let mut lines = Vec::new();
    let mut mentions: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut unknown = 0;
    for item in items {
        match &item.placement {
            Placement::Confirmed(order, line) => lines.push((*order, line)),
            Placement::Mention(scope, body) => {
                if let Some((_, group)) = mentions.iter_mut().find(|(s, _)| *s == scope) {
                    group.push(body);
                } else {
                    mentions.push((scope, vec![body]));
                }
            }
            Placement::Untimed => unknown += 1,
            Placement::Outside => {}
        }
    }
    if lines.is_empty() && mentions.is_empty() {
        return None;
    }
    lines.sort_by_key(|(order, _)| *order);
    let mut text = if lines.is_empty() {
        "没有能确定适用的安排".to_owned()
    } else {
        format!(
            "按记忆推算，{heading}适用的安排共 {} 项（请全部列出，不要合并或删减）：",
            lines.len()
        )
    };
    for (i, (_, line)) in lines.iter().enumerate() {
        text.push_str(&format!("\n{}. {line}", i + 1));
    }
    for (scope, group) in mentions {
        text.push_str(&format!(
            "\n另有 {} 条记录原文提到{scope}，但时间未能识别，请对照原文判断是否适用：",
            group.len()
        ));
        for body in group {
            text.push_str("\n- ");
            text.push_str(body);
        }
    }
    if unknown != 0 {
        text.push_str(&format!("\n另有 {unknown} 条记录未写明时间，见记忆块"));
    }
    Some(text)
}

// Read the current row and its immediate predecessor together. Never follow
// the chain through a deletion or into a different scope. Imported branches
// sharing a successor must still produce only one board entry.
const BOARD: &str = "
WITH prior AS (
    SELECT scope,superseded_by,text,valid_to,
           row_number() OVER (PARTITION BY scope,superseded_by
                              ORDER BY valid_to DESC,created_at DESC,id) AS n
    FROM memory_items
    WHERE status='superseded' AND superseded_by IS NOT NULL
      AND scope IN ('global',?1) AND valid_from<=?2 AND valid_to<=?2
)
SELECT m.id,m.type,m.text,m.created_at,m.status='pinned',p.text,p.valid_to
FROM memory_items m
LEFT JOIN prior p ON p.scope=m.scope AND p.superseded_by=m.id AND p.n=1
WHERE m.status IN ('active','pinned') AND m.scope IN ('global',?1)
  AND m.valid_from<=?2 AND (m.valid_to IS NULL OR m.valid_to>?2)
ORDER BY m.type,m.created_at,m.id";

/// All visible items in stable order. The board never uses the tool's date,
/// kind, pagination, deduplication or similarity filters. A required row is
/// indivisible, even if the protected subset alone exceeds the soft budget.
pub fn board(c: &Connection, index: &Flat, q: &Query<'_>) -> rusqlite::Result<Board> {
    board_with_encoder(c, index, q, |_| None)
}

/// Encode the question only if the board overflows and there is still room
/// for optional rows. An existing query vector can be reused directly.
pub fn board_with_encoder(
    c: &Connection,
    index: &Flat,
    q: &Query<'_>,
    encode: impl FnOnce(&str) -> Option<Vector>,
) -> rusqlite::Result<Board> {
    let threshold = q.now.saturating_sub(90 * 86_400_000);
    let est = TokenEstimator::default();
    let question = Recurrence::question_on(q.text, super::local_date(q.now));
    let mut stmt = c.prepare_cached(BOARD)?;
    let mut items = stmt
        .query_map(params![format!("project:{}", q.project), q.now], |row| {
            let at: i64 = row.get(3)?;
            let kind: String = row.get(1)?;
            let mut body: String = row.get(2)?;
            let schedule = Recurrence::parse(&body);
            // A recognized but different slot is conclusive. Only unparsed
            // current originals can go into the uncounted section.
            let placement = if let Some(time) = schedule {
                body.push_str(&time.label());
                match question
                    .as_ref()
                    .and_then(|(filter, _)| time.slot_for(filter))
                {
                    Some((order, period)) => {
                        Placement::Confirmed(order, format!("{period}：{body}"))
                    }
                    None => Placement::Outside,
                }
            } else if let Some(scope) = question
                .as_ref()
                .and_then(|(filter, _)| filter.literal_mention(&body))
            {
                Placement::Mention(scope, body.clone())
            } else {
                Placement::Untimed
            };
            let mut text = format!("[{kind} · {}] {body}", recorded_at(at));
            if let Some(old) = row.get::<_, Option<String>>(5)? {
                let date = recorded_at(row.get(6)?);
                text.push_str(&format!("\n（此前记为：{old}，于 {date} 更新）"));
            }
            Ok(Item {
                at,
                placement,
                keep: row.get::<_, bool>(4)? || at >= threshold,
                cost: est.text(&format!("\n{text}")),
                entry: Entry {
                    id: row.get(0)?,
                    text,
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let count = items.len();
    let mut tokens = items.iter().map(|x| x.cost).sum::<u64>();
    let overflow = tokens > q.budget;
    if overflow {
        tokens = items.iter().filter(|x| x.keep).map(|x| x.cost).sum();
        if tokens < q.budget {
            let optional = items
                .iter()
                .filter(|x| !x.keep)
                .map(|x| x.entry.id.as_str())
                .collect::<Vec<_>>();
            let encoded = if q.vector.is_none() {
                encode(q.text)
            } else {
                None
            };
            let query = Query {
                vector: q.vector.or(encoded.as_ref()),
                ..*q
            };
            let ranks = fuse(c, index, &query, &optional, None)?;
            let mut order = items
                .iter()
                .enumerate()
                .filter(|(_, x)| !x.keep)
                .map(|(i, x)| (i, ranks.get(&x.entry.id).copied().unwrap_or_default(), x.at))
                .collect::<Vec<_>>();
            order.sort_by(|a, b| {
                b.1.score
                    .total_cmp(&a.1.score)
                    .then_with(|| b.1.lexical.cmp(&a.1.lexical))
                    .then_with(|| b.2.cmp(&a.2))
            });
            // Continue past an oversized item so smaller originals can fit.
            // Mark first, then emit in board order, never rank order.
            for (pos, _, _) in order {
                let item = &mut items[pos];
                if item.cost <= q.budget - tokens {
                    item.keep = true;
                    tokens += item.cost;
                }
            }
        }
        items.retain(|x| x.keep);
    }
    Ok(Board {
        dropped: count - items.len(),
        single_period: question.as_ref().is_some_and(|(q, _)| q.single_period()),
        agenda: question.and_then(|(_, heading)| agenda(&items, &heading)),
        entries: items.into_iter().map(|x| x.entry).collect(),
        tokens,
        overflow,
    })
}
