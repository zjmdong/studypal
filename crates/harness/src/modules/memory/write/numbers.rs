//! Numeric evidence for quotations, grade provenance and proposed merges.
//! Only the latter may convert units or omit old details.
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

// Read entire numbers before punctuation folding. In particular 6 is
// neither the suffix of 96 nor a valid quotation of 9.6. Keep units
// outside the span so that a quotation must reproduce them verbatim.
pub(super) fn numerals(text: &str) -> impl Iterator<Item = (Range<usize>, Option<i128>)> + '_ {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?:[负−－-]\s*)?(?:[0-9０-９]+(?:[.．][0-9０-９]+)?|[.．][0-9０-９]+",
            r"|[零〇一二两三四五六七八九十百千万]+|半)"
        ))
        .unwrap()
    });
    NUMBER.find_iter(text).map(|m| {
        let literal = fold(m.as_str());
        let n = match literal.strip_prefix('-') {
            Some(rest) => amount(&digits(rest.trim_start())).map(|n| -n),
            None => amount(&digits(&literal)),
        };
        (m.range(), n)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::modules::memory) enum Part<'a> {
    Char(char),
    Number(i128),
    Literal(&'a str),
}

pub(in crate::modules::memory) fn key(text: &str) -> Vec<Part<'_>> {
    parts(text).into_iter().map(|(part, _)| part).collect()
}

// Each part carries its original byte range. This lets the tool save
// the student's actual text and mask exactly that span during extraction.
fn parts(text: &str) -> Vec<(Part<'_>, Range<usize>)> {
    let mut parts = vec![];
    let mut numbers = numerals(text).peekable();
    let mut until = 0;
    // Normalize the entire statement so separators such as the colon
    // between clock digits retain their left and right context.
    for ((pos, ch), (_, folded)) in text.char_indices().zip(super::normalized(text)) {
        if pos < until {
            continue;
        }
        if let Some((span, n)) = numbers.next_if(|(range, _)| range.start == pos) {
            let part = n.map_or_else(|| Part::Literal(&text[span.clone()]), Part::Number);
            until = span.end;
            parts.push((part, span));
        } else {
            for c in folded.into_iter().flat_map(char::to_lowercase) {
                parts.push((Part::Char(c), pos..pos + ch.len_utf8()));
            }
        }
    }
    parts
}

pub(super) fn non_score_unit(tail: &str) -> bool {
    tail.starts_with(['钟', '之', '米', '贝', '音', '组', '析', '类', '开'])
}

/// Find a contiguous source quote, allowing only the usual key folding
/// and equivalent numeric spelling. Preserve punctuation supplied verbatim.
pub fn quoted_text<'a>(statement: &'a str, quote: &str) -> Option<&'a str> {
    Some(&statement[quote_span(statement, quote)?])
}

pub(super) fn quote_span(statement: &str, quote: &str) -> Option<Range<usize>> {
    let needle = parts(quote);
    let prefix = &quote[..needle.first()?.1.start];
    let suffix = &quote[needle.last()?.1.end..];
    let source = parts(statement);
    let score = matches!(
        needle.as_slice(),
        [.., (Part::Number(_), _), (Part::Char('分'), _)]
    );
    let matched = source.windows(needle.len()).find(|window| {
        window.iter().zip(&needle).all(|(a, b)| a.0 == b.0)
            && !(score && non_score_unit(statement[window[needle.len() - 1].1.end..].trim_start()))
    })?;
    let mut start = matched.first()?.1.start;
    let mut end = matched.last()?.1.end;
    if statement[..start].ends_with(prefix) {
        start -= prefix.len();
    }
    if statement[end..].starts_with(suffix) {
        end += suffix.len();
    }
    Some(start..end)
}

