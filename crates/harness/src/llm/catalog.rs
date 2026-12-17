//! Which model each purpose uses and how its service expects the request
//! (harness.md §4.3).
//!
//! 0.3.0 adds no settings: the chat service's address and model (`Options.apis.chat`)
//! decide everything. The address names the provider; each built-in provider's preset
//! says how its chat API takes a request (where the thinking switch goes, which
//! `tool_choice` values it accepts, whether JSON mode and tools mix). Presets do not
//! describe individual models: the student types the model name and it is used as is.
//! Every purpose uses the chat model, and an empty model means `deepseek-flash`, as in
//! 0.2.0.
//!
//! Presets follow each provider's public documentation (links per preset) and hold no
//! prices.

use super::error::{ErrorCode, LlmError};
use super::opencode;
use super::types::{
    Catalog, Effort, InputKind, JsonRule, ModelInfo, ModelStatus, Purpose, Reasoning,
    ReasoningField, ReasoningSupport, RequiredCall, ToolChoice, Wire,
};
use std::collections::HashMap;

/// The model 0.2.0 used when the chat model was left empty.
pub const DEFAULT_MODEL: &str = "deepseek-flash";

/// Every purpose the app has.
pub const PURPOSES: [Purpose; 5] = [
    Purpose::Live,
    Purpose::Chat,
    Purpose::Memory,
    Purpose::Compact,
    Purpose::Practice,
];

/// A built-in provider, recognised by the chat address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderId {
    /// DeepSeek's own API (`https://api.deepseek.com`).
    DeepSeek,
    Zhipu,
    SiliconFlow,
    Bailian,
    Doubao,
    /// One subscription with many models; see [`opencode`].
    OpenCodeGo,
}

impl ProviderId {
    pub const ALL: [ProviderId; 6] = [
        ProviderId::DeepSeek,
        ProviderId::Zhipu,
        ProviderId::SiliconFlow,
        ProviderId::Bailian,
        ProviderId::Doubao,
        ProviderId::OpenCodeGo,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::DeepSeek => "deepseek",
            ProviderId::Zhipu => "zhipu",
            ProviderId::SiliconFlow => "siliconflow",
            ProviderId::Bailian => "bailian",
            ProviderId::Doubao => "doubao",
            ProviderId::OpenCodeGo => "opencode-go",
        }
    }
}

/// How a built-in provider's OpenAI-compatible chat API takes a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: ProviderId,
    /// The chat address to use when the student picks this provider.
    pub base_url: &'static str,
    pub wire: Wire,
    /// The thinking setting for the tutor's answers, which ask for JSON mode.
    pub reasoning: Reasoning,
    /// Whether one streamed request may use `response_format: json_object` and tools
    /// together. Only a measurement (`scripts/json-with-tools.mjs`) sets this.
    pub json_with_tools: bool,
    /// The `tool_choice` values the API accepts.
    pub tool_choices: &'static [ToolChoice],
}

/// The chat service from the existing settings (`Options.apis.chat`), without
/// depending on the app's types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatSettings {
    pub url: String,
    pub model: String,
}

/// What a purpose needs from its model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelNeed {
    pub vision: bool,
    pub tools: bool,
    /// Tokens; 0 for no requirement.
    pub min_context: u32,
}

/// The outcome for one purpose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    /// `None` for an address no preset knows.
    pub provider: Option<ProviderId>,
    pub model: ModelInfo,
    pub wire: Wire,
    /// What to put in [`ChatRequest::reasoning`](super::types::ChatRequest).
    pub reasoning: Reasoning,
    /// Tools may be offered alongside JSON mode.
    pub tools_with_json: bool,
    /// The `tool_choice` values the service accepts.
    pub tool_choices: &'static [ToolChoice],
    /// The thinking levels the student can choose for this model, besides "off".
    pub efforts: &'static [Effort],
}

impl Selection {
    /// The `max_tokens` for an answer that needs `ordinary` without thinking.
    pub fn output(&self, ordinary: u32) -> u32 {
        match self.model.max_output {
            0 => self.reasoning.output(ordinary),
            limit => self.reasoning.output(ordinary).min(limit),
        }
    }
}

/// The host of an address, lower-cased, with its scheme and port.
fn host(url: &str) -> Option<(String, &str, Option<&str>)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let (name, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (name, after) = v6.split_once(']')?;
        (name, after.strip_prefix(':'))
    } else {
        match authority.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (authority, None),
        }
    };
    Some((name.to_ascii_lowercase(), scheme, port))
}

