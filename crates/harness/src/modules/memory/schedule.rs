//! A schedule may have multiple slots. Extract the slots before comparing
//! quantities so that the 一 in 周一 is not treated as a count.
use super::write::{numbers, without_request};
use chrono::{Datelike, NaiveDate, Weekday};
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

// Keep the writer's original token boundaries and captures. The calendar
// reader can accept additional aliases without changing written evidence.
const DAY: &str = r"(每)?(?:周|星期|礼拜)\s*([一二三四五六日天1-7１-７])";
const TIME: &str = "早上|上午|中午|下午|傍晚|晚上";

fn weekday(day: &str, tail: &str) -> Option<u8> {
    if quantity(day, tail) {
        return None;
    }
    Some(match day {
        "一" | "1" | "１" => 1,
        "二" | "2" | "２" => 2,
        "三" | "3" | "３" => 3,
        "四" | "4" | "４" => 4,
        "五" | "5" | "５" => 5,
        "六" | "6" | "６" => 6,
        _ => 7,
    })
}

impl<'a> Schedule<'a> {
    fn parse(text: &'a str, keep_content: bool) -> Self {
        static SLOT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(&format!("{DAY}|(每天)?({TIME})")).unwrap());
        let text = without_request(text);
        let mut result = Self::default();
        let mut start = 0;
        for cap in SLOT.captures_iter(text) {
            let token = cap.get(0).unwrap();
            if let Some(day) = cap.get(2) {
                let Some(n) = weekday(day.as_str(), &text[token.end()..]) else {
                    continue;
                };
                result.weekly |= cap.get(1).is_some();
                result.days.push(n);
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

const ALL: u8 = 0b111_1111;
const WORKDAYS: u8 = 0b001_1111;
const WEEKEND: u8 = ALL ^ WORKDAYS;

// Separate sets per clause, not one cross product of weekdays and times.
// For example, Monday morning and Thursday evening do not imply Monday evening.
#[derive(Default)]
struct Slot {
    days: u8,
    times: u8,
    time_label: String,
}

pub(crate) struct Recurrence(Vec<Slot>);

fn interval(first: u8, last: u8) -> Option<u8> {
    if !first.is_power_of_two() || !last.is_power_of_two() || first > last {
        return None;
    }
    // The endpoints are single bits. Fill the bits between them, inclusively.
    Some(last | (last - first))
}

const NAMES: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

pub(super) fn weekday_name(day: Weekday) -> &'static str {
    NAMES[day.num_days_from_monday() as usize]
}

fn day_label(days: u8) -> String {
    match days {
        0 => "未写星期".into(),
        ALL => "每天".into(),
        _ => {
            let names: Vec<_> = NAMES
                .into_iter()
                .enumerate()
                .filter_map(|(i, name)| (days & (1 << i) != 0).then_some(name))
                .collect();
            // A contiguous run of set bits can be written as a single range.
            let span = days >> days.trailing_zeros();
            if names.len() > 1 && span & (span + 1) == 0 {
                format!("{}至{}", names[0], names[names.len() - 1])
            } else {
                names.join("、")
            }
        }
    }
}

fn period(word: &str) -> Option<(u8, &str)> {
    let (rank, label) = match word {
        "凌晨" => (0, word),
        "清晨" | "早晨" | "早上" => (1, word),
        "每早" | "早" => (1, "早上"),
        "上午" => (2, word),
        "中午" => (3, word),
        "午后" | "下午" => (4, word),
        "傍晚" => (5, word),
        "晚上" => (6, word),
        "每晚" | "晚" => (6, "晚上"),
        "深夜" => (7, word),
        _ => return None,
    };
    Some((1 << rank, label))
}

// Reading and literal lookup share the same vocabulary. Keep short forms
// out of the writer's DAY/TIME captures and outside an explicit weekday.
fn calendar_tokens(text: &str) -> impl Iterator<Item = regex::Captures<'_>> {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"{DAY}|(?P<scope>每天|每日|天天|工作日|平日|周末)|(?P<time>{TIME}|凌晨|清晨|早晨|午后|深夜|每早|每晚|早|晚)|(?P<link>[、和及至到~～—-])\s*(?P<short>[一二三四五六日天1-7１-７])"
        )).unwrap()
    });
    let mut day_end = None;
    TOKENS.captures_iter(text).filter(move |cap| {
        let token = cap.get(0).unwrap();
        let adjacent = day_end == Some(token.start());
        day_end = cap.get(2).map(|day| day.end());
        !matches!(token.as_str(), "早" | "晚")
            || (adjacent && !text[token.end()..].starts_with(['饭', '餐', '就', '晚']))
    })
}

