//! One error type for every model source. The codes are the protocol's
//! (model-protocol.md §5) plus three local ones; providers' own errors are mapped onto
//! them so the app handles a single set.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    InsufficientCredits,
    Forbidden,
    ModelUnsupported,
    ContextTooLong,
    ContentBlocked,
    RateLimited,
    UpstreamUnavailable,
    Internal,
    /// Local: the connection failed or broke off.
    Network,
    /// Local: no answer in time.
    Timeout,
    /// Local: the student stopped it.
    Cancelled,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 12] = [
        ErrorCode::Unauthorized,
        ErrorCode::InsufficientCredits,
        ErrorCode::Forbidden,
        ErrorCode::ModelUnsupported,
        ErrorCode::ContextTooLong,
        ErrorCode::ContentBlocked,
        ErrorCode::RateLimited,
        ErrorCode::UpstreamUnavailable,
        ErrorCode::Internal,
        ErrorCode::Network,
        ErrorCode::Timeout,
        ErrorCode::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::Unauthorized => "unauthorized",
            ErrorCode::InsufficientCredits => "insufficient_credits",
            ErrorCode::Forbidden => "forbidden",
            ErrorCode::ModelUnsupported => "model_unsupported",
            ErrorCode::ContextTooLong => "context_too_long",
            ErrorCode::ContentBlocked => "content_blocked",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::UpstreamUnavailable => "upstream_unavailable",
            ErrorCode::Internal => "internal",
            ErrorCode::Network => "network",
            ErrorCode::Timeout => "timeout",
            ErrorCode::Cancelled => "cancelled",
        }
    }

    /// A protocol error code, as a service writes it in `error.code`.
    pub fn from_protocol(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == code)
    }

    /// Whether the client retries it on its own (harness.md §4.4).
    pub fn retryable(self) -> bool {
        matches!(
            self,
            ErrorCode::RateLimited | ErrorCode::UpstreamUnavailable | ErrorCode::Network
        )
    }

    /// The fixed message the app shows for this error.
    pub fn user_message(self, language: Language) -> &'static str {
        use Language::{Chinese as Zh, English as En};
        match (self, language) {
            (ErrorCode::Unauthorized, Zh) => "API Key 无效或已过期，请在设置中检查。",
            (ErrorCode::Unauthorized, En) => {
                "The API key is invalid or has expired. Check it in Settings."
            }
            (ErrorCode::InsufficientCredits, Zh) => "账户余额或额度不足，请充值后再试。",
            (ErrorCode::InsufficientCredits, En) => {
                "Your account is out of balance or credits. Top up and try again."
            }
            (ErrorCode::Forbidden, Zh) => "当前账户无权使用这项服务或这个模型。",
            (ErrorCode::Forbidden, En) => "This account cannot use this service or model.",
            (ErrorCode::ModelUnsupported, Zh) => "所选模型不可用，请在设置中更换模型。",
            (ErrorCode::ModelUnsupported, En) => {
                "The selected model is not available. Choose another one in Settings."
            }
            (ErrorCode::ContextTooLong, Zh) => "这次对话内容太长了，请开始新的对话或减少附件。",
            (ErrorCode::ContextTooLong, En) => {
                "This conversation is too long. Start a new one or attach fewer files."
            }
            (ErrorCode::ContentBlocked, Zh) => "这条内容无法处理。",
            (ErrorCode::ContentBlocked, En) => "This content can't be processed.",
            (ErrorCode::RateLimited, Zh) => "请求太频繁了，请稍等片刻再试。",
            (ErrorCode::RateLimited, En) => "Too many requests. Wait a moment and try again.",
            (ErrorCode::UpstreamUnavailable, Zh) => "模型服务暂时不可用，请稍后再试。",
            (ErrorCode::UpstreamUnavailable, En) => {
                "The model service is temporarily unavailable. Try again later."
            }
            (ErrorCode::Internal, Zh) => "模型服务出错了，请稍后再试。",
            (ErrorCode::Internal, En) => "The model service ran into an error. Try again later.",
            (ErrorCode::Network, Zh) => "网络连接失败，请检查网络后重试。",
            (ErrorCode::Network, En) => "The connection failed. Check your network and retry.",
            (ErrorCode::Timeout, Zh) => "模型服务响应超时，请重试。",
            (ErrorCode::Timeout, En) => "The model service took too long to answer. Retry.",
            (ErrorCode::Cancelled, Zh) => "已停止。",
            (ErrorCode::Cancelled, En) => "Stopped.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

/// An error from a model service, or from talking to one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct LlmError {
    pub code: ErrorCode,
    /// What the service or the client said, for diagnostics. Never shown as is.
    pub message: String,
    /// How long the service asked us to wait before retrying.
    pub retry_after: Option<Duration>,
}

impl LlmError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Network, message)
    }

    pub fn timeout() -> Self {
        Self::new(ErrorCode::Timeout, "no answer in time")
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "stopped")
    }

    /// An HTTP error response. `retry_after` is the `Retry-After` header, if any.
    pub fn from_http(status: u16, retry_after: Option<&str>, body: &[u8]) -> Self {
        let text = String::from_utf8_lossy(body);
        let parsed: Option<Value> = serde_json::from_slice(body).ok();
        let detail = parsed.as_ref().map(ErrorDetail::from_json);
        let code = opencode_refusal(&text)
            .or_else(|| detail.as_ref().and_then(|d| d.code()))
            .or_else(|| (status == 400).then(|| from_message(&text)).flatten())
            .unwrap_or_else(|| from_status(status));
        let message = detail
            .as_ref()
            .map(|d| d.message.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| text.trim().to_owned());
        let retry_after = retry_after
            .and_then(|h| h.trim().parse::<f64>().ok())
            .or_else(|| detail.as_ref().and_then(|d| d.retry_after))
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(Duration::from_secs_f64);
        Self {
            code,
            message: clip(&format!("HTTP {status}: {message}")),
            retry_after,
        }
    }

    /// An `error` object inside an otherwise successful stream.
    pub fn from_stream_error(error: &Value) -> Self {
        let detail = ErrorDetail::from_json(&serde_json::json!({ "error": error }));
        let code = detail
            .code()
            .or_else(|| from_message(&detail.message))
            .unwrap_or(ErrorCode::Internal);
        Self {
            code,
            message: clip(&format!("stream error: {}", detail.message)),
            retry_after: detail
                .retry_after
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64),
        }
    }
}