/// Whether the address is DeepSeek's own API, by the app's rule (an empty address
/// counts: it falls back to that API).
pub fn is_official(url: &str) -> bool {
    if url.trim().is_empty() {
        return true;
    }
    matches!(
        host(url),
        Some((name, scheme, port))
            if name == "api.deepseek.com"
                && scheme.eq_ignore_ascii_case("https")
                && matches!(port, None | Some("443"))
    )
}

/// Whether the address belongs to OpenCode Go. This computer may stand in for the
/// service, as its chat addresses may use HTTP.
fn is_opencode_go(url: &str) -> bool {
    let Some((name, scheme, port)) = host(url) else {
        return false;
    };
    let local = matches!(name.as_str(), "127.0.0.1" | "localhost" | "::1");
    let service = name == "opencode.ai"
        && scheme.eq_ignore_ascii_case("https")
        && matches!(port, None | Some("443"));
    let path = url
        .trim()
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]))
        .unwrap_or_default();
    (local || service) && opencode::is_path(path)
}

/// The built-in provider at this chat address, if any.
pub fn provider_for(url: &str) -> Option<ProviderId> {
    if is_official(url) {
        return Some(ProviderId::DeepSeek);
    }
    if is_opencode_go(url) {
        return Some(ProviderId::OpenCodeGo);
    }
    let (name, _, _) = host(url)?;
    let under = |domain: &str| name == domain || name.ends_with(&format!(".{domain}"));
    if name == "open.bigmodel.cn" {
        Some(ProviderId::Zhipu)
    } else if name == "api.siliconflow.cn" {
        Some(ProviderId::SiliconFlow)
    } else if name == "dashscope.aliyuncs.com" || under("maas.aliyuncs.com") {
        Some(ProviderId::Bailian)
    } else if name.starts_with("ark.") && under("volces.com") {
        Some(ProviderId::Doubao)
    } else {
        None
    }
}

use ToolChoice::{Auto, None as NoTools, Required};

const ANY_CHOICE: &[ToolChoice] = &[Auto, NoTools, Required];

const fn wire(reasoning: ReasoningField) -> Wire {
    // include_usage stays off for the services of 0.2.0: it never sent stream_options.
    Wire {
        reasoning,
        include_usage: false,
        json: JsonRule::Always,
        required: RequiredCall::Choice,
        text_only: false,
        call_tools: false,
    }
}