pub(super) fn preserves(old: &str, new: &str, values: &[String]) -> bool {
    let new = fold(new);
    let Some(incoming) = scan(&new) else {
        return false;
    };
    if incoming.is_empty() && values.is_empty() {
        return true;
    }
    let old = fold(old);
    let Some(prior) = scan(&old) else {
        return values.is_empty() && incoming.iter().all(|x| x.ambiguous);
    };
    // Compare quantities across paraphrases, not the wording of generic
    // classifiers (e.g. 两本 vs 两册). An isolated 一 in the old text
    // needs a matching suffix: 一直 cannot substantiate 1份.
    // When the same literal classifier is available it binds its own
    // number. Matching a different field's number could hide a swap.
    let bound = |x: &Number| {
        x.classifier().is_some() && prior.iter().any(|p| p.classifier() == x.classifier())
    };
    let exists = |x: &Number| {
        let bind = bound(x);
        prior.iter().any(|p| {
            p.quantity() == x.quantity()
                && (!bind || p.classifier() == x.classifier())
                && (!p.ambiguous || p.after.chars().next() == x.after.chars().next())
        }) || x.is_rate_in(&old)
    };
    // Never trust an incomplete list to hide e.g. a changed 90, 十二 or 半小时.
    incoming.iter().all(|x| (x.ambiguous && !bound(x)) || exists(x))
        // Verify the whole declared number and any classifier against the
        // new wording. In particular, never match 2 inside 12.
        && values.iter().all(|s| {
            let text = fold(s);
            let Some(listed) = scan(&text) else { return false };
            // A model may copy a label as well as the quantities. It cannot
            // supply numeric evidence and must still be a literal quotation.
            if listed.is_empty() {
                let label = text.trim();
                return label.chars().any(char::is_alphabetic)
                    && new.replace('的', "").contains(&label.replace('的', ""))
                    && !incoming.iter().any(|x| x.after.starts_with(label));
            }
            let [claim] = listed.as_slice() else { return false };
            incoming.iter().any(|x| {
                x.value == claim.value && x.amount == claim.amount && x.before.ends_with(claim.before)
                    && x.after.starts_with(claim.after) && exists(x)
            })
        })
}

/// A deferred proposal may list a quantity from the student's statement
/// that was lost or converted while summarizing. In that case check both
/// texts independently against the old row. Never treat the list alone
/// as evidence, nor bypass the subsequent identity check.
pub(super) fn preserves_extracted(
    old: &str,
    fact: &str,
    statement: &str,
    values: &[String],
) -> bool {
    if preserves(old, fact, values) {
        // An empty declaration must not hide a new quantity omitted from fact.
        return preserves(old, statement, &[]);
    }
    !values.is_empty()
        && values
            .iter()
            .all(|v| numerals(v).next().is_some() && quoted_text(statement, v).is_some())
        && preserves(old, fact, &[])
        && preserves(old, statement, values)
}

#[test]
fn omitted_quantities_need_support_in_both_the_statement_and_old_row() {
    let old = "毕业作品做1个花盆";
    let fact = "毕业作品做花盆";
    let original = "我选定的毕业作品是花盆，做一个。";
    let values = ["一个".to_owned()];
    assert!(preserves_extracted(old, fact, original, &values));
    assert!(!preserves_extracted(old, fact, fact, &values));
    assert!(!preserves_extracted(old, "做两个花盆", original, &values));
    assert!(!preserves_extracted(
        old,
        fact,
        "做两个花盆",
        &["两个".to_owned()]
    ));
    assert!(!preserves_extracted(old, fact, "做两个花盆", &[]));
    assert!(!preserves_extracted(
        old,
        fact,
        "做一个还要另做两套",
        &values
    ));
    assert!(preserves_extracted(
        "练字半小时",
        "练字30分钟",
        "练字半个小时",
        &["半个小时".to_owned()]
    ));
}

// The exact-text shortcut has no model evidence. Compare *all* boundaries
// in order: punctuation folding must not turn "2、3" into "23".
pub(super) fn agree(a: &str, b: &str) -> bool {
    let (a, b) = (fold(a), fold(b));
    let (Some(x), Some(y)) = (scan(&a), scan(&b)) else {
        return false;
    };
    x.iter()
        .map(Number::quantity)
        .eq(y.iter().map(Number::quantity))
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Scalar,
    Percent,
    Seconds,
    Clock,
}

struct Number<'a> {
    value: (Unit, i128),
    // The declaration must quote the new value before unit conversion.
    amount: i128,
    before: &'a str,
    after: &'a str,
    ambiguous: bool,
}

impl Number<'_> {
    fn classifier(&self) -> Option<char> {
        if self.value.0 != Unit::Scalar {
            return None;
        }
        self.after.chars().next().filter(|c| c.is_alphabetic())
    }

    fn quantity(&self) -> (Unit, i128) {
        // 上午/下午 are the AM/PM fields of a 12-hour clock.
        let (unit, n) = self.value;
        let half_day = 12 * 60 * SCALE;
        if unit == Unit::Clock && (60 * SCALE..13 * 60 * SCALE).contains(&n) {
            if self.before.ends_with("下午") {
                return (unit, n % half_day + half_day);
            }
            if self.before.ends_with("上午") {
                return (unit, n % half_day);
            }
        }
        self.value
    }

    // A rate of one period can also be written 每周 or 每个月.
    fn is_rate_in(&self, old: &str) -> bool {
        if self.value != (Unit::Scalar, SCALE) {
            return false;
        }
        let tail = self.after.strip_prefix('个').unwrap_or(self.after);
        tail.chars().next().is_some_and(|u| {
            matches!(u, '年' | '月' | '周' | '天')
                && (old.contains(&format!("每{u}")) || old.contains(&format!("每个{u}")))
        })
    }
}

