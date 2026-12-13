//! A schedule may have multiple slots. Extract the slots before comparing
//! quantities so that the 一 in 周一 is not treated as a count.
use super::{numbers, without_request};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Default)]
struct Schedule<'a> {
    days: Vec<u8>,
    periods: Vec<&'a str>,
    rest: Vec<numbers::Part<'a>>,
    weekly: bool,
    daily: bool,
}

// 每周三次 and 每周12道题 are quantities, not days of the week.
fn quantity(day: &str, tail: &str) -> bool {
    static UNIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[十百千万次天道页本份套个章篇秒]|小时|分钟)").unwrap());
    // A weekday followed by a Chinese clock time (周一十点) is
    // unambiguous here. Keep the hour in the remaining text.
    static HOUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^十[一二]?[点时]").unwrap());
    if HOUR.is_match(tail.trim_start()) {
        return false;
    }
    let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    (day.starts_with(digit) && tail.starts_with(digit)) || UNIT.is_match(tail.trim_start())
}

impl<'a> Schedule<'a> {
    fn parse(text: &'a str) -> Self {
        static SLOT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"(每)?(?:周|星期|礼拜)\s*([一二三四五六日天1-7１-７])",
                r"|(每天)?(早上|上午|中午|下午|傍晚|晚上)"
            ))
            .unwrap()
        });
        let text = without_request(text);
        let mut result = Self::default();
        let mut start = 0;
        for cap in SLOT.captures_iter(text) {
            let token = cap.get(0).unwrap();
            if let Some(day) = cap.get(2) {
                if quantity(day.as_str(), &text[token.end()..]) {
                    continue;
                }
                result.weekly |= cap.get(1).is_some();
                result.days.push(match day.as_str() {
                    "一" | "1" | "１" => 1,
                    "二" | "2" | "２" => 2,
                    "三" | "3" | "３" => 3,
                    "四" | "4" | "４" => 4,
                    "五" | "5" | "５" => 5,
                    "六" | "6" | "６" => 6,
                    _ => 7,
                });
            } else {
                result.daily |= cap.get(3).is_some();
                result.periods.push(cap.get(4).unwrap().as_str());
            }
            // Keep quantities separated even if a slot moves in the sentence.
            result
                .rest
                .extend(numbers::key(&text[start..token.start()]));
            start = token.end();
        }
        result.rest.extend(numbers::key(&text[start..]));
        result
    }

    fn differs(&self, other: &Self) -> bool {
        fn changed<T: Eq>(a: &[T], b: &[T]) -> bool {
            !a.is_empty() && !b.is_empty() && a != b
        }
        changed(&self.days, &other.days) || changed(&self.periods, &other.periods)
    }
}

// A different slot alone cannot establish that the old schedule ended.
pub(super) fn only_slot_differs(old: &str, new: &str) -> bool {
    let (old, new) = (Schedule::parse(old), Schedule::parse(new));
    old.differs(&new) && old.weekly == new.weekly && old.daily == new.daily && old.rest == new.rest
}

// A statement can repeat the old slot, omit the activity or rephrase it.
// Whether it actually cancels that slot is left to independent verification.
pub(super) fn different_slots(old: &str, new: &str) -> bool {
    Schedule::parse(old).differs(&Schedule::parse(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_slots_separately_from_the_activity_and_its_numbers() {
        for (a, b) in [
            ("我每周一下午打羽毛球。", "请记住：我每周四下午打羽毛球。"),
            ("早上练口算", "晚上练口算"),
            ("周一十点练琴", "周四十点练琴"),
            ("每星期三上午我练字", "我每礼拜天傍晚练字。"),
            ("每周日中午背十个单词", "每周五晚上背10个单词"),
            ("我每天上午读书", "每天中午，我读书"),
            ("我周三学画", "我星期 ４学画"),
            ("周一9点练习", "周四９点练习"),
        ] {
            assert!(only_slot_differs(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("周三上数学课", "周五上物理课"),
            ("下周一考试", "本周二考试"),
            ("周三做十道题", "周四做11道题"),
            ("周一十点练琴", "周四十一点练琴"),
            ("周三下午1:20出发", "周四下午12:00出发"),
            ("周四听力", "周四练听力"),
        ] {
            assert!(!only_slot_differs(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn distinguish_real_changes_from_aliases_counts_and_omitted_details() {
        for (a, b) in [
            ("周日练琴", "礼拜天练琴"),
            ("星期四学画", "周4学画"),
            ("每周三次跑步", "每周五次跑步"),
            ("每周1小时", "每周2小时"),
            ("每周12道题", "每周22道题"),
            ("期中目标91分", "期中目标94分"),
            ("周一下午学琴", "星期一学琴"),
        ] {
            assert!(!different_slots(a, b), "{a} / {b}");
        }
        for (a, b) in [
            ("我每周一打球", "改到周四"),
            ("周一打球", "周一不打了，换成周四"),
            ("我早上练琴", "我练琴从早上挪到了晚上"),
        ] {
            assert!(different_slots(a, b), "{a} / {b}");
            assert!(!only_slot_differs(a, b), "{a} / {b}");
        }
    }
}