/// The preset of a built-in provider.
pub fn preset(id: ProviderId) -> Preset {
    match id {
        // https://api-docs.deepseek.com/api/create-chat-completion/,
        // https://api-docs.deepseek.com/guides/thinking_mode, …/guides/json_mode,
        // …/guides/tool_calls, …/guides/vision.
        // Thinking is on by default; 0.2.0 turned it off. Tools in thinking mode would
        // need reasoning_content sent back, and `required` is refused there: with
        // thinking off all three choices work. JSON mode plus tools: measured, works.
        ProviderId::DeepSeek => Preset {
            id,
            base_url: "https://api.deepseek.com",
            wire: wire(ReasoningField::Thinking),
            reasoning: Reasoning::Off,
            json_with_tools: true,
            tool_choices: ANY_CHOICE,
        },
        // https://docs.bigmodel.cn/api-reference/模型-api/对话补全,
        // https://docs.bigmodel.cn/cn/guide/capabilities/thinking,
        // https://docs.bigmodel.cn/cn/guide/capabilities/function-calling.
        // `thinking.type` defaults to enabled and the newest models refuse `disabled`,
        // so no switch is sent (as 0.2.0). `tool_choice` accepts only `auto`. Images
        // may be data URLs. Unmeasured: JSON mode plus tools.
        ProviderId::Zhipu => Preset {
            id,
            base_url: "https://open.bigmodel.cn/api/paas/v4",
            wire: wire(ReasoningField::Thinking),
            reasoning: Reasoning::Default,
            json_with_tools: false,
            tool_choices: &[Auto],
        },
        // https://docs.siliconflow.cn/cn/api-reference/chat-completions/chat-completions,
        // https://docs.siliconflow.cn/cn/userguide/capabilities/reasoning,
        // https://docs.siliconflow.cn/cn/userguide/guides/function-calling.
        // `enable_thinking` switches most reasoning models; its default is not
        // documented, so none is sent (as 0.2.0). Only `auto` is documented for
        // `tool_choice`. Unmeasured: JSON mode plus tools.
        ProviderId::SiliconFlow => Preset {
            id,
            base_url: "https://api.siliconflow.cn/v1",
            wire: wire(ReasoningField::EnableThinking),
            reasoning: Reasoning::Default,
            json_with_tools: false,
            tool_choices: &[Auto],
        },
        // https://help.aliyun.com/zh/model-studio/compatibility-of-openai-with-dashscope,
        // https://help.aliyun.com/zh/model-studio/deep-thinking,
        // https://help.aliyun.com/zh/model-studio/json-mode,
        // https://help.aliyun.com/zh/model-studio/qwen-function-calling,
        // https://help.aliyun.com/zh/model-studio/developer-reference/error-code.
        // JSON mode is refused while thinking is on ("Json mode response is not
        // supported when enable_thinking is true") and newer Qwen models think by
        // default, so thinking is turned off. Qwen models refuse `required`. The
        // messages must mention "json" (the tutor prompt does). Unmeasured: JSON mode
        // plus tools (one page says tools do not stream).
        ProviderId::Bailian => Preset {
            id,
            base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            wire: wire(ReasoningField::EnableThinking),
            reasoning: Reasoning::Off,
            json_with_tools: false,
            tool_choices: &[Auto, NoTools],
        },
        // https://www.volcengine.com/docs/82379/1494384 (Chat API),
        // https://www.volcengine.com/docs/82379/1330310 (model list).
        // `thinking.type` enabled/disabled; models with deep thinking think by default
        // and support differs per model, so no switch is sent (as 0.2.0). All
        // `tool_choice` values. `max_tokens` defaults to 4096; the app sends its own.
        // Unmeasured: JSON mode plus tools.
        ProviderId::Doubao => Preset {
            id,
            base_url: "https://ark.cn-beijing.volces.com/api/v3",
            wire: wire(ReasoningField::Thinking),
            reasoning: Reasoning::Default,
            json_with_tools: false,
            tool_choices: ANY_CHOICE,
        },
        // https://opencode.ai/docs/go. These are the common parts; [`opencode::profile`]
        // has each model's own. Measured for every listed model: they all take tools
        // and answer in the tutor's JSON.
        ProviderId::OpenCodeGo => Preset {
            id,
            base_url: opencode::BASE_URL,
            wire: Wire {
                include_usage: true,
                ..wire(ReasoningField::OpenCode(opencode::Levels {
                    off: opencode::Think::Nothing,
                    low: opencode::Think::Nothing,
                    high: opencode::Think::Nothing,
                    max: opencode::Think::Nothing,
                }))
            },
            reasoning: Reasoning::Off,
            json_with_tools: true,
            tool_choices: &[Auto],
        },
    }
}

/// The catalog under the existing settings: no model list (presets describe the
/// request format, not models), and the chat model as every purpose's default.
pub fn catalog_for(settings: &ChatSettings) -> Catalog {
    let model = chat_model(settings);
    Catalog {
        models: Vec::new(),
        defaults: PURPOSES.iter().map(|p| (*p, model.to_owned())).collect(),
    }
}

fn chat_model(settings: &ChatSettings) -> &str {
    let model = settings.model.trim();
    if model.is_empty() {
        DEFAULT_MODEL
    } else {
        model
    }
}

/// The model for `purpose` under the existing settings. In 0.3.0 every purpose uses
/// the chat model the student set (or [`DEFAULT_MODEL`]). A model that cannot meet
/// `need` is an error, never silently swapped. OpenCode Go's text-only models are
/// allowed: the request tells them that there was a picture ([`Wire::text_only`]).
pub fn select_for_settings(
    settings: &ChatSettings,
    _purpose: Purpose,
    need: ModelNeed,
) -> Result<Selection, LlmError> {
    let provider = provider_for(&settings.url);
    let preset = provider.map(preset);
    let mut model = typed_model(chat_model(settings), preset.as_ref());
    let flash = provider == Some(ProviderId::DeepSeek) && model.id == DEFAULT_MODEL;
    if flash {
        model.context_window = 1_000_000;
        model.reasoning = ReasoningSupport::Optional;
    }
    if provider == Some(ProviderId::OpenCodeGo) {
        return opencode_selection(model, need);
    }
    if let Some(reason) = shortfall(&model, need) {
        return Err(unsupported(&model.id, reason));
    }
    Ok(match preset {
        Some(p) => Selection {
            provider,
            model,
            // Flash also returns token usage on the default stream.
            wire: p.wire,
            reasoning: p.reasoning,
            tools_with_json: p.json_with_tools,
            tool_choices: p.tool_choices,
            efforts: if flash { EVERY_EFFORT } else { &[] },
        },
        None => Selection {
            provider: None,
            model,
            wire: Wire::default(),
            reasoning: Reasoning::Default,
            tools_with_json: false,
            tool_choices: &[Auto],
            efforts: &[],
        },
    })
}