/// Whether a service rejected the requested output length, so the request should be
/// sent again without `max_tokens`. The same test 0.2.0 used.
pub fn rejects_output_limit(status: u16, body: &str) -> bool {
    status == 400 && body.contains("token")
}

fn clip(text: &str) -> String {
    const LIMIT: usize = 500;
    match text.char_indices().nth(LIMIT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// The parts of an error body we look at, whatever shape the provider uses:
/// `{"error": {"code", "type", "message"}}` (OpenAI and most compatible services,
/// StudyPal Cloud), `{"error": "text"}`, or a flat `{"code", "message"}`.
struct ErrorDetail {
    codes: Vec<String>,
    message: String,
    retry_after: Option<f64>,
}

impl ErrorDetail {
    fn from_json(body: &Value) -> Self {
        let inner = match body.get("error") {
            Some(Value::Object(_)) => &body["error"],
            Some(Value::String(text)) => {
                return Self {
                    codes: Vec::new(),
                    message: text.clone(),
                    retry_after: None,
                }
            }
            _ => body,
        };
        let text = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let codes = ["code", "type", "status"]
            .iter()
            .filter_map(|key| inner.get(*key).and_then(text))
            .collect();
        Self {
            codes,
            message: inner.get("message").and_then(text).unwrap_or_default(),
            retry_after: inner.get("retry_after").and_then(Value::as_f64),
        }
    }

    fn code(&self) -> Option<ErrorCode> {
        self.codes
            .iter()
            .find_map(|c| ErrorCode::from_protocol(c).or_else(|| from_provider_code(c)))
    }
}

/// Error codes that providers put in their bodies. Unknown codes fall through to the
/// message and then to the HTTP status.
fn from_provider_code(code: &str) -> Option<ErrorCode> {
    let code = code.to_ascii_lowercase();
    Some(match code.as_str() {
        "invalid_api_key"
        | "invalidapikey"
        | "authentication_error"
        | "authenticationerror"
        | "invalid_authentication" => ErrorCode::Unauthorized,
        "insufficient_quota"
        | "insufficient_balance"
        | "arrearage"
        | "accountoverdueerror"
        | "1113" => ErrorCode::InsufficientCredits,
        "permission_denied" | "permissiondenied" | "accessdenied" => ErrorCode::Forbidden,
        "model_not_found" | "modelnotfound" | "invalidendpointormodel.notfound" | "1211" => {
            ErrorCode::ModelUnsupported
        }
        "context_length_exceeded" | "1261" => ErrorCode::ContextTooLong,
        "content_filter"
        | "content_policy_violation"
        | "datainspectionfailed"
        | "data_inspection_failed"
        | "sensitivecontentdetected"
        | "1301" => ErrorCode::ContentBlocked,
        "rate_limit_exceeded" | "ratelimitexceeded" | "throttling" | "1302" | "1303" => {
            ErrorCode::RateLimited
        }
        "server_overloaded" | "serveroverloaded" | "overloaded_error" | "service_unavailable" => {
            ErrorCode::UpstreamUnavailable
        }
        _ => return None,
    })
}

/// What OpenCode Go says when the subscription does not cover a request. Its codes do
/// not tell these apart, and waiting does not help, so they come before the status.
fn opencode_refusal(message: &str) -> Option<ErrorCode> {
    let m = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&["included in opencode go", "trains on request data"]) {
        Some(ErrorCode::ModelUnsupported)
    } else if has(&["usage limit", "insufficient balance", "creditserror"]) {
        Some(ErrorCode::InsufficientCredits)
    } else if has(&["subscription required", "not available in your region"]) {
        Some(ErrorCode::Forbidden)
    } else {
        None
    }
}

/// A 400 without a known code: look at the message.
fn from_message(message: &str) -> Option<ErrorCode> {
    let m = message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&[
        "context length",
        "context_length",
        "maximum context",
        "context window",
        "prompt is too long",
        "input is too long",
        "too many input tokens",
        "上下文长度",
    ]) {
        Some(ErrorCode::ContextTooLong)
    } else if has(&[
        "content filter",
        "content_filter",
        "content policy",
        "inappropriate",
        "sensitive",
        "敏感",
        "不安全",
    ]) {
        Some(ErrorCode::ContentBlocked)
    } else if m.contains("model")
        && has(&[
            "not exist",
            "not found",
            "does not exist",
            "unsupported",
            "不存在",
        ])
    {
        Some(ErrorCode::ModelUnsupported)
    } else {
        None
    }
}

fn from_status(status: u16) -> ErrorCode {
    match status {
        401 => ErrorCode::Unauthorized,
        402 => ErrorCode::InsufficientCredits,
        403 => ErrorCode::Forbidden,
        404 => ErrorCode::ModelUnsupported,
        408 => ErrorCode::Timeout,
        413 => ErrorCode::ContextTooLong,
        429 => ErrorCode::RateLimited,
        502..=504 | 529 => ErrorCode::UpstreamUnavailable,
        _ => ErrorCode::Internal,
    }
}