fn fold(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '负' | '−' => '-',
            _ => c,
        })
        .collect()
}

fn digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '两' => '2',
            '〇' => '0',
            _ => "零一二三四五六七八九"
                .chars()
                .position(|d| d == c)
                .map_or(c, |d| (b'0' + d as u8) as char),
        })
        .collect()
}

// Fixed-point arithmetic keeps close decimal values distinct. Unknown
// precision or overflow must never turn two invalid values into a match.
const SCALE: i128 = 1_000_000_000;

fn integer(mut text: &str) -> Option<i128> {
    // A lone magnitude is also used as a unit prefix, e.g. 千米.
    if let Some(n) = [("百", 100), ("千", 1000), ("万", 10000)]
        .into_iter()
        .find(|(s, _)| *s == text)
    {
        return Some(n.1);
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().ok();
    }
    let mut sum = 0;
    let mut last = 0;
    for (marker, unit) in [('万', 10000), ('千', 1000), ('百', 100), ('十', 10)] {
        if let Some((digits, rest)) = text.split_once(marker) {
            let digit = if marker == '十' && sum == 0 && digits.is_empty() {
                1
            } else {
                digits.parse::<i128>().ok()?
            };
            if !(1..=9).contains(&digit) {
                return None;
            }
            sum += digit * unit;
            text = rest;
            last = unit;
        }
    }
    if text.is_empty() {
        return Some(sum);
    }
    // A colloquial trailing digit after hundreds or thousands is ambiguous.
    let tail = text.parse::<i128>().ok()?;
    (tail < 10 && (last == 10 || text.starts_with('0'))).then_some(sum + tail)
}

fn amount(raw: &str) -> Option<i128> {
    if raw == "半" {
        return Some(SCALE / 2);
    }
    let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
    let fraction = fraction.trim_end_matches('0');
    let n = if whole.is_empty() { 0 } else { integer(whole)? }.checked_mul(SCALE)?;
    if fraction.is_empty() {
        return Some(n);
    }
    let places = 9usize.checked_sub(fraction.len())?;
    n.checked_add(fraction.parse::<i128>().ok()? * 10i128.pow(places as u32))
}

