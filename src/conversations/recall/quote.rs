//! Verify the full quote before removing a spoken address and the save command.
//! None of this changes the transcript or the wording of the fact itself.
use super::{key, without_request};
use pinyin::ToPinyin;

// A tool may quote the whole fact without a leading pronoun. No part of
// a trailing request may be skipped. This only affects whether to finish
// after the committed receipt, never the quote we accept or store.
pub(super) fn covers_request(command: &str, text: &str) -> bool {
    let body = without_request(command);
    let saved = key(text);
    if key(body) == saved {
        return true;
    }
    body != command
        && !mixed(body)
        && body
            .strip_prefix('我')
            .or_else(|| body.strip_prefix("这个"))
            .is_some_and(|rest| key(rest) == saved)
}

#[test]
fn a_dropped_pronoun_is_not_a_second_task() {
    assert!(covers_request("请记住：我每天画画。", "每天画画"));
    assert!(covers_request("请记住：这个计划改成两篇。", "计划改成两篇"));
    assert!(!covers_request(
        "请记住：我每天画画。还要练琴。",
        "每天画画"
    ));
    assert!(!covers_request("请记住：不要每天画画。", "每天画画"));
    assert!(!covers_request(
        "请记住：我每天画画。三加二等于几？",
        "每天画画"
    ));
    assert!(!covers_request("请记住：我本周每天画画。", "每天画画"));
}

fn separator(c: char) -> bool {
    c.is_whitespace() || "，,。.!！?？、：:；;…".contains(c)
}

// ASR may vary the last syllable of a Chinese call name. Require the rest
// of the configured name to match exactly, and a save command after it.
fn similar_ending(heard: char, name: char) -> bool {
    fn syllable(c: char) -> Option<String> {
        Some(
            c.to_pinyin()?
                .with_tone()
                .chars()
                .map(|v| match v {
                    'ā' | 'á' | 'ǎ' | 'à' => 'a',
                    'ē' | 'é' | 'ě' | 'è' => 'e',
                    'ī' | 'í' | 'ǐ' | 'ì' => 'i',
                    'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
                    'ū' | 'ú' | 'ǔ' | 'ù' => 'u',
                    'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => 'ü',
                    v => v,
                })
                .collect(),
        )
    }
    let (Some(a), Some(b)) = (syllable(heard), syllable(name)) else {
        return false;
    };
    a == b || matches!((a.strip_suffix("an"),b.strip_suffix("ai")), (Some(x),Some(y)) if x == y)
}

fn wake_len(text: &str, name: &str) -> Option<usize> {
    let name = name.trim();
    let last = name.chars().next_back()?;
    if text
        .get(..name.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(name))
    {
        return Some(name.len());
    }
    let stem = &name[..name.len() - last.len_utf8()];
    if stem.is_empty() {
        return None;
    }
    let heard = text.strip_prefix(stem)?.chars().next()?;
    similar_ending(heard, last).then_some(stem.len() + heard.len_utf8())
}

pub(super) fn without_address<'s>(text: &'s str, names: &[String]) -> &'s str {
    let mut rest = text.trim_start_matches(separator);
    while without_request(rest) == rest {
        let wake = names.iter().filter_map(|name| wake_len(rest, name));
        let title = ["老师", "助教", "小助手"]
            .into_iter()
            .filter(|name| rest.starts_with(name))
            .map(str::len);
        let Some(n) = wake.chain(title).max() else {
            return text;
        };
        rest = rest[n..].trim_start_matches(separator);
    }
    rest
}

// Never split a fact at a conjunction alone. Ask for a narrower quote when
// a second clause contains a question or an independent request.
pub(super) fn mixed(text: &str) -> bool {
    if text.contains(['?', '？']) {
        return true;
    }
    // ASR and narrower tool quotes can omit a trailing question mark.
    // Do not match an embedded phrase such as 我总忘记第3题怎么做.
    let question = |s: &str| {
        let numbered = s.starts_with(['第', '这', '那']) && s.contains('题');
        s.ends_with('吗')
            || [
                "怎么",
                "怎样",
                "如何",
                "为什么",
                "多少",
                "哪里",
                "哪个",
                "对不对",
            ]
            .iter()
            .any(|q| s.starts_with(q) || (numbered && s.contains(q)))
    };
    let another = |part: &str| {
        let s = key(part);
        [
            "请",
            "麻烦",
            "帮我",
            "给我讲",
            "教我",
            "告诉我",
            "解释一下",
            "讲一下",
            "能不能",
            "能否",
            "再讲",
            "再帮",
            "记住",
            "记下",
            "我想问",
            "我还想问",
            "我想知道",
            "能帮我",
            "也帮我",
            "再给我",
            "可以帮我",
            "讲讲",
            "可不可以",
        ]
        .iter()
        .any(|p| s.starts_with(p))
            || question(&s)
    };
    question(&key(text))
        || ["另外", "还有"]
            .into_iter()
            .any(|p| text.split(p).skip(1).any(another))
        || text
            .split(['，', ',', '。', '；', ';', '\n'])
            .skip(1)
            .any(another)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_are_configured_and_only_before_commands() {
        let names = ["小派".to_string(), "Hey Pal".to_string()];
        for (address, command) in [
            ("小派，小派，", "请记住，我做几何题总忘记画辅助线"),
            ("小潘 老师，小拍，", "记一下：我喜欢几何"),
            ("小派？小潘！", "请记住：我喜欢几何"),
            ("小派小派", "请记住我的计划"),
            ("hey PAL, Hey Pal! ", "Remember, I like algebra"),
        ] {
            let full = format!("{address}{command}");
            assert_eq!(without_address(&full, &names), command);
            assert!(super::super::direct_request(&full, &names));
        }
        let custom = ["小星".to_string()];
        assert_eq!(
            without_address("小星！小星，请记住小派", &custom),
            "请记住小派"
        );
        for unchanged in [
            "我和小星约好了周末练习",
            "小星喜欢数学",
            "小派，请记住复习",
            "小潘，请记住复习",
            "请记住，小星是我的助手",
        ] {
            assert_eq!(without_address(unchanged, &custom), unchanged);
        }
    }

    #[test]
    fn questions_and_separate_requests_are_not_part_of_a_fact() {
        for candidate in [
            "我周末不学习，另外第 3 题怎么做？……",
            "我周末不学习，另外第 3 题怎么做",
            "第 3 题怎么做",
            "我周末不学习，还有请给我举个例子",
            "我周末不学习，另外能帮我讲一下这道题吗",
            "我周末不学习。帮我看看这一步",
            "我周末不学习，能不能讲第3题",
            "I study on Fridays, can you explain?",
        ] {
            assert!(mixed(candidate), "{candidate}");
        }
        for fact in [
            "我每周三练听力，还有口语",
            "我准备另外买本书",
            "我喜欢物理，另外每周三学英语",
            "以后讲题时，先给我提示。",
            "我还不知道第3题怎么做",
            "我总忘记第3题怎么做",
            "我还要练习阅读，另外我总忘记第3题怎么做",
        ] {
            assert!(!mixed(fact), "{fact}");
        }
    }
}
