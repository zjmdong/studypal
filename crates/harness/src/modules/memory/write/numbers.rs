//! A mechanical guard for same-value decisions. Compare the sequence of
//! quantities, including signs and repetitions, without rounding.
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn agree(a: &str, b: &str) -> bool {
    let (Some(x), Some(y)) = (values(a), values(b)) else {
        return false;
    };
    if x == y {
        return true;
    }
    // A rate may spell out its unit denominator (一个月) or leave the
    // 1 implicit (每月). Expand only corresponding units, never discard
    // an unmatched number. Do not treat the last digit of 11 as a unit.
    static PERIOD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(每|一|1|１)个?(年|月|周|天|小时|分钟|秒)").unwrap());
    let units = |s: &str| {
        PERIOD
            .captures_iter(s)
            .map(|m| m[2].to_owned())
            .collect::<Vec<_>>()
    };
    let left = units(a);
    if left.is_empty() || left != units(b) {
        return false;
    }
    let expanded = |s: &str| values(&PERIOD.replace_all(s, "1${2}"));
    matches!((expanded(a), expanded(b)), (Some(x), Some(y)) if x == y)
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

#[derive(PartialEq)]
enum Kind {
    Scalar,
    Percent,
    Minutes,
    Clock,
}

fn values(raw: &str) -> Option<Vec<(Kind, i128)>> {
    // Only numeric notation and unit conversion are recognized here.
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"([+-]?)\s*([0-9十百千万]+(?:\.[0-9]+)?|\.[0-9]+|半)",
            r"\s*(个?半?小时|分钟|%|:[0-9]+|点(?:半|钟|[0-9十]+分?)?)?"
        ))
        .unwrap()
    });
    let text: String = raw
        .chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '负' | '−' => '-',
            '两' => '2',
            '〇' => '0',
            _ => "零一二三四五六七八九"
                .chars()
                .position(|d| d == c)
                .map_or(c, |d| (b'0' + d as u8) as char),
        })
        .collect();
    NUMBER
        .captures_iter(&text)
        .map(|cap| {
            let n = amount(&cap[2])?;
            let unit = cap.get(3).map_or("", |m| m.as_str());
            let (kind, value) = match unit {
                "%" => (Kind::Percent, n),
                "分钟" => (Kind::Minutes, n),
                "小时" | "个小时" => (Kind::Minutes, n.checked_mul(60)?),
                "半小时" | "个半小时" => {
                    (Kind::Minutes, n.checked_mul(60)?.checked_add(30 * SCALE)?)
                }
                "" => (Kind::Scalar, n),
                clock => {
                    let minutes = match &clock[clock.chars().next()?.len_utf8()..] {
                        "" | "钟" => 0,
                        "半" => 30,
                        m => integer(m.trim_end_matches('分'))?,
                    };
                    if n % SCALE != 0 || n >= 24 * SCALE || minutes >= 60 {
                        return None;
                    }
                    (Kind::Clock, n * 60 + minutes * SCALE)
                }
            };
            Some((kind, if &cap[1] == "-" { -value } else { value }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_equivalent_notation_and_units_in_both_directions() {
        for (a, b) in [
            ("两小时", "120 分钟"),
            ("２个小时", "一百二十分钟"),
            ("半小时", "三十分钟"),
            ("一个半小时", "1.5 小时"),
            ("目标 90 分", "目标九十分"),
            ("十五个", "15个"),
            ("九点半", "０９：３０"),
            ("9点05分", "09:05"),
            ("−０．５０", "-.5"),
            ("负二", "-2"),
            ("没有数量", "换个说法"),
            ("千米每小时", "换算千米每小时"),
            ("每个月读两册", "一个月读2本"),
            ("每周练3次", "一周练三次"),
        ] {
            assert!(agree(a, b) && agree(b, a), "{a} / {b}");
        }
    }

    #[test]
    fn rejects_changed_missing_or_unverifiable_numbers() {
        for (a, b) in [
            ("80", "90"),
            ("十五个", "五十个"),
            ("1.2", "12"),
            ("-1", "1"),
            ("2、3", "23"),
            ("2 和 3", "3 和 2"),
            ("每月两本", "一个月三本"),
            ("每月两本", "一周两本"),
            ("每月两本", "11个月两本"),
            ("每月两本", "两本1册"),
            ("5", "5和5"),
            ("1.000000001", "1"),
            ("1.0000000001", "1.0000000002"),
            ("9:30", "九点"),
            ("9:60", "10:00"),
            ("半小时", "15分钟"),
            ("10%", "10"),
            ("练习", "练习两个小时"),
            ("一百五", "105"),
            ("9007199254740992", "9007199254740993"),
        ] {
            assert!(!agree(a, b) && !agree(b, a), "{a} / {b}");
        }
    }
}