fn calendar_day(day: &str, tail: &str) -> Option<u8> {
    if tail
        .trim_start()
        .starts_with(['节', '遍', '组', '题', '场', '首'])
    {
        return None;
    }
    Some(1 << (weekday(day, tail)? - 1))
}

impl Recurrence {
    /// Only infer dates from an affirmative, current schedule. On ambiguous
    /// exclusions or a partial correction, the original stays on the board.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        static CHANGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?:(?:改期|调整|改|换|挪|移|调)(?:成|到|至|为|在)|而是)了?").unwrap()
        });
        static UNCERTAIN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(concat!(
                r"不再|不是|不在|不用|不去|没有|取消|作废|暂停|停止|原来|以前|原定|曾经|过去|",
                r"除(?:了|每|周|星期|礼拜)|除外|例外|隔周|单双周|[上下这本](?:周|星期|礼拜)|",
                r"昨天|今天|明天|前天|后天|[0-9０-９]+月[0-9０-９]+[号日]"
            ))
            .unwrap()
        });
        let text = without_request(text);
        let shift = CHANGE.find_iter(text).last();
        let live = shift.map_or(text, |m| &text[m.end()..]);
        if UNCERTAIN.is_match(live) {
            return None;
        }
        let item = Self::scan(live)?;
        if shift.is_some() && item.0.iter().all(|s| s.days == 0) {
            // "从周二改到晚上" is not proof of an every-evening practice.
            return None;
        }
        Some(item)
    }

    pub(crate) fn question(text: &str) -> Option<Self> {
        let query = Self::scan(text)?;
        query
            .0
            .iter()
            .any(|s| s.days != ALL || s.times != 0)
            .then_some(query)
    }

    /// Resolve only question text. Never turn a relative reference in a saved
    /// note into a recurring event. Calendar weekdays wrap even across DST.
    pub(crate) fn question_on(text: &str, today: Option<NaiveDate>) -> Option<(Self, String)> {
        static RELATIVE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("大后天|今天|今晚|明天|明早|明晚|后天|昨天").unwrap());
        let mut labels = Vec::new();
        let resolved = RELATIVE.replace_all(text, |m: &regex::Captures<'_>| {
            let word = &m[0];
            let Some(day) = today.map(|d| d.weekday()) else {
                return word.to_owned();
            };
            let target = match word {
                "今天" | "今晚" => day,
                "明天" | "明早" | "明晚" => day.succ(),
                "后天" => day.succ().succ(),
                "昨天" => day.pred(),
                _ => return word.to_owned(),
            };
            let time = match word {
                "今晚" | "明晚" => "晚上",
                "明早" => "早上",
                _ => "",
            };
            let day = weekday_name(target);
            let token = format!("{day}{time}");
            labels.push((
                token.clone(),
                format!("{word}（星期{}）", day.trim_start_matches('周')),
            ));
            token
        });
        let query = Self::question(&resolved)?;
        let mut heading = query.heading_scope();
        for (token, label) in labels {
            heading = heading.replacen(&token, &label, 1);
        }
        Some((query, heading))
    }

    fn scan(text: &str) -> Option<Self> {
        let mut slots = Vec::new();
        let mut slot = Slot::default();
        let mut end = 0;
        for cap in calendar_tokens(text) {
            let token = cap.get(0)?;
            let mut gap = text[end..token.start()].trim();
            if let Some(link) = cap.name("link") {
                // Only expand a bare numeral in a weekday list like 周一、三、五.
                if !gap.is_empty() || slot.days == 0 || slot.times != 0 {
                    continue;
                }
                gap = link.as_str();
            }
            end = token.end();
            let tail = text[end..].trim_start();
            if gap.ends_with('不') || tail.starts_with('不') {
                return None;
            }
            let range = matches!(gap, "至" | "到" | "-" | "—" | "~" | "～");
            if let Some(time) = cap.name("time") {
                let (bit, name) = period(time.as_str())?;
                if time.as_str().starts_with('每') {
                    slot.days = ALL;
                }
                if range && slot.times != 0 {
                    slot.times = interval(slot.times, bit)?;
                    slot.time_label.push('至');
                } else {
                    if slot.times != 0 {
                        slot.time_label.push('、');
                    }
                    slot.times |= bit;
                }
                slot.time_label.push_str(name);
                continue;
            }
            let days = if let Some(group) = cap.name("scope") {
                match group.as_str() {
                    "工作日" | "平日" => WORKDAYS,
                    "周末" => WEEKEND,
                    _ => ALL,
                }
            } else {
                let day = cap.get(2).or_else(|| cap.name("short"))?.as_str();
                calendar_day(day, &text[end..])?
            };
            if slot.days == 0 && slot.times != 0 {
                // Reversed constraints such as 晚上，周四 still form one slot.
                if !matches!(gap, "" | "，" | "," | "的") {
                    return None;
                }
                slot.days = days;
            } else if range && slot.days != 0 {
                if slot.times != 0 {
                    return None;
                }
                slot.days = interval(slot.days, days)?;
            } else {
                if slot.times != 0
                    || (slot.days != 0
                        && !matches!(
                            gap,
                            "" | "、" | "和" | "及" | "与" | "或" | "，" | "," | "还有" | "以及"
                        ))
                {
                    slots.push(std::mem::take(&mut slot));
                }
                slot.days |= days;
            }
        }
        if slot.days == 0 && slot.times == 0 {
            return None;
        }
        slots.push(slot);
        if text.contains("分别")
            && slots
                .iter()
                .any(|s| s.days.count_ones() > 1 && s.times.count_ones() > 1)
        {
            return None;
        }
        Some(Self(slots))
    }

    pub(crate) fn label(&self) -> String {
        let parts = self
            .0
            .iter()
            .map(|slot| {
                let mut name = day_label(slot.days);
                if !slot.time_label.is_empty() {
                    name.push('·');
                    name.push_str(&slot.time_label);
                }
                name
            })
            .collect::<Vec<_>>();
        format!("〔{}〕", parts.join("；"))
    }

    /// The heading names the requested scope, not the scope of an item.
    pub(crate) fn heading_scope(&self) -> String {
        self.0
            .iter()
            .map(|s| {
                let mut name = if s.days == 0 {
                    String::new()
                } else {
                    day_label(s.days)
                };
                name.push_str(&s.time_label);
                name
            })
            .collect::<Vec<_>>()
            .join("、")
    }

    /// A single day and a single period must constrain the same clause.
    pub(crate) fn single_period(&self) -> bool {
        matches!(&self.0[..], [s] if s.days.is_power_of_two() && s.times.is_power_of_two())
    }

    /// A literal mention can survive an ambiguous change or a one-off date.
    /// For a dated question a time alone might belong to a different day.
    pub(crate) fn literal_mention(&self, original: &str) -> Option<String> {
        let days = self.0.iter().fold(0, |mask, s| mask | s.days);
        calendar_tokens(original).find_map(|cap| {
            if days != 0 && days != ALL {
                let token = cap.get(2)?;
                let day = calendar_day(token.as_str(), &original[token.end()..])?;
                (days & day != 0).then(|| day_label(day))
            } else {
                let (bit, name) = period(cap.name("time")?.as_str())?;
                self.0
                    .iter()
                    .any(|s| s.times & bit != 0)
                    .then(|| name.to_owned())
            }
        })
    }

    /// An omitted weekday includes every day, but an omitted time cannot
    /// satisfy a specific period. Sort on the earliest matching period only.
    pub(crate) fn slot_for(&self, question: &Self) -> Option<(u8, &str)> {
        self.0
            .iter()
            .flat_map(|item| {
                question.0.iter().filter_map(move |q| {
                    if item.days != 0 && q.days != 0 && q.days & item.days == 0 {
                        return None;
                    }
                    let times = if q.times == 0 {
                        item.times
                    } else {
                        item.times & q.times
                    };
                    if times != 0 {
                        Some((times.trailing_zeros() as u8, item.time_label.as_str()))
                    } else if q.times == 0 {
                        Some((u8::MAX, "未写时段"))
                    } else {
                        None
                    }
                })
            })
            .min_by_key(|(order, _)| *order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn matches(item: &str, question: &str) -> Option<u8> {
        Recurrence::parse(item)?
            .slot_for(&Recurrence::question(question)?)
            .map(|(order, _)| order)
    }

    #[test]
    fn daily_and_weekly_labels_are_independent_of_the_question() {
        for (record, label) in [
            ("每个工作日早上复习", "〔周一至周五·早上〕"),
            ("每天午后写日记", "〔每天·午后〕"),
            ("每周四傍晚骑车", "〔周四·傍晚〕"),
            ("每周末晚上拼图", "〔周六至周日·晚上〕"),
            ("礼拜天清晨跑步", "〔周日·清晨〕"),
            ("星期 ６早晨弹琴", "〔周六·早晨〕"),
            ("我晚上练口算", "〔未写星期·晚上〕"),
            ("每晚学画", "〔每天·晚上〕"),
            ("周三数学课", "〔周三〕"),
            ("周一到周五练鼓", "〔周一至周五〕"),
            ("周一、三、五下午打球", "〔周一、周三、周五·下午〕"),
            ("周一上午和周三晚上弹琴", "〔周一·上午；周三·晚上〕"),
        ] {
            assert_eq!(
                Recurrence::parse(record).unwrap().label(),
                label,
                "{record}"
            );
        }
    }

    #[test]
    fn short_times_only_follow_explicit_weekdays_on_read() {
        for (text, label) in [
            ("每周二晚整理植物标本", "〔周二·晚上〕"),
            ("礼拜天早练琴", "〔周日·早上〕"),
            ("星期２晚读书", "〔周二·晚上〕"),
            ("周一早和周四晚练球", "〔周一·早上；周四·晚上〕"),
            ("周三早晨做操", "〔周三·早晨〕"),
            ("周四晚上读书", "〔周四·晚上〕"),
            ("周二晚饭后跑步", "〔周二〕"),
            ("周三早就写完了", "〔周三〕"),
            ("周四 晚练球", "〔周四〕"),
        ] {
            assert_eq!(Recurrence::parse(text).unwrap().label(), label, "{text}");
        }
        for text in ["晚饭后", "早就写完了", "太晚了", "起得早"] {
            assert!(Recurrence::parse(text).is_none());
            assert!(Recurrence::question(text).is_none());
        }
        assert_eq!(matches("每周二晚整理植物标本", "晚上"), Some(6));
        assert_eq!(matches("每周二晚上整理植物标本", "周二晚"), Some(6));
        assert_eq!(matches("每周二早整理植物标本", "周二晚"), None);
        assert!(!different_slots("周二早练琴", "周二晚练琴"));
    }

    #[test]
    fn literal_lookup_preserves_weekday_and_period_boundaries() {
        let day = Recurrence::question("周四晚上").unwrap();
        for text in ["下周四晚", "本星期四", "礼拜４", "周二改到周四"] {
            assert_eq!(day.literal_mention(text).as_deref(), Some("周四"));
        }
        for text in ["周三晚上", "每周四次", "每周4道题", "每星期四节课"] {
            assert!(day.literal_mention(text).is_none());
        }
        let evening = Recurrence::question("晚上").unwrap();
        for text in ["本周四晚", "从早上挪到了晚上"] {
            assert_eq!(evening.literal_mention(text).as_deref(), Some("晚上"));
        }
        for text in ["下周四晚饭后", "晚饭后", "早就", "傍晚"] {
            assert!(evening.literal_mention(text).is_none());
        }
    }

    #[test]
    fn a_single_period_requires_both_axes_and_one_clause() {
        for text in ["周三午后", "星期五晚", "礼拜二早上"] {
            assert!(
                Recurrence::question(text).unwrap().single_period(),
                "{text}"
            );
        }
        for text in [
            "周三",
            "中午",
            "每晚",
            "周一至周四早上",
            "周二早上和晚上",
            "周二下午和周四晚上",
        ] {
            assert!(
                !Recurrence::question(text).unwrap().single_period(),
                "{text}"
            );
        }
    }

    #[test]
    fn days_periods_and_earliest_matching_slot() {
        for (question, record, found) in [
            ("周一", "每天跑步", true),
            ("星期五", "工作日练琴", true),
            ("礼拜六", "工作日练琴", false),
            ("周日", "周末练琴", true),
            ("周五", "周末练琴", false),
            ("周四", "我早上练口算", true),
            ("周三晚上", "每星期三晚上听音乐", true),
            ("周三晚上", "每天中午读书", false),
            ("周三晚上", "每周五晚上听音乐", false),
            ("晚上", "每周五晚上听音乐", true),
            ("下午", "每天午后读书", true),
            ("早上", "我每周六早晨跑步", true),
            ("中午", "每天练鼓", false),
            ("周三下午", "周二至周四中午到傍晚排练", true),
            ("周二", "周一、三、五下午打球", false),
            ("周五中午", "周三中午和周五晚上打球", false),
            ("周五晚上", "周三中午和周五晚上打球", true),
            ("周二下午或周三晚上", "周二晚上练琴", false),
            ("晚上，周四有什么", "周四晚上练琴", true),
            ("晚上，周四有什么", "周四中午练琴", false),
            ("晚上，周四有什么", "周三晚上练琴", false),
        ] {
            assert_eq!(
                matches(record, question).is_some(),
                found,
                "{record} / {question}"
            );
        }
        let records = [
            "周一早上读书",
            "每天上午练口算",
            "午后写日记",
            "傍晚骑车",
            "周三中午和周一晚上打球",
            "周一排练",
        ];
        let order = records.map(|r| matches(r, "周一").unwrap());
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(order[5], u8::MAX);
    }

    #[test]
    fn counts_negations_and_corrections_do_not_invent_active_days() {
        for record in [
            "每周三次锻炼",
            "每周12道题",
            "每周一次晚上练琴",
            "每星期五节课",
            "晚上不再上课",
            "取消周一跑步",
            "我周一不练了",
            "周二我不去练琴",
            "周一、周三分别上午和晚上练琴",
            "周末除周日外滑冰",
            "原定周四去排练",
            "从周二改到晚上",
            "下周四临时去医院",
            "目标是九十分",
        ] {
            assert!(Recurrence::parse(record).is_none(), "{record}");
        }
        for record in [
            "跑步从周一改到了周三",
            "跑步从周一调整至周三",
            "周一不打了，换成周三",
            "不是周一而是周三",
        ] {
            assert_eq!(Recurrence::parse(record).unwrap().label(), "〔周三〕");
            assert_eq!(matches(record, "周一"), None);
        }
        for question in [
            "我每周几练琴？",
            "哪几天练琴？",
            "我每周三次练习吗？",
            "每天做什么？",
        ] {
            assert!(Recurrence::question(question).is_none(), "{question}");
        }
    }
}
