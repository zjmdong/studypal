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
    fn parse(text: &'a str, keep_content: bool) -> Self {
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
            if keep_content {
                result
                    .rest
                    .extend(numbers::key(&text[start..token.start()]));
            }
            start = token.end();
        }
        if keep_content {
            result.rest.extend(numbers::key(&text[start..]));
        }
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
    let (old, new) = (Schedule::parse(old, true), Schedule::parse(new, true));
    old.differs(&new) && old.weekly == new.weekly && old.daily == new.daily && old.rest == new.rest
}

// A statement can repeat the old slot, omit the activity or rephrase it.
// Whether it actually cancels that slot is left to independent verification.
pub(crate) fn different_slots(old: &str, new: &str) -> bool {
    Schedule::parse(old, false).differs(&Schedule::parse(new, false))
}

// Changes in word order, omissions and these eight function words don't
// establish a change of plan. Count occurrences to keep new numbers and
// repeated content distinct. Interpret any added content in verification.
pub(super) fn no_change_content(old: &str, statement: &str) -> bool {
    fn content(text: &str) -> impl Iterator<Item = numbers::Part<'_>> {
        let text = text.trim();
        // 另外请记住 is a request prefix. Keep 另外 inside the fact.
        let text = text
            .strip_prefix("另外")
            .filter(|rest| without_request(rest) != *rest)
            .unwrap_or(text);
        const PARTICLES: &str = "我去都也要会的了";
        Schedule::parse(text, true)
            .rest
            .into_iter()
            .filter(|part| !matches!(part, numbers::Part::Char(c) if PARTICLES.contains(*c)))
    }
    let mut available = std::collections::HashMap::<_, usize>::new();
    for part in content(old) {
        *available.entry(part).or_default() += 1;
    }
    content(statement).all(|part| {
        let Some(count) = available.get_mut(&part) else {
            return false;
        };
        if *count == 0 {
            return false;
        }
        *count -= 1;
        true
    })
}

// A question can constrain either dimension independently. An unspecified
// weekday is not evidence that a practice takes place every day.
pub(crate) struct Recurrence<'a> {
    days: u8,
    periods: Vec<&'a str>,
}

impl<'a> Recurrence<'a> {
    fn parse(text: &'a str) -> Self {
        const WORKDAYS: u8 = 0b001_1111;
        const WEEKEND: u8 = 0b110_0000;
        let schedule = Schedule::parse(text, false);
        let mut days = 0;
        if text.contains("每天") {
            days |= WORKDAYS | WEEKEND;
        }
        if text.contains("工作日") {
            days |= WORKDAYS;
        }
        if text.contains("周末") {
            days |= WEEKEND;
        }
        for day in schedule.days {
            days |= 1 << (day - 1);
        }
        Self {
            days,
            periods: schedule.periods,
        }
    }

    pub(crate) fn question(text: &'a str) -> Option<Self> {
        let q = Self::parse(text);
        ((q.days != 0 && !text.contains("每天")) || !q.periods.is_empty()).then_some(q)
    }

    pub(crate) fn matches(&self, text: &str) -> bool {
        let item = Recurrence::parse(text);
        item.days != 0
            && (self.days == 0 || self.days & item.days != 0)
            && (self.periods.is_empty() || self.periods.iter().any(|p| item.periods.contains(p)))
    }
}

pub(crate) fn asks_weekday(question: &str) -> bool {
    !Schedule::parse(question, false).days.is_empty()
}

// Do not infer which day was cancelled from an ambiguous or abbreviated
// change. If the current quote mentions both days, leave it intact for the
// reader to interpret. The history query still sees both original quotes.
pub(crate) fn previous_day_only(question: &str, old: &str, new: &str) -> bool {
    let day = Recurrence::parse(question);
    if day.days.count_ones() != 1 {
        return false;
    }
    let before = Recurrence::parse(old).days;
    let after = Recurrence::parse(new).days;
    before == day.days && after.count_ones() == 1 && after != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_retired_day_requires_an_unambiguous_live_day() {
        let old = "每星期一去排练";
        let new = "排练挪到周五";
        assert!(previous_day_only("礼拜一有什么？", old, new));
        for (q, next) in [
            ("周五", new),
            ("周一和周五", new),
            ("周一", "从周一移到周五"),
            ("周一", "排练改在上午"),
            ("周一", "改成每天排练"),
            ("周一", "改成工作日排练"),
            ("周一", "改为每周五次"),
        ] {
            assert!(!previous_day_only(q, old, next));
        }
    }

    #[test]
    fn slots_and_particles_do_not_supply_new_content() {
        for (old, statement) in [
            (
                "我每周四晚上做生物题。",
                "另外请记住，我每周日晚上做生物题。",
            ),
            ("我周一去打球。", "请记住：周四，我也要去打球了。"),
            ("我每周一晚上会去操场跑步", "我每周四晚上跑步"),
            ("我每天早上做十道题", "每天晚上我要做10道题。"),
            ("周四去图书馆看书", "我看的书，都要周一去图书馆。"),
        ] {
            assert!(no_change_content(old, statement), "{old} / {statement}");
        }
        for statement in [
            "请记住：羽毛球现在周四打了",
            "请记住：我改到周四打羽毛球",
            "周一不打了，换成周四",
            "羽毛球，以后周四打。",
        ] {
            assert!(!no_change_content("我每周一下午打羽毛球", statement));
        }
        assert!(!no_change_content("周一做12题", "周二做2题"));
        assert!(!no_change_content("周一听课", "周二听听课"));
    }

    #[test]
    fn day_and_period_constraints_are_independent() {
        for (query, text, matching) in [
            ("周一", "每天跑步", true),
            ("星期五", "工作日练琴", true),
            ("礼拜六", "工作日练琴", false),
            ("周日", "周末练琴", true),
            ("周五", "周末练琴", false),
            ("周四", "我早上练口算", false),
            ("周一", "每周一次晨练", false),
            ("周三晚上", "每星期三晚上听音乐", true),
            ("周三晚上", "每天中午读书", false),
            ("周三晚上", "每周五晚上听音乐", false),
            ("晚上", "每周五晚上听音乐", true),
            ("中午", "每天中午练鼓", true),
            ("中午", "每天练鼓", false),
        ] {
            assert_eq!(
                Recurrence::question(query).unwrap().matches(text),
                matching,
                "{query} / {text}"
            );
        }
        assert!(Recurrence::question("哪几天练琴？").is_none());
    }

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
