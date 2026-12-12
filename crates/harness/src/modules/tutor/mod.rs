//! The tutor (harness.md §1.1 items 4 and 5): answering a question about the paper,
//! in live sessions and in the text chat, as sentence JSON that is shown and spoken.
//!
//! A tutor style is only a system prompt. The settings page offers the built-in ones
//! ([`profiles`]); the student may edit the text, and whatever they send is used as is:
//! the harness does not know or list style names. [`system_prompt`] adds the wake
//! words, the learning preferences and the output format, exactly as 0.2.0 did.

use crate::agent::r#loop::Budget;
use crate::llm::{catalog::ModelNeed, Purpose};
use crate::registry::capability::{
    CapabilityManifest, ContextRecipe, Entry, Kind, OutputMode, Prompt, RunMode, TurnBudget,
};
use crate::registry::module::Module;
use crate::registry::read_aloud;
use serde_json::{json, Value};

/// The automatic style, used when the student's style text is empty.
pub const DEFAULT_STYLE: &str = include_str!("prompts/auto.txt");

/// The built-in styles. The first chooses among the others' ways of teaching by itself.
pub const STYLES: [(&str, &str); 6] = [
    ("小派老师", DEFAULT_STYLE),
    ("仅提示", include_str!("prompts/hints.txt")),
    ("仅找错", include_str!("prompts/mistakes.txt")),
    ("给答案", include_str!("prompts/answer.txt")),
    ("教学", include_str!("prompts/teach.txt")),
    ("复习", include_str!("prompts/review.txt")),
];

/// The default prompt from before tutor profiles, as older settings stored it.
pub const LEGACY_STYLE: &str = include_str!("prompts/legacy.txt");

/// How an answer is written: sentence JSON with a caption and a spoken script each.
pub const OUTPUT_FORMAT: &str = include_str!("prompts/output-format.txt");

/// The tutor's id, as turns and the developer panel show it.
pub const ID: &str = "tutor";

/// The built-in styles for the settings page, the automatic one first, and earlier
/// default prompts that the settings page replaces with the automatic one.
pub fn profiles() -> Value {
    // A Windows checkout may give the files CRLF line breaks; the settings field uses LF.
    let text = |prompt: &str| prompt.trim().replace("\r\n", "\n");
    let profiles: Vec<_> = STYLES
        .iter()
        .map(|(name, prompt)| json!({"name": name, "prompt": text(prompt)}))
        .collect();
    json!({"profiles": profiles, "legacy": [text(LEGACY_STYLE)]})
}

/// The whole system prompt: the student's style (or the default one), what to do about
/// the wake words, the student's learning preferences, and the output format.
pub fn system_prompt(style: &str, wake_words: &[String], preferences: &str) -> String {
    let style = style.trim();
    let mut result = if style.is_empty() {
        DEFAULT_STYLE.trim()
    } else {
        style
    }
    .to_string();
    let wake: Vec<_> = wake_words.iter().filter(|w| !w.trim().is_empty()).collect();
    if !wake.is_empty() {
        let list = wake
            .iter()
            .map(|w| format!("“{w}”"))
            .collect::<Vec<_>>()
            .join("、");
        result.push_str(&format!(
            "\n\n{list} 是唤醒词，回答的字幕和口播稿里都不要出现，称呼自己时用“我”。"
        ));
    }
    if !preferences.trim().is_empty() {
        result.push_str("\n\n学生的学习偏好\n");
        result.push_str(preferences.trim());
    }
    format!("{result}\n\n{OUTPUT_FORMAT}")
}

/// The tools the tutor may offer. `read_aloud` reaches the model only where the
/// provider takes JSON mode and tools together (`json_with_tools`).
pub const TOOLS: &[&str] = &[
    read_aloud::NAME,
    crate::pdf::NAME,
    "read_turns",
    "search_memory",
    "remember",
    "forget",
];

