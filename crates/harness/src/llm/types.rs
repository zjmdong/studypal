//! Requests, messages and stream events, and how a request becomes the JSON body of
//! an OpenAI-compatible `POST /chat/completions`.

use super::opencode::{Levels, Think};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use uuid::Uuid;

/// A new request id. Time-ordered (UUID v7). One per logical request: a network retry
/// sends the same id again.
pub fn new_request_id() -> Uuid {
    Uuid::now_v7()
}

/// What a request is for. Picks the default model and is sent as `X-StudyPal-Purpose`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Live,
    Chat,
    Memory,
    Compact,
    Practice,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::Live => "live",
            Purpose::Chat => "chat",
            Purpose::Memory => "memory",
            Purpose::Compact => "compact",
            Purpose::Practice => "practice",
        }
    }
}

/// One message of the conversation sent to the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Message {
    System(String),
    User(Content),
    /// A reply. `content` is `None` only for a reply that is nothing but tool calls.
    Assistant {
        #[serde(default)]
        reasoning_content: String,
        content: Option<String>,
        tool_calls: Vec<ToolCall>,
    },
    /// The result of one tool call, given back to the model as data.
    Tool {
        call_id: String,
        content: String,
    },
}

/// A user message: plain text, or text and pictures in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Content {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Part {
    Text(String),
    /// A picture as a `data:` URL.
    Image(String),
}

/// A complete tool call the model asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// The arguments exactly as the model wrote them. Usually JSON, but not checked
    /// here: invalid arguments go back to the model as a tool error.
    pub arguments: String,
}

/// A tool the model may call this round.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: Value,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolChoice {
    #[default]
    Auto,
    None,
    Required,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseFormat {
    /// `{"type":"json_object"}`: the reply is one JSON object.
    JsonObject,
    /// The same, after a reply that was not JSON: JSON mode even where it keeps the model
    /// from calling tools ([`JsonRule::WithoutTools`]).
    JsonStrict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    High,
    Max,
}

impl Reasoning {
    pub fn enabled(self) -> bool {
        matches!(self, Self::Effort(_) | Self::On)
    }
    pub fn output(self, ordinary: u32) -> u32 {
        match self {
            Self::Effort(Effort::Max) => 131_072,
            Self::Effort(_) => 65_536,
            _ => ordinary,
        }
    }
}

/// Whether the model should think before answering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reasoning {
    Off,
    On,
    Effort(Effort),
    /// Leave it to the service.
    #[default]
    Default,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    /// A StudyPal Cloud model code, or the provider's own model name.
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSchema>,
    pub tool_choice: ToolChoice,
    pub response_format: Option<ResponseFormat>,
    /// Sent as `max_tokens`. `None` leaves the service's default.
    pub max_output: Option<u32>,
    pub reasoning: Reasoning,
    pub purpose: Purpose,
    pub request_id: Uuid,
}

/// How a service expects the parts of a request that providers do not agree on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wire {
    pub reasoning: ReasoningField,
    /// Send `stream_options: {"include_usage": true}` so the last event carries usage.
    /// The protocol asks for it, but 0.2.0 never sent it: turning it on changes the
    /// request body.
    pub include_usage: bool,
    pub json: JsonRule,
    pub required: RequiredCall,
    /// Remind the model to call a tool rather than say it will.
    pub call_tools: bool,
    /// The model reads text only: pictures are replaced by a note saying so.
    pub text_only: bool,
}

/// When JSON mode may be asked for. The prompt always describes the JSON as well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JsonRule {
    #[default]
    Always,
    /// Only when no tools are offered: with both, the model never calls one.
    WithoutTools,
    Never,
}

/// How to make the model call a tool ([`ToolChoice::Required`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RequiredCall {
    /// `tool_choice: "required"`.
    #[default]
    Choice,
    /// The service refuses or ignores that value: ask in words.
    Ask,
}

const JSON_ONLY: &str =
    "\n输出格式：只输出一个 JSON 对象本身，不要加代码块标记或其他文字。需要用工具时，直接调用工具。";
const CALL_TOOLS: &str = "\n工具规则：需要保存记忆、查找资料或读取附件时，这一步就直接调用工具，不要先说“我先读取”“我来记下”。没有调用工具，就不能说已经记住或已经读过。";
const CALL_NOW: &str = "这一步必须先调用提供的工具，不要写回答。";
const NO_PICTURE: &str =
    "（这里有一张图片，但你看不了图。需要看图才能回答时，请告诉学生换一个能看图的模型。）";