fn scan(text: &str) -> Option<Vec<Number<'_>>> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"([+-]?)\s*([0-9]+(?:\.[0-9]+)?|\.[0-9]+|[零〇一二两三四五六七八九十百千万]+|半)",
        r"\s*(个?半?小时|分钟|秒钟?|%|:[0-9]+|点(?:半|钟|[0-9零〇一二两三四五六七八九十]+分?)?)?"
    )).unwrap()
    });
    NUMBER
        .captures_iter(text)
        .map(|cap| {
            let token = cap.get(0)?;
            let n = amount(&digits(&cap[2]))?;
            let unit = cap.get(3).map_or("", |m| m.as_str());
            let (kind, value) = match unit {
                "%" => (Unit::Percent, n),
                "秒" | "秒钟" => (Unit::Seconds, n),
                "分钟" => (Unit::Seconds, n.checked_mul(60)?),
                "小时" | "个小时" => (Unit::Seconds, n.checked_mul(3600)?),
                "半小时" | "个半小时" => (
                    Unit::Seconds,
                    n.checked_mul(3600)?.checked_add(1800 * SCALE)?,
                ),
                "" => (Unit::Scalar, n),
                clock => {
                    let minutes = match &clock[clock.chars().next()?.len_utf8()..] {
                        "" | "钟" => 0,
                        "半" => 30,
                        m => integer(&digits(m.trim_end_matches('分')))?,
                    };
                    if n % SCALE != 0 || n >= 24 * SCALE || minutes >= 60 {
                        return None;
                    }
                    (Unit::Clock, n * 60 + minutes * SCALE)
                }
            };
            Some(Number {
                value: (kind, if &cap[1] == "-" { -value } else { value }),
                amount: n,
                before: text[..token.start()].trim_end(),
                after: text[token.end()..].trim_start(),
                ambiguous: &cap[2] == "一" && unit.is_empty() && cap[1].is_empty(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_span_keeps_original_digits_units_and_boundaries() {
        let original = "目标是九十六 分，练习２次。";
        let command = format!("请记住：{original}");
        assert_eq!(
            quoted_text(&command, "目标是96分练习两次。"),
            Some(original)
        );
        assert_eq!(quoted_text("196分，九十六分", "96分"), Some("九十六分"));
        assert_eq!(quoted_text("目标是９６分", "九十六分"), Some("９６分"));
        assert_eq!(key("九十六分"), key("96 分"));
        for (statement, quote) in [
            ("九十六分", "六分"),
            ("九十六分", "九十七分"),
            ("九十六分", "96次"),
            ("目标九十六分钟", "目标96分"),
            ("1:20", "1、20"),
            ("目标九十六分", "成绩96分"),
            ("九十六分", "目标96分"),
            ("一小时", "60分钟"),
            ("196分", "96分"),
            ("9.6分", "6分"),
            ("9、6分", "96分"),
            ("−96分", "96分"),
            ("x+5", "x-5"),
            ("九十六分", "。"),
        ] {
            assert!(
                quoted_text(statement, quote).is_none(),
                "{statement} / {quote}"
            );
        }
    }

    fn same(old: &str, new: &str, listed: &[&str]) -> bool {
        preserves(
            old,
            new,
            &listed.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_old_fact_can_be_more_specific() {
        assert!(same("打算做1个智能花盆", "智能花盆作品", &[]));
        assert!(same("一百五", "一直保持", &[]));
        assert!(same("每次提交1份报告", "每次提交报告", &[]));
        assert!(same("我先读题", "我一直先读一遍题", &[]));
        assert!(same("每周两次，每次十二页", "每次12页", &["十二页"]));
        assert!(same("每月读两本", "一个月看两册", &["一个月", "2册"]));
        assert!(same("每天9道练习题", "一天练九题", &["1天", "9题"]));
    }

    #[test]
    fn quantities_in_the_model_list_are_checked_against_both_sides() {
        for (a, b) in [
            ("一份", "１ 份"),
            ("两次", "2次"),
            ("十二页", "12 页"),
            ("九十分", "90 分"),
            ("两小时", "120分钟"),
            ("半小时", "三十分钟"),
            ("半个小时", "0.5 小时"),
            ("一个半小时", "90分钟"),
            ("60秒", "一分钟"),
            ("下午四点", "16:00"),
            ("十五个", "15个"),
            ("九点半", "０９：３０"),
            ("9点05分", "09:05"),
            ("−０．５０", "-.5"),
            ("负二", "-2"),
        ] {
            assert!(same(a, b, &[b]) && same(b, a, &[a]), "{a} / {b}");
        }
        assert!(same("每次一份", "提交一份", &["1 份"]));
        assert!(same(
            "每周两次，每次十二页",
            "每次12页，每周２次",
            &["十二页", "两次"]
        ));
        assert!(!same("写报告", "写一份报告", &["1份"]));
        assert!(!same("一直写", "写一份", &["1份"]));
        assert!(!same("12页", "十二页", &["2页"]));
        assert!(!same("12页", "十二页", &["12章"]));
        assert!(!same("2小时", "120分钟", &["2小时"]));
        assert!(!same("2页", "没有数量", &["2页"]));
        assert!(!same("2页", "两页", &[""]));
        assert!(!same("2页", "两页", &["虚构项"]));
        assert!(!same("2页", "两页", &["页"]));
        assert!(same(
            "每天练半小时钢琴",
            "钢琴练习30分钟",
            &["钢琴", "30分钟"]
        ));
    }

    #[test]
    fn a_partial_or_empty_list_cannot_conceal_a_new_value() {
        assert!(!same("每周2次", "每周2次，每次15分钟", &["2次"]));
        for (old, new) in [
            ("写报告", "写1份报告"),
            ("每周读两本", "每周读一本"),
            ("每周2次，每次12页", "每周12次，每次2页"),
            ("两次", "十二次"),
            ("30分钟", "30%"),
            ("半小时", "一小时"),
            ("上午九点", "下午九点"),
            ("30分钟", "30秒"),
            ("9:30", "九点"),
            ("09:05", "9:60"),
            ("1.2", "12"),
            ("−1", "1"),
            ("10%", "10"),
            ("2、3", "23"),
            ("1.000000001", "1"),
            ("一百五", "105"),
            ("1.0000000001", "1.0000000002"),
            ("9007199254740992", "9007199254740993"),
        ] {
            assert!(
                !same(old, new, &[]) && !same(old, new, &[new]),
                "{old} / {new}"
            );
        }
    }

    #[test]
    fn exact_match_shortcut_keeps_numeric_boundaries() {
        assert!(agree("第 １２ 页！", "第12页"));
        assert!(!agree("四点半", "16:30"));
        assert!(!agree("2、3", "23"));
        assert!(!agree("2 和 3", "3 和 2"));
        assert!(!agree("5", "5和5"));
        assert!(!agree("-1", "1"));
        assert!(!agree("0.25", "025"));
    }
}
