//! A genuine quotation does not make the extractor's own remarks student facts.
use super::{
    numbers::{key, Part},
    Fact, Source,
};

fn contains(source: &[Part<'_>], phrase: &[Part<'_>]) -> bool {
    !phrase.is_empty() && source.windows(phrase.len()).any(|w| w == phrase)
}

// Require a shared adjacent pair, not a coincidental character. A complete
// literal (including a single numeric value) can stand on its own.
fn anchored(source: &[Part<'_>], phrase: &[Part<'_>]) -> bool {
    contains(source, phrase) || phrase.windows(2).any(|pair| contains(source, pair))
}

pub(super) fn supported(fact: &Fact, remaining: &[Source]) -> bool {
    let text = key(&fact.text);
    let quote = key(&fact.quote);
    if contains(&quote, &text) {
        return true;
    }
    // A trailing score unit can be implicit in the student's wording.
    // unsupported_outcome still verifies the value and the student's intent.
    if matches!(quote.last(), Some(Part::Number(_)))
        && text.strip_suffix(&[Part::Char('分')]) == Some(quote.as_slice())
    {
        return true;
    }
    if !anchored(&text, &quote) {
        return false;
    }
    // A compressed or reordered fact can use the subject from elsewhere in
    // the same turn. Never borrow evidence from a masked span or another turn.
    remaining
        .iter()
        .filter(|s| fact.sources.contains(&s.id))
        .any(|s| {
            let source = key(&s.text);
            if !contains(&source, &quote) {
                return false;
            }
            // Wrapping the quotation in commentary supplies no independent
            // evidence for anything said outside the quotation.
            if text
                .windows(quote.len())
                .position(|w| w == quote)
                .is_some_and(|pos| {
                    !anchored(&source, &text[..pos])
                        && !anchored(&source, &text[pos + quote.len()..])
                })
            {
                return false;
            }
            fact.text
                .split(['。', '！', '？', '，', '；', ',', ';', '!', '?', '\n'])
                .map(key)
                .all(|clause| clause.is_empty() || anchored(&source, &clause))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(source: &str, quote: &str, text: &str) -> bool {
        let turns = [Source {
            id: "t".into(),
            text: source.into(),
        }];
        let fact = Fact {
            sources: vec!["t".into()],
            quote: quote.into(),
            text: text.into(),
            tags: vec![],
            kind: "note".into(),
        };
        assert!(fact.valid(&turns));
        supported(&fact, &turns)
    }

    #[test]
    fn a_citation_is_not_evidence_for_an_explanation() {
        for (source, text) in [
            (
                "这个",
                "该材料只有“这个”一词，未包含明确表达出的持久学习事实。",
            ),
            ("去图书馆", "缺少信息"),
            ("下一项", "仅出现“下一项”"),
            ("读书", "读书不是事实"),
            ("本月我每天练琴", "每天练琴。内容不够详细。"),
        ] {
            assert!(!check(source, source, text), "{text}");
        }
    }

    #[test]
    fn short_literal_and_compressed_student_facts_are_supported() {
        assert!(check("我还学琴", "学琴", "学琴"));
        assert!(check("目标九十六", "目标九十六", "目标96分"));
        assert!(!check("目标九十六", "目标九十六", "目标96分未提供"));
        assert!(check(
            "我生物考了76分，下次目标是九十六分",
            "下次目标是九十六分",
            "生物目标96分"
        ));
        assert!(check(
            "这学期社团排练我改到周六了",
            "周六",
            "社团排练改为周六"
        ));
        assert!(check(
            "以后我每周读四本哲学书",
            "每周读四本哲学书",
            "哲学书每周读4本"
        ));
    }
}
