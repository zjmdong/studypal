//! OpenCode Go: one subscription, many models (<https://opencode.ai/docs/go>).
//!
//! Every Go model answers on the same Chat Completions address, so the app needs one
//! protocol. The models still differ in how thinking is switched, whether JSON mode
//! leaves room for tool calls, and whether they read pictures. The facts come from two
//! places: the public model list (name, limits, pictures, thinking levels), and the
//! rules below, measured on the live service in 2026-12. A model nobody measured gets
//! settings every service accepts.
//!
//! The list is refreshed by the app ([`set_models`]). Until then, and offline, the copy
//! built into the app is used.

use super::types::{Effort, JsonRule, ReasoningSupport, RequiredCall, ToolChoice};
use serde_json::Value;
use std::sync::{Arc, OnceLock, RwLock};

/// The base address, as the student sees it in Settings.
pub const BASE_URL: &str = "https://opencode.ai/inference/go";
const CHAT_PATH: &str = "/inference/go/openai/v1/chat/completions";
const LIST_PATH: &str = "/inference/go/v1/models";

/// Whether this path belongs to Go, whichever of its addresses was copied from the
/// documentation. `/inference/openai` is OpenCode's pay-as-you-go API, not Go.
pub(super) fn is_path(path: &str) -> bool {
    ["/inference/go", "/zen/go"]
        .iter()
        .filter_map(|prefix| path.strip_prefix(prefix))
        .any(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The chat address on this origin (`https://opencode.ai`).
pub fn chat_url(origin: &str) -> String {
    format!("{origin}{CHAT_PATH}")
}

/// The public model list on this origin. It needs no key.
pub fn list_url(origin: &str) -> String {
    format!("{origin}{LIST_PATH}")
}

/// One chat model of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub context: u32,
    pub output: u32,
    pub image: bool,
    /// The thinking levels it lists, lowest first, without "none".
    efforts: Vec<&'static str>,
    /// It lists a way to turn thinking off.
    can_stop: bool,
    /// It lists an on/off switch for thinking.
    toggle: bool,
    /// Its providers train on requests. Workspaces refuse these models unless their
    /// owner allows it, so they are not offered.
    pub training: bool,
}

const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

/// The chat models in a response of the list address. `None` when it has none, so a
/// bad response never replaces a good list.
pub fn parse(body: &[u8]) -> Option<Vec<Model>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let models: Vec<Model> = value["data"].as_array()?.iter().filter_map(model).collect();
    (!models.is_empty()).then_some(models)
}

fn model(item: &Value) -> Option<Model> {
    let id = item["id"].as_str().filter(|id| !id.is_empty())?;
    match item["type"].as_str() {
        Some("chat") => {}
        // Decision and embedding models do not chat.
        Some(_) => return None,
        // The service drops the details when its own source is down.
        None => return built_in().iter().find(|m| m.id == id).cloned(),
    }
    let count = |v: &Value| v.as_u64().map_or(0, |n| n.min(u32::MAX.into()) as u32);
    let reasoning = &item["capabilities"]["reasoning"];
    let listed: Vec<&str> = reasoning["effort"]
        .as_array()
        .map(|all| all.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let toggle = reasoning["toggle"] == true;
    Some(Model {
        id: id.into(),
        name: item["name"].as_str().unwrap_or(id).into(),
        context: count(&item["limit"]["context"]),
        output: count(&item["limit"]["output"]),
        image: item["modalities"]["input"]
            .as_array()
            .is_none_or(|all| all.iter().any(|k| k.as_str().is_some_and(is_image))),
        efforts: EFFORTS.into_iter().filter(|e| listed.contains(e)).collect(),
        can_stop: toggle || listed.contains(&"none"),
        toggle,
        training: item["go"]["training"] == true,
    })
}

fn is_image(kind: &str) -> bool {
    kind == "image" || kind.starts_with("image/")
}

fn built_in() -> &'static Arc<Vec<Model>> {
    static LIST: OnceLock<Arc<Vec<Model>>> = OnceLock::new();
    LIST.get_or_init(|| {
        Arc::new(parse(include_bytes!("opencode-models.json")).expect("built-in model list"))
    })
}

static FETCHED: RwLock<Option<Arc<Vec<Model>>>> = RwLock::new(None);

/// The newest list known.
pub fn models() -> Arc<Vec<Model>> {
    FETCHED
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_else(|| built_in().clone())
}