/// Where a service reads the thinking switch from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReasoningField {
    /// The service has no switch: send nothing.
    #[default]
    None,
    /// `thinking: {"type": "disabled" | "enabled"}`, as DeepSeek's own API reads it.
    Thinking,
    /// `enable_thinking: false | true`, as Alibaba Cloud Bailian and SiliconFlow read it.
    EnableThinking,
    /// `x_studypal: {"reasoning": "off" | "on"}`, the protocol's extension field.
    StudyPal,
    /// OpenCode Go: each model has its own way.
    OpenCode(Levels),
}

impl ToolSchema {
    pub(crate) fn to_json(&self) -> Value {
        json!({"type":"function","function":{"name":self.name,"description":self.description,"parameters":self.parameters}})
    }
}

impl ChatRequest {
    /// The JSON body of the streaming request. Object keys come out in alphabetical
    /// order (serde_json without `preserve_order`), as the 0.2.0 app sent them.
    pub fn body(&self, wire: &Wire) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(self.model));
        body.insert(
            "messages".into(),
            Value::Array(
                self.messages
                    .iter()
                    .map(|message| {
                        let mut value = message.to_json();
                        if self.reasoning.enabled() && !self.tools.is_empty() {
                            if let Message::Assistant {
                                reasoning_content, ..
                            } = message
                            {
                                let replay = match wire.reasoning {
                                    ReasoningField::Thinking => true,
                                    ReasoningField::OpenCode(_) => !reasoning_content.is_empty(),
                                    _ => false,
                                };
                                if replay {
                                    value["reasoning_content"] = json!(reasoning_content);
                                }
                            }
                        }
                        if wire.text_only {
                            hide_pictures(&mut value);
                        }
                        value
                    })
                    .collect(),
            ),
        );
        body.insert("stream".into(), json!(true));
        let json_mode = match (self.response_format, wire.json) {
            (None, _) | (_, JsonRule::Never) => false,
            (Some(ResponseFormat::JsonObject), JsonRule::WithoutTools) => self.tools.is_empty(),
            _ => true,
        };
        if json_mode {
            body.insert("response_format".into(), json!({"type": "json_object"}));
        } else if self.response_format.is_some() {
            // The first message stays the same all through a conversation, for the cache.
            let first = &mut body["messages"][0];
            if let (true, Some(text)) = (first["role"] == "system", first["content"].as_str()) {
                first["content"] = json!(format!("{text}{JSON_ONLY}"));
            }
        }
        if wire.call_tools && !self.tools.is_empty() {
            let first = &mut body["messages"][0];
            if let (true, Some(text)) = (first["role"] == "system", first["content"].as_str()) {
                first["content"] = json!(format!("{text}{CALL_TOOLS}"));
            }
        }
        if let Some(max) = self.max_output {
            body.insert("max_tokens".into(), json!(max));
        }
        if !self.tools.is_empty() {
            let tools = self.tools.iter().map(ToolSchema::to_json);
            body.insert("tools".into(), Value::Array(tools.collect()));
            let choice = match self.tool_choice {
                ToolChoice::Auto => "auto",
                ToolChoice::None => "none",
                ToolChoice::Required if self.reasoning.enabled() && !wire.call_tools => "auto",
                // Asking in words works while thinking too; the parameter often does not.
                ToolChoice::Required
                    if wire.required == RequiredCall::Ask || self.reasoning.enabled() =>
                {
                    if let Some(messages) = body["messages"].as_array_mut() {
                        messages.push(json!({"role": "system", "content": CALL_NOW}));
                    }
                    "auto"
                }
                ToolChoice::Required => "required",
            };
            body.insert("tool_choice".into(), json!(choice));
        }
        if wire.include_usage {
            body.insert("stream_options".into(), json!({"include_usage": true}));
        }
        let switch = match self.reasoning {
            Reasoning::Off => Some(false),
            Reasoning::On | Reasoning::Effort(_) => Some(true),
            Reasoning::Default => None,
        };
        match (wire.reasoning, switch) {
            (ReasoningField::OpenCode(levels), Some(_)) => {
                let think = match self.reasoning {
                    Reasoning::Off | Reasoning::Default => levels.off,
                    Reasoning::Effort(Effort::Low) => levels.low,
                    Reasoning::On | Reasoning::Effort(Effort::High) => levels.high,
                    Reasoning::Effort(Effort::Max) => levels.max,
                };
                match think {
                    Think::Nothing => {}
                    Think::Effort(level) => {
                        body.insert("reasoning_effort".into(), json!(level));
                    }
                    Think::Type(kind) => {
                        body.insert("thinking".into(), json!({"type": kind}));
                    }
                    Think::Split => {
                        body.insert("thinking".into(), json!({"type": "adaptive"}));
                        body.insert("reasoning_split".into(), json!(true));
                    }
                }
            }
            (ReasoningField::Thinking, Some(on)) => {
                if let Reasoning::Effort(level) = self.reasoning {
                    body.insert("reasoning_effort".into(), json!(level));
                }
                let kind = if on { "enabled" } else { "disabled" };
                body.insert("thinking".into(), json!({"type": kind}));
            }
            (ReasoningField::EnableThinking, Some(on)) => {
                body.insert("enable_thinking".into(), json!(on));
            }
            (ReasoningField::StudyPal, Some(on)) => {
                let value = if on { "on" } else { "off" };
                body.insert("x_studypal".into(), json!({"reasoning": value}));
            }
            _ => {}
        }
        Value::Object(body)
    }
}