/// The tutor capability: the default for both the live and the text entry. The caller
/// supplies [`system_prompt`]; whether it speaks follows the student's audio switch
/// (the caller gives the runner a voice or not).
pub fn capability() -> CapabilityManifest {
    CapabilityManifest {
        id: ID,
        name: "答疑",
        entries: &[Entry::Default(Kind::Live), Entry::Default(Kind::Text)],
        prompt: Prompt::Caller,
        tools: TOOLS,
        recipe: ContextRecipe::default(),
        // Every model 0.2.0 used was asked to read pictures; tools are optional.
        model: ModelNeed {
            vision: true,
            tools: false,
            min_context: 0,
        },
        purpose: Purpose::Chat,
        budget: TurnBudget {
            tools: Budget::default(),
            ..TurnBudget::default()
        },
        output: OutputMode::Sentences,
        speak: true,
        run: RunMode::Loop,
    }
}

/// The tutor module: its capability, and `read_aloud`, which each turn supplies with
/// its own voice (the caller registers it only when the student's audio is on).
pub fn module() -> Module {
    Module {
        turn_tools: TOOLS,
        capabilities: vec![capability()],
        ..Module::new(ID, "答疑")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::router::route;

    #[test]
    fn styles_share_the_basics() {
        let base = STYLES[0].1.lines().next().unwrap();
        for (name, prompt) in STYLES {
            assert!(prompt.starts_with(base), "{name}");
        }
        assert_ne!(LEGACY_STYLE.trim(), DEFAULT_STYLE.trim());
        assert!(!OUTPUT_FORMAT.contains('\n'));
        assert!(OUTPUT_FORMAT.starts_with("回答简洁"));
        assert!(OUTPUT_FORMAT.ends_with("都要写入口播稿。"));
    }

    #[test]
    fn the_prompt_adds_wake_words_preferences_and_the_format() {
        let words = ["小派".to_owned(), " ".to_owned(), "Hey Pal".to_owned()];
        assert_eq!(
            system_prompt(" 只给提示。 ", &words, " 物理弱 "),
            format!(
                "只给提示。\n\n“小派”、“Hey Pal” 是唤醒词，回答的字幕和口播稿里都不要出现，称呼自己时用“我”。\n\n学生的学习偏好\n物理弱\n\n{OUTPUT_FORMAT}"
            )
        );
        assert_eq!(
            system_prompt("", &[], ""),
            format!("{}\n\n{OUTPUT_FORMAT}", DEFAULT_STYLE.trim())
        );
    }

    #[test]
    fn profiles_list_every_style_with_lf() {
        let value = profiles();
        let list = value["profiles"].as_array().unwrap();
        assert_eq!(list.len(), 6);
        assert_eq!(list[0]["name"], "小派老师");
        for p in list {
            assert!(!p["prompt"].as_str().unwrap().contains('\r'));
        }
        assert_eq!(value["legacy"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_module_registers_the_tutor() {
        use crate::registry::module::{module_migrations, ModuleRegistry};
        use crate::store::{Store, CORE_MIGRATIONS};
        let dir = tempfile::tempdir().unwrap();
        let modules = crate::modules::all();
        let overrides = Default::default();
        let mut migrations = CORE_MIGRATIONS.to_vec();
        migrations.extend(module_migrations(&modules, &overrides).unwrap());
        let store = Store::open_with(dir.path().join("app.db"), &migrations).unwrap();
        let registry = ModuleRegistry::with_store(store, modules, &overrides).unwrap();
        let cap = registry.capability(ID).unwrap();
        assert_eq!(cap.tools, TOOLS);
        let mut active = registry.modules().map(|m| m.id);
        assert_eq!(active.next(), Some(ID));
    }

    #[test]
    fn both_entries_default_to_the_tutor() {
        let caps = [capability()];
        for kind in [Kind::Live, Kind::Text] {
            assert_eq!(route(&caps, None, None, kind).unwrap().id, ID);
        }
        let cap = capability();
        assert!(matches!(cap.output, OutputMode::Sentences));
        assert_eq!(cap.tools, TOOLS);
        assert_eq!(cap.purpose_for(Kind::Live), Purpose::Live);
        assert_eq!(cap.purpose_for(Kind::Text), Purpose::Chat);
    }
}