pub fn set_models(models: Vec<Model>) {
    *FETCHED.write().unwrap_or_else(|p| p.into_inner()) = Some(Arc::new(models));
}

/// One way to ask for an amount of thinking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Think {
    /// Send nothing: the model has no such setting.
    #[default]
    Nothing,
    /// `reasoning_effort`.
    Effort(&'static str),
    /// `thinking: {"type": …}`.
    Type(&'static str),
    /// MiniMax M3 puts its thoughts into the answer unless told to split them off.
    Split,
}

/// What to send for each of the app's thinking levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    pub off: Think,
    pub low: Think,
    pub high: Think,
    pub max: Think,
}

/// How to talk to one model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub levels: Levels,
    /// The levels the student can pick besides "off".
    pub efforts: &'static [Effort],
    /// [`ReasoningSupport::Always`]: it thinks a little even when off is chosen.
    pub reasoning: ReasoningSupport,
    pub json: JsonRule,
    pub required: RequiredCall,
    pub tool_choices: &'static [ToolChoice],
}

/// The rules for `id`; `model` is its entry in the list, if it has one.
pub fn profile(id: &str, model: Option<&Model>) -> Profile {
    let measured = built_in().iter().any(|m| m.id == id);
    // "minimal" is a way to think less, not a level worth offering.
    let steps: Vec<&'static str> = model
        .map(|m| m.efforts.iter().copied().filter(|e| *e != "minimal"))
        .into_iter()
        .flatten()
        .collect();
    let off = match id {
        // "none" is accepted here, but does not turn thinking off cleanly.
        "minimax-m3" | "longcat-2.5" => Think::Type("disabled"),
        "muse-ember-1.1" => Think::Effort("minimal"),
        "grok-4.7" | "subq-savant-1.4-free" => Think::Effort("low"),
        _ if measured || model.is_some_and(|m| m.can_stop) => Think::Effort("none"),
        _ => model
            .and_then(|m| m.efforts.first())
            .map_or(Think::Nothing, |e| Think::Effort(e)),
    };
    let (low, high, max, efforts): (_, _, _, &'static [Effort]) = match steps[..] {
        _ if id == "minimax-m3" => (Think::Split, Think::Split, Think::Split, &[Effort::High]),
        // Switched on and off, without levels.
        [] if measured || model.is_some_and(|m| m.toggle) => {
            let on = Think::Type("enabled");
            (on, on, on, &[Effort::High])
        }
        [] => (Think::Nothing, Think::Nothing, Think::Nothing, &[]),
        [only] => {
            let on = Think::Effort(only);
            (on, on, on, &[Effort::High])
        }
        [less, more] => (
            Think::Effort(less),
            Think::Effort(less),
            Think::Effort(more),
            &[Effort::High, Effort::Max],
        ),
        [first, .., last] => {
            let inner = &steps[1..steps.len() - 1];
            let middle = if inner.contains(&"high") {
                "high"
            } else {
                inner[inner.len() / 2]
            };
            (
                Think::Effort(first),
                Think::Effort(middle),
                Think::Effort(last),
                &[Effort::Low, Effort::High, Effort::Max],
            )
        }
    };
    let always = matches!(
        id,
        "grok-4.7" | "muse-ember-1.1" | "subq-savant-1.4-free" | "minimax-m4" | "step-5"
    ) || (!measured && !matches!(off, Think::Effort("none")));
    let starts = |names: &[&str]| measured && names.iter().any(|n| id.starts_with(n));
    Profile {
        levels: Levels {
            off,
            low,
            high,
            max,
        },
        efforts,
        reasoning: match (always, efforts.is_empty()) {
            (true, _) => ReasoningSupport::Always,
            (false, false) => ReasoningSupport::Optional,
            (false, true) => ReasoningSupport::None,
        },
        json: if id == "qwen4-max" {
            // JSON mode breaks its answer when thinking is off.
            JsonRule::Never
        } else if starts(&[
            "deepseek-",
            "gpt-",
            "claude-",
            "grok-",
            "minimax-",
            "qwen3.8-",
            "muse-",
        ]) {
            JsonRule::Always
        } else {
            // The others answer at once in JSON mode and never call a tool.
            JsonRule::WithoutTools
        },
        required: if !measured || starts(&["kimi-", "step-", "muse-", "glm-5.4"]) {
            RequiredCall::Ask
        } else {
            RequiredCall::Choice
        },
        tool_choices: if !measured || matches!(id, "muse-ember-1.1" | "glm-5.4") {
            &[ToolChoice::Auto, ToolChoice::Required]
        } else {
            &[ToolChoice::Auto, ToolChoice::None, ToolChoice::Required]
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(id: &str) -> Profile {
        profile(id, built_in().iter().find(|m| m.id == id))
    }

    #[test]
    fn the_built_in_list_has_every_chat_model() {
        let all = built_in();
        assert!(all.len() > 25);
        let flash = &all[0];
        assert_eq!(flash.id, "deepseek-v4.1-flash");
        assert_eq!((flash.context, flash.output), (1_000_000, 384_000));
        assert!(flash.image && !flash.training);
        let blind: Vec<_> = all
            .iter()
            .filter(|m| !m.image)
            .map(|m| m.id.as_str())
            .collect();
        assert!(blind.contains(&"deepseek-v4-pro") && blind.contains(&"glm-5.3"));
        assert!(all.iter().any(|m| m.training));
    }

    #[test]
    fn every_listed_model_has_a_usable_profile() {
        for m in built_in().iter() {
            let p = profile(&m.id, Some(m));
            assert_ne!(p.levels.off, Think::Nothing, "{}", m.id);
            assert!(!p.efforts.is_empty(), "{}", m.id);
            assert!(p.tool_choices.contains(&ToolChoice::Required));
            for think in [p.levels.low, p.levels.high, p.levels.max] {
                if let Think::Effort(level) = think {
                    assert!(m.efforts.contains(&level), "{} {level}", m.id);
                }
            }
        }
    }

    #[test]
    fn thinking_levels_follow_what_each_model_lists() {
        let effort = Think::Effort;
        let levels = |id: &str| {
            let l = named(id).levels;
            (l.off, l.low, l.high, l.max)
        };
        assert_eq!(
            levels("deepseek-v4.1-flash"),
            (effort("none"), effort("low"), effort("high"), effort("max"))
        );
        assert_eq!(
            levels("qwen3.8-max"),
            (
                effort("none"),
                effort("low"),
                effort("medium"),
                effort("xhigh")
            )
        );
        assert_eq!(levels("grok-4.7").3, effort("xhigh"));
        assert_eq!(levels("gemini-4-argon").2, effort("medium"));
        assert_eq!(levels("minimax-m3").0, Think::Type("disabled"));
        assert_eq!(levels("minimax-m3").2, Think::Split);
        assert_eq!(levels("mimo-v2.6-pro").2, Think::Type("enabled"));
        assert_eq!(levels("muse-ember-1.1").0, effort("minimal"));
        assert_eq!(named("kimi-k3").efforts, [Effort::High]);
        assert_eq!(
            named("deepseek-v4-pro").efforts,
            [Effort::High, Effort::Max]
        );
    }

    #[test]
    fn a_new_model_gets_settings_every_service_accepts() {
        let body = br#"{"data":[
            {"id":"new-1","type":"chat","name":"New 1","modalities":{"input":["text"]},
             "capabilities":{"reasoning":{"supported":true,"effort":["low","high"]}},
             "limit":{"context":200000,"output":32000},"go":{"training":false}},
            {"id":"vectors","type":"embedding"},
            {"id":"kimi-k3"},
            {"id":"unknown-without-details"}]}"#;
        let list = parse(body).unwrap();
        let ids: Vec<_> = list.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["new-1", "kimi-k3"]);
        assert!(list[1].image, "details come from the built-in list");
        let p = profile("new-1", Some(&list[0]));
        assert_eq!(p.levels.off, Think::Effort("low"));
        assert_eq!(p.reasoning, ReasoningSupport::Always);
        assert_eq!(p.json, JsonRule::WithoutTools);
        assert_eq!(p.required, RequiredCall::Ask);
        assert!(!p.tool_choices.contains(&ToolChoice::None));
        let typed = profile("typed-by-hand", None);
        assert_eq!(typed.levels, Levels::default());
        assert!(typed.efforts.is_empty());
        for bad in ["", "{}", r#"{"data":[]}"#, "<html>"] {
            assert_eq!(parse(bad.as_bytes()), None);
        }
    }
}
