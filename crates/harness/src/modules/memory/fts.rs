//! Tokenization shared by indexing, chat recall and the searchable memory list.
use jieba_rs::Jieba;
use regex::Regex;
use rusqlite::{params, Connection, Transaction};
use std::sync::LazyLock;

static SEGMENT: LazyLock<Jieba> = LazyLock::new(Jieba::new);

/// Non-overlapping literals for checking an extracted name. Do not expand
/// search synonyms, assign parts of speech or drop short words here.
pub(super) fn segments(text: &str) -> impl Iterator<Item = &str> {
    SEGMENT.cut(text, true).into_iter().map(|t| t.word)
}

static MATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[a-z0-9]+(?:\s*[\^*/+=−-]\s*[a-z0-9]+)+").unwrap());

pub fn tokens(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace('²', "^2").replace('³', "^3");
    let mut words: Vec<_> = SEGMENT
        .cut_for_search(&lower, true)
        .into_iter()
        .flat_map(|t| t.word.split(|c: char| !c.is_alphanumeric()))
        .filter(|w| {
            !w.is_empty()
                && !matches!(
                    *w,
                    "的" | "是" | "了" | "和" | "我" | "在" | "吗" | "the" | "a" | "is" | "of"
                )
        })
        .map(str::to_owned)
        .collect();
    // Preserve operators as well as the individual variables. FTS5 would otherwise
    // treat x+y and x-y as the very same two terms.
    for expression in MATH.find_iter(&lower) {
        use std::fmt::Write;
        let mut term = String::from("expr");
        for b in expression
            .as_str()
            .replace('−', "-")
            .bytes()
            .filter(|b| !b.is_ascii_whitespace())
        {
            write!(term, "{b:02x}").unwrap();
        }
        words.push(term);
    }
    words
}

pub fn index(tx: &Transaction<'_>, kind: &str, id: &str, text: &str) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM memory_fts WHERE kind=? AND ref_id=?",
        params![kind, id],
    )?;
    tx.execute(
        "INSERT INTO memory_fts(kind,ref_id,tokens) VALUES(?,?,?)",
        params![kind, id, tokens(text).join(" ")],
    )?;
    Ok(())
}

pub fn search(c: &Connection, query: &str) -> rusqlite::Result<Vec<(String, String)>> {
    let mut terms = tokens(query);
    terms.truncate(128);
    terms.sort();
    terms.dedup();
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let expr = terms
        .iter()
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut stmt = c.prepare(
        "SELECT kind,ref_id FROM memory_fts WHERE memory_fts MATCH ?
        ORDER BY bm25(memory_fts),ref_id LIMIT 50",
    )?;
    let rows = stmt.query_map([expr], |r| Ok((r.get(0)?, r.get(1)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_english_formulas_and_reindex() {
        let (_dir, db) = super::super::database();
        db.write_blocking(|tx| {
            for (id, text) in [
                ("a", "学习分式的因式分解"),
                ("b", "Practice English pronunciation"),
                ("c", "x-y"),
                ("d", "x + y"),
                ("e", "y=x²"),
            ] {
                index(tx, "item", id, text)?;
            }
            index(tx, "episode", "ep", "背诵古诗")?;
            for (query, id) in [
                ("因式分解", "a"),
                ("PRONUNCIATION", "b"),
                ("x+y", "d"),
                ("x−y", "c"),
                ("y=x^2", "e"),
                ("古诗", "ep"),
            ] {
                assert_eq!(search(tx, query)?[0].1, id);
            }
            index(tx, "item", "b", "词汇")?;
            assert!(search(tx, "pronunciation")?.is_empty());
            assert!(search(tx, "* \" ()")?.is_empty());
            assert!(search(tx, "OR NEAR ' DROP TABLE")?.is_empty());
            Ok(())
        })
        .unwrap();
    }
}