fn hide_pictures(message: &mut Value) {
    for part in message["content"].as_array_mut().into_iter().flatten() {
        if part["type"] == "image_url" {
            *part = json!({"type": "text", "text": NO_PICTURE});
        }
    }
}

impl Message {
    pub(crate) fn to_json(&self) -> Value {
        match self {
            Message::System(text) => json!({"role": "system", "content": text}),
            Message::User(Content::Text(text)) => json!({"role": "user", "content": text}),
            Message::User(Content::Parts(parts)) => {
                let parts: Vec<Value> = parts
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => json!({"type": "text", "text": text}),
                        Part::Image(url) => json!({"type": "image_url", "image_url": {"url": url}}),
                    })
                    .collect();
                json!({"role": "user", "content": parts})
            }
            Message::Assistant {
                content,
                tool_calls,
                ..
            } => {
                let mut message = Map::new();
                message.insert("role".into(), json!("assistant"));
                message.insert("content".into(), json!(content));
                if !tool_calls.is_empty() {
                    let calls = tool_calls.iter().map(|call| {
                        json!({"id": call.id, "type": "function",
                               "function": {"name": call.name, "arguments": call.arguments}})
                    });
                    message.insert("tool_calls".into(), Value::Array(calls.collect()));
                }
                Value::Object(message)
            }
            Message::Tool { call_id, content } => {
                json!({"role": "tool", "tool_call_id": call_id, "content": content})
            }
        }
    }
}

/// Token counts of one response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    /// Input tokens served from the provider's prompt cache. Part of `input_tokens`.
    pub cached_tokens: u32,
    pub output_tokens: u32,
    #[serde(default)]
    pub reasoning: u32,
    #[serde(default)]
    pub cache_miss: Option<u32>,
}

/// Why the model stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    /// It hit `max_tokens`: the reply is cut off.
    Length,
    ToolCalls,
    ContentFilter,
    Other(String),
}

impl FinishReason {
    pub fn parse(value: &str) -> Self {
        match value {
            "stop" => FinishReason::Stop,
            "length" => FinishReason::Length,
            "tool_calls" | "function_call" => FinishReason::ToolCalls,
            "content_filter" | "sensitive" => FinishReason::ContentFilter,
            other => FinishReason::Other(other.to_owned()),
        }
    }
}

/// One step of a streamed reply.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    Reasoning(String),
    /// More reply text.
    Text(String),
    /// A piece of a tool call. The id and name come once, usually in the first piece;
    /// the arguments arrive in fragments to be joined in order.
    ToolCallDelta {
        index: u32,
        id: Option<String>,
        name: Option<String>,
        args_fragment: String,
    },
    Usage(Usage),
    /// The reply is complete. Always the last event.
    Done {
        finish: FinishReason,
    },
}

/// Kinds of input a model accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputKind {
    Text,
    Image,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningSupport {
    #[default]
    None,
    Optional,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelStatus {
    #[default]
    Active,
    Deprecated,
    Retired,
}

/// What a model can do. Filled from `GET /models` or from a built-in provider preset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: String,
    pub context_window: u32,
    pub max_output: u32,
    pub input: Vec<InputKind>,
    pub tools: bool,
    pub json_mode: bool,
    pub reasoning: ReasoningSupport,
    pub prompt_cache: bool,
    pub status: ModelStatus,
    pub replaced_by: Option<String>,
}

/// The models a provider offers and its default for each purpose. Choosing among them
/// is H-05.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub models: Vec<ModelInfo>,
    pub defaults: HashMap<Purpose, String>,
}