const EVERY_EFFORT: &[Effort] = &[Effort::Low, Effort::High, Effort::Max];

fn opencode_selection(mut model: ModelInfo, need: ModelNeed) -> Result<Selection, LlmError> {
    let preset = preset(ProviderId::OpenCodeGo);
    let list = opencode::models();
    let listed = list.iter().find(|m| m.id == model.id);
    let profile = opencode::profile(&model.id, listed);
    if let Some(known) = listed {
        model.display_name.clone_from(&known.name);
        model.context_window = known.context;
        model.max_output = known.output;
        if !known.image {
            model.input = vec![InputKind::Text];
        }
    }
    model.reasoning = profile.reasoning;
    let need = ModelNeed {
        vision: false,
        ..need
    };
    if let Some(reason) = shortfall(&model, need) {
        return Err(unsupported(&model.id, reason));
    }
    let wire = Wire {
        reasoning: ReasoningField::OpenCode(profile.levels),
        json: profile.json,
        required: profile.required,
        text_only: !model.input.contains(&InputKind::Image),
        // The app's own prompt is enough for DeepSeek, and stays byte for byte the same.
        call_tools: !model.id.starts_with("deepseek-"),
        ..preset.wire
    };
    Ok(Selection {
        provider: Some(preset.id),
        model,
        wire,
        reasoning: preset.reasoning,
        tools_with_json: preset.json_with_tools,
        tool_choices: profile.tool_choices,
        efforts: profile.efforts,
    })
}

/// Every purpose's selection under the existing settings, with no special needs.
pub fn selections(settings: &ChatSettings) -> Result<HashMap<Purpose, Selection>, LlmError> {
    PURPOSES
        .iter()
        .map(|p| Ok((*p, select_for_settings(settings, *p, ModelNeed::default())?)))
        .collect()
}

/// A model the student typed. It is taken to do what 0.2.0 asked of every model (read
/// pictures, answer in JSON); it calls tools if its provider is a built-in one (all of
/// them document function calling). Its limits are unknown (0).
pub fn typed_model(id: &str, preset: Option<&Preset>) -> ModelInfo {
    ModelInfo {
        tools: preset.is_some(),
        ..unlisted_model(id)
    }
}

/// A model no catalog lists and no preset vouches for: pictures and JSON, as 0.2.0
/// assumed of every model, and nothing more.
pub fn unlisted_model(id: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        display_name: id.to_owned(),
        context_window: 0,
        max_output: 0,
        input: vec![InputKind::Text, InputKind::Image],
        tools: false,
        json_mode: true,
        reasoning: ReasoningSupport::None,
        prompt_cache: false,
        status: ModelStatus::Active,
        replaced_by: None,
    }
}

/// The selection rules over a catalog that lists models (StudyPal Cloud's `GET
/// /models`, later):
/// 1. a model chosen for this purpose is used if it meets the need, otherwise it is
///    an error (the student's choice is not overridden);
/// 2. otherwise the catalog's default for the purpose;
/// 3. if that one falls short, the first catalog model that meets the need;
/// 4. if none does, `ModelUnsupported`.
pub fn select(
    catalog: &Catalog,
    chosen: Option<&str>,
    purpose: Purpose,
    need: ModelNeed,
) -> Result<ModelInfo, LlmError> {
    let describe = |id: &str| {
        catalog
            .models
            .iter()
            .find(|m| m.id == id)
            .cloned()
            .unwrap_or_else(|| unlisted_model(id))
    };
    let chosen = chosen.map(str::trim).filter(|id| !id.is_empty());
    if let Some(id) = chosen {
        let model = describe(id);
        return match shortfall(&model, need) {
            None => Ok(model),
            Some(reason) => Err(unsupported(&model.id, reason)),
        };
    }
    if let Some(id) = catalog.defaults.get(&purpose) {
        let model = describe(id);
        if shortfall(&model, need).is_none() {
            return Ok(model);
        }
    }
    let usable = catalog.models.iter().find(|m| shortfall(m, need).is_none());
    match usable {
        Some(model) => Ok(model.clone()),
        None => Err(LlmError::new(
            ErrorCode::ModelUnsupported,
            format!("no model for {} meets {need:?}", purpose.as_str()),
        )),
    }
}

/// Why `model` cannot serve `need`, if it cannot. Unknown limits (0) never fail.
fn shortfall(model: &ModelInfo, need: ModelNeed) -> Option<&'static str> {
    if model.status == ModelStatus::Retired {
        Some("the model is retired")
    } else if need.vision && !model.input.contains(&InputKind::Image) {
        Some("the model cannot read pictures")
    } else if need.tools && !model.tools {
        Some("the model cannot call tools")
    } else if need.min_context > 0
        && model.context_window > 0
        && model.context_window < need.min_context
    {
        Some("the model's context window is too small")
    } else {
        None
    }
}

fn unsupported(id: &str, reason: &str) -> LlmError {
    LlmError::new(ErrorCode::ModelUnsupported, format!("{id}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_are_known_by_their_address() {
        let cases = [
            ("", Some(ProviderId::DeepSeek)),
            ("https://api.deepseek.com", Some(ProviderId::DeepSeek)),
            ("https://api.deepseek.com/", Some(ProviderId::DeepSeek)),
            ("https://api.deepseek.com/v1", Some(ProviderId::DeepSeek)),
            (
                "https://API.DeepSeek.com:443/v1",
                Some(ProviderId::DeepSeek),
            ),
            ("http://api.deepseek.com", None),
            ("https://api.deepseek.com:8443", None),
            ("https://api.deepseek.com.example.com", None),
            (
                "https://open.bigmodel.cn/api/paas/v4",
                Some(ProviderId::Zhipu),
            ),
            (
                "https://open.bigmodel.cn/api/paas/v4/",
                Some(ProviderId::Zhipu),
            ),
            (
                "https://open.bigmodel.cn/api/paas/v4/chat/completions",
                Some(ProviderId::Zhipu),
            ),
            (
                "https://api.siliconflow.cn/v1",
                Some(ProviderId::SiliconFlow),
            ),
            (
                "https://api.siliconflow.cn/v1/",
                Some(ProviderId::SiliconFlow),
            ),
            (
                "https://dashscope.aliyuncs.com/compatible-mode/v1",
                Some(ProviderId::Bailian),
            ),
            (
                "https://ws-123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
                Some(ProviderId::Bailian),
            ),
            (
                "https://ark.cn-beijing.volces.com/api/v3",
                Some(ProviderId::Doubao),
            ),
            (
                "https://ark.cn-beijing.volces.com/api/v3/",
                Some(ProviderId::Doubao),
            ),
            ("https://voice.cn-beijing.volces.com", None),
            (
                "https://opencode.ai/inference/go",
                Some(ProviderId::OpenCodeGo),
            ),
            (
                "https://opencode.ai/inference/go/openai/v1/chat/completions",
                Some(ProviderId::OpenCodeGo),
            ),
            (
                "https://OpenCode.ai/zen/go/v1/",
                Some(ProviderId::OpenCodeGo),
            ),
            (
                "http://127.0.0.1:8000/inference/go",
                Some(ProviderId::OpenCodeGo),
            ),
            ("https://opencode.ai/inference/openai/v1", None),
            ("https://opencode.ai/inference/google", None),
            ("http://opencode.ai/inference/go", None),
            ("https://opencode.ai.example.com/inference/go", None),
            ("https://llm.example.com/v1", None),
            ("http://127.0.0.1:8000/v1", None),
            ("not a url", None),
        ];
        for (url, want) in cases {
            assert_eq!(provider_for(url), want, "{url}");
        }
    }

    #[test]
    fn every_preset_points_at_itself_and_stays_conservative() {
        for id in ProviderId::ALL {
            let p = preset(id);
            assert_eq!(p.id, id);
            assert_eq!(provider_for(p.base_url), Some(id), "{}", p.base_url);
            assert!(p.base_url.starts_with("https://"));
            let go = id == ProviderId::OpenCodeGo;
            assert_eq!(p.wire.include_usage, go, "0.2.0 never sent stream_options");
            assert_ne!(p.wire.reasoning, ReasoningField::StudyPal);
            assert_ne!(
                p.wire.reasoning,
                ReasoningField::None,
                "every one has a switch"
            );
            assert!(p.tool_choices.contains(&Auto));
            assert_ne!(p.reasoning, Reasoning::On, "never turn thinking on");
            // Only measured providers may mix JSON mode and tools.
            assert_eq!(
                p.json_with_tools,
                go || id == ProviderId::DeepSeek,
                "{id:?}"
            );
        }
    }
}
