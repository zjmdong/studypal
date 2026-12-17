//! The BYOK provider: the student's own API key at an OpenAI-compatible service.
//!
//! It sends [`ChatRequest::body`] to `<base>/chat/completions` and streams the reply.
//! It retries what is worth retrying before any output has arrived, drops `max_tokens`
//! once if the service rejects it (as 0.2.0 did), and limits both time without
//! model output and the whole request.
//! It sends no `X-StudyPal-*` headers: those belong to StudyPal Cloud.

use super::catalog::{provider_for, ProviderId};
use super::error::{rejects_output_limit, ErrorCode, LlmError};
use super::opencode;
use super::provider::{EventStream, Provider};
use super::stream::events;
use super::types::{
    Catalog, ChatRequest, JsonRule, ReasoningField, RequiredCall, StreamEvent, ToolChoice, Wire,
};
use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use reqwest::header::{CONTENT_TYPE, RETRY_AFTER, USER_AGENT};
use reqwest::{Client, Url};
use std::fmt;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// DeepSeek's own API, used when no address is set.
pub const DEFAULT_BASE: &str = "https://api.deepseek.com";
/// A long streamed reply outlasts the usual timeouts; this bounds the whole request.
pub const ANSWER_TIME: Duration = Duration::from_secs(300);
/// The wait without output for a model that thinks without showing it.
const HIDDEN_THINKING: Duration = Duration::from_secs(240);

/// An API key. Its `Debug` output never shows the key.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The key itself, for the `Authorization` header.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Hides the key wherever it appears in `text`.
    fn scrub(&self, text: &str) -> String {
        if self.0.is_empty() {
            text.to_owned()
        } else {
            text.replace(&self.0, "***")
        }
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "ApiKey(none)"
        } else {
            "ApiKey(***)"
        })
    }
}

impl From<&str> for ApiKey {
    fn from(key: &str) -> Self {
        Self::new(key)
    }
}

impl From<String> for ApiKey {
    fn from(key: String) -> Self {
        Self::new(key)
    }
}

/// Why a BYOK provider could not be set up. The messages are the app's own.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("服务地址无效")]
    InvalidUrl,
    #[error("远程服务需要 HTTPS 地址")]
    NeedsHttps,
    #[error("服务地址不能包含凭据、查询或片段")]
    UrlExtras,
    #[error("请配置 DeepSeek API Key")]
    MissingKey,
    #[error("无法创建网络客户端：{0}")]
    Client(String),
}

/// The chat address for a configured base address, by the app's rules: empty means
/// DeepSeek's own API; remote services need HTTPS (this computer may use HTTP); no
/// credentials, query or fragment; `/chat/completions` is added unless already there.
pub fn chat_url(base: &str) -> Result<Url, ConfigError> {
    let raw = if base.is_empty() {
        DEFAULT_BASE
    } else {
        base.trim_end_matches('/')
    };
    let url = Url::parse(raw).map_err(|_| ConfigError::InvalidUrl)?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !(url.scheme() == "https" || (local && url.scheme() == "http")) {
        return Err(ConfigError::NeedsHttps);
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ConfigError::UrlExtras);
    }
    // Go has one chat address, whichever of its addresses was entered.
    if provider_for(url.as_str()) == Some(ProviderId::OpenCodeGo) {
        let target = opencode::chat_url(&url.origin().ascii_serialization());
        return Url::parse(&target).map_err(|_| ConfigError::InvalidUrl);
    }
    let base = url.as_str().trim_end_matches('/');
    let target = if base.ends_with("/chat/completions") {
        base.to_owned()
    } else {
        format!("{base}/chat/completions")
    };
    Url::parse(&target).map_err(|_| ConfigError::InvalidUrl)
}

/// Whether the address is DeepSeek's own API.
pub fn is_official(url: &Url) -> bool {
    url.origin().ascii_serialization() == DEFAULT_BASE
}

/// When to try again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt.
    pub max_retries: u32,
    /// The first wait; it doubles with each retry.
    pub base_delay: Duration,
    pub max_delay: Duration,
    /// A `Retry-After` longer than this is not waited for: the error goes to the caller.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(4),
            max_retry_after: Duration::from_secs(20),
        }
    }
}

/// Who is asking, for services that want to know (OpenCode Go refuses requests without
/// a session).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// The app's own name and version, such as `StudyPal/0.3.2`.
    pub agent: String,
    /// The same for every request of one conversation. Must not identify the student.
    pub session: String,
}

/// What the caller decides: where to send, with which key, in which request format.
#[derive(Clone, Debug)]
pub struct ByokConfig {
    /// The base address from the settings (may be empty).
    pub url: String,
    /// The key to send. The caller resolves fallbacks; empty sends no `Authorization`.
    pub key: ApiKey,
    pub wire: Wire,
    /// Sent to OpenCode Go only.
    pub identity: Option<Identity>,
    /// The whole request, from sending to the last event.
    pub timeout: Duration,
    /// From sending to the first content delta, then between content deltas.
    pub progress_timeout: Duration,
    pub retry: RetryPolicy,
    /// What [`Provider::catalog`] returns: the provider presets, filled by the caller.
    pub catalog: Catalog,
}

impl ByokConfig {
    pub fn new(url: impl Into<String>, key: impl Into<ApiKey>, wire: Wire) -> Self {
        Self {
            url: url.into(),
            key: key.into(),
            wire,
            identity: None,
            timeout: ANSWER_TIME,
            progress_timeout: Duration::from_secs(45),
            retry: RetryPolicy::default(),
            catalog: Catalog::default(),
        }
    }
}

/// How long a request took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// From sending to the first text, reasoning or tool call.
    pub first_token: Option<Duration>,
    /// From sending to the end of the stream, or to the error.
    pub total: Option<Duration>,
    /// HTTP requests sent, including retries.
    pub attempts: u32,
}

/// Where a request's [`Timing`] can be read while and after it streams.
#[derive(Clone, Debug, Default)]
pub struct TimingHandle(Arc<Mutex<Timing>>);

impl TimingHandle {
    pub fn get(&self) -> Timing {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut Timing)) {
        change(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

/// A streamed reply and its timing.
pub struct ChatStream {
    pub events: EventStream,
    pub timing: TimingHandle,
}

#[derive(Clone, Debug)]
pub struct ByokProvider {
    http: Client,
    url: Url,
    config: ByokConfig,
}

impl ByokProvider {
    pub fn new(config: ByokConfig) -> Result<Self, ConfigError> {
        let url = chat_url(&config.url)?;
        if config.key.is_empty() && is_official(&url) {
            return Err(ConfigError::MissingKey);
        }
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| ConfigError::Client(e.to_string()))?;
        Ok(Self { http, url, config })
    }

    /// The address requests go to.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Send the request and return the stream with its timing. Errors before any
    /// output (after retries) come back here; later ones end the stream.
    pub async fn start(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<ChatStream, LlmError> {
        let timing = TimingHandle::default();
        let now = Instant::now();
        let timeout = if request.reasoning.enabled() && self.config.timeout == ANSWER_TIME {
            Duration::from_secs(600)
        } else {
            self.config.timeout
        };
        // Some Go models think for minutes without streaming their thoughts.
        let progress_timeout = match self.config.wire.reasoning {
            ReasoningField::OpenCode(_) if request.reasoning.enabled() => {
                self.config.progress_timeout.max(HIDDEN_THINKING)
            }
            _ => self.config.progress_timeout,
        };
        let identity = (provider_for(self.url.as_str()) == Some(ProviderId::OpenCodeGo))
            .then(|| self.config.identity.clone())
            .flatten();
        let mut session = Session {
            http: self.http.clone(),
            url: self.url.clone(),
            key: self.config.key.clone(),
            wire: self.config.wire,
            policy: self.config.retry,
            request,
            cancel,
            started_at: now,
            overall_deadline: now + timeout,
            progress_timeout,
            identity,
            last_progress: None,
            timing: timing.clone(),
            retries: 0,
            drop_limit: false,
            output: false,
            finished: false,
            inner: None,
        };
        if let Err(e) = session.open().await {
            return Err(session.failed(e));
        }
        let events = stream::unfold(session, |mut session| async move {
            session.next().await.map(|item| (item, session))
        })
        .boxed();
        Ok(ChatStream { events, timing })
    }
}

#[async_trait]
impl Provider for ByokProvider {
    fn id(&self) -> &str {
        "byok"
    }

    async fn catalog(&self) -> Result<Catalog, LlmError> {
        Ok(self.config.catalog.clone())
    }

    async fn chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        Ok(self.start(request, cancel).await?.events)
    }
}

/// One request, through its retries, to the end of its stream.
struct Session {
    http: Client,
    url: Url,
    key: ApiKey,
    wire: Wire,
    policy: RetryPolicy,
    request: ChatRequest,
    cancel: CancellationToken,
    started_at: Instant,
    overall_deadline: Instant,
    progress_timeout: Duration,
    identity: Option<Identity>,
    last_progress: Option<Instant>,
    timing: TimingHandle,
    retries: u32,
    /// The service rejected `max_tokens`: send without it.
    drop_limit: bool,
    /// Something has been streamed: no more retries.
    output: bool,
    finished: bool,
    inner: Option<EventStream>,
}

/// Runs `work` unless the request is cancelled or out of time first.
async fn guard<T>(
    cancel: &CancellationToken,
    deadline: Instant,
    work: impl Future<Output = T>,
) -> Result<T, LlmError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(LlmError::cancelled()),
        _ = tokio::time::sleep_until(deadline) => Err(LlmError::timeout()),
        value = work => Ok(value),
    }
}

fn from_reqwest(error: reqwest::Error) -> LlmError {
    if error.is_timeout() {
        LlmError::timeout()
    } else {
        LlmError::network(error.to_string())
    }
}

/// Check parsed content, not byte arrivals. Preserve whitespace in the stream
/// (it can be part of a string) but don't let it extend the wait on its own.
fn is_progress(event: &StreamEvent) -> bool {
    let visible = |s: &str| !s.trim().is_empty();
    match event {
        StreamEvent::Reasoning(text) | StreamEvent::Text(text) => visible(text),
        StreamEvent::ToolCallDelta {
            id,
            name,
            args_fragment,
            ..
        } => {
            id.as_deref().is_some_and(visible)
                || name.as_deref().is_some_and(visible)
                || visible(args_fragment)
        }
        StreamEvent::Usage(_) | StreamEvent::Done { .. } => false,
    }
}

impl Session {
    /// Retries, HTTP headers and SSE keep-alives share the same wait budget.
    fn deadline(&self) -> Instant {
        self.overall_deadline
            .min(self.last_progress.unwrap_or(self.started_at) + self.progress_timeout)
    }

    /// Connect, retrying while the errors allow.
    async fn open(&mut self) -> Result<(), LlmError> {
        loop {
            match self.connect().await {
                Ok(stream) => {
                    self.inner = Some(stream);
                    return Ok(());
                }
                Err(e) => self.wait_to_retry(e).await?,
            }
        }
    }

    /// Wait before the next attempt, or give the error back if there is none.
    async fn wait_to_retry(&mut self, error: LlmError) -> Result<(), LlmError> {
        if self.output || !error.code.retryable() || self.retries >= self.policy.max_retries {
            return Err(error);
        }
        let backoff = self
            .policy
            .base_delay
            .saturating_mul(1 << self.retries.min(16))
            .min(self.policy.max_delay);
        let delay = error.retry_after.unwrap_or(backoff);
        if delay > self.policy.max_retry_after || Instant::now() + delay >= self.overall_deadline {
            return Err(error);
        }
        self.retries += 1;
        guard(&self.cancel, self.deadline(), tokio::time::sleep(delay)).await
    }

    /// OpenCode Go serves many models and may move one to another host: when a field is
    /// refused, say it another way. Each field is changed once.
    fn adapt(&mut self, status: u16, body: &str) -> bool {
        if self.identity.is_none() || !matches!(status, 400 | 422) {
            return false;
        }
        let calls = !self.request.tools.is_empty();
        if body.contains("tool_choice") && calls {
            if self.request.tool_choice == ToolChoice::None {
                self.request.tools.clear();
                return true;
            }
            if self.request.tool_choice == ToolChoice::Required
                && self.wire.required == RequiredCall::Choice
            {
                self.wire.required = RequiredCall::Ask;
                return true;
            }
        }
        if body.contains("response_format") && self.wire.json != JsonRule::Never {
            self.wire.json = JsonRule::Never;
            return true;
        }
        let thinking = body.contains("reasoning") || body.contains("thinking");
        if thinking && self.wire.reasoning != ReasoningField::None {
            self.wire.reasoning = ReasoningField::None;
            return true;
        }
        false
    }

    /// One HTTP request, plus the resends without what the service refuses.
    async fn connect(&mut self) -> Result<EventStream, LlmError> {
        loop {
            let mut request = self.request.clone();
            if self.drop_limit {
                request.max_output = None;
            }
            let body = serde_json::to_vec(&request.body(&self.wire))
                .map_err(|e| LlmError::new(ErrorCode::Internal, e.to_string()))?;
            // reqwest's per-request timeout remains a hard cap. A rolling
            // deadline here would cut off answers still making progress.
            let remaining = self
                .overall_deadline
                .saturating_duration_since(Instant::now());
            let mut http = self
                .http
                .post(self.url.clone())
                .header(CONTENT_TYPE, "application/json")
                .timeout(remaining.max(Duration::from_millis(1)))
                .body(body);
            if !self.key.is_empty() {
                http = http.bearer_auth(self.key.expose());
            }
            if let Some(identity) = &self.identity {
                http = http
                    .header(USER_AGENT, &identity.agent)
                    .header("x-opencode-session", &identity.session);
            }
            self.timing.update(|t| t.attempts += 1);
            let response = guard(&self.cancel, self.deadline(), http.send())
                .await?
                .map_err(from_reqwest)?;
            let status = response.status();
            if status.is_success() {
                return Ok(events(response.bytes_stream()));
            }
            let retry_after = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let body = guard(&self.cancel, self.deadline(), response.bytes())
                .await?
                .unwrap_or_default();
            let text = String::from_utf8_lossy(&body);
            if !self.drop_limit
                && self.request.max_output.is_some()
                && rejects_output_limit(status.as_u16(), &text)
            {
                // A service with a lower output limit rejects the ceiling: use its default.
                self.drop_limit = true;
                continue;
            }
            if self.adapt(status.as_u16(), &text) {
                continue;
            }
            return Err(LlmError::from_http(
                status.as_u16(),
                retry_after.as_deref(),
                &body,
            ));
        }
    }

    async fn next(&mut self) -> Option<Result<StreamEvent, LlmError>> {
        if self.finished {
            return None;
        }
        loop {
            if self.inner.is_none() {
                if let Err(e) = self.open().await {
                    return Some(Err(self.failed(e)));
                }
            }
            let deadline = self.deadline();
            let inner = self.inner.as_mut()?;
            let item = match guard(&self.cancel, deadline, inner.next()).await {
                Ok(item) => item,
                Err(e) => return Some(Err(self.failed(e))),
            };
            match item {
                Some(Ok(event)) => {
                    let now = Instant::now();
                    let elapsed = now - self.started_at;
                    if is_progress(&event) {
                        if self.last_progress.is_none() {
                            self.timing.update(|t| t.first_token = Some(elapsed));
                        }
                        self.last_progress = Some(now);
                    }
                    self.output = true;
                    if matches!(event, StreamEvent::Done { .. }) {
                        self.finished = true;
                        self.inner = None;
                        self.timing.update(|t| t.total = Some(elapsed));
                    }
                    return Some(Ok(event));
                }
                Some(Err(e)) => {
                    self.inner = None;
                    if let Err(e) = self.wait_to_retry(e).await {
                        return Some(Err(self.failed(e)));
                    }
                }
                None => {
                    let e = LlmError::network("the stream ended without a result");
                    return Some(Err(self.failed(e)));
                }
            }
        }
    }

    /// The request is over with an error: record it and hide the key.
    fn failed(&mut self, mut error: LlmError) -> LlmError {
        self.finished = true;
        self.inner = None;
        let elapsed = self.started_at.elapsed();
        self.timing.update(|t| t.total = Some(elapsed));
        error.message = self.key.scrub(&error.message);
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_follow_the_app_rules() {
        let ok = |base: &str| chat_url(base).unwrap().to_string();
        assert_eq!(ok(""), "https://api.deepseek.com/chat/completions");
        assert_eq!(
            ok("https://api.deepseek.com/"),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(
            ok("https://api.deepseek.com/v1"),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            ok("https://open.bigmodel.cn/api/paas/v4/"),
            "https://open.bigmodel.cn/api/paas/v4/chat/completions"
        );
        assert_eq!(
            ok("https://llm.example.com/v1/chat/completions"),
            "https://llm.example.com/v1/chat/completions",
            "a full chat address is used as is"
        );
        for base in [
            "https://opencode.ai/inference/go",
            "https://opencode.ai/inference/go/openai/v1/",
            "https://opencode.ai/inference/go/openai/v1/chat/completions",
            "https://opencode.ai/inference/go/v1",
            "https://opencode.ai/zen/go/v1/chat/completions",
        ] {
            assert_eq!(
                ok(base),
                "https://opencode.ai/inference/go/openai/v1/chat/completions"
            );
        }
        assert_eq!(
            ok("http://localhost:5432/v1"),
            "http://localhost:5432/v1/chat/completions"
        );
        assert_eq!(
            ok("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080/chat/completions"
        );
        assert_eq!(
            ok("http://[::1]:8080/v1"),
            "http://[::1]:8080/v1/chat/completions"
        );

        assert_eq!(
            chat_url("http://llm.example.com/v1"),
            Err(ConfigError::NeedsHttps)
        );
        assert_eq!(
            chat_url("http://192.168.1.2/v1"),
            Err(ConfigError::NeedsHttps)
        );
        assert_eq!(chat_url("ftp://localhost/v1"), Err(ConfigError::NeedsHttps));
        assert_eq!(chat_url("not a url"), Err(ConfigError::InvalidUrl));
        for extra in [
            "https://user:pass@llm.example.com/v1",
            "https://user@llm.example.com/v1",
            "https://llm.example.com/v1?key=x",
            "https://llm.example.com/v1#top",
        ] {
            assert_eq!(chat_url(extra), Err(ConfigError::UrlExtras), "{extra}");
        }
    }

    #[test]
    fn official_address_needs_a_key() {
        assert!(is_official(&chat_url("").unwrap()));
        assert!(is_official(
            &chat_url("https://api.deepseek.com/v1").unwrap()
        ));
        assert!(!is_official(&chat_url("https://llm.example.com").unwrap()));
        let missing = ByokProvider::new(ByokConfig::new("", "", Wire::default()));
        assert_eq!(missing.unwrap_err(), ConfigError::MissingKey);
        let local = ByokProvider::new(ByokConfig::new(
            "http://localhost:1/v1",
            "",
            Wire::default(),
        ));
        assert!(local.is_ok(), "a local service may need no key");
    }

    #[test]
    fn the_key_never_shows() {
        let config = ByokConfig::new(
            "https://llm.example.com",
            "fake-key-for-tests",
            Wire::default(),
        );
        let provider = ByokProvider::new(config).unwrap();
        let shown = format!("{provider:?}");
        assert!(!shown.contains("fake-key-for-tests"), "{shown}");
        assert!(shown.contains("ApiKey(***)"));
        assert_eq!(format!("{:?}", ApiKey::default()), "ApiKey(none)");
        assert_eq!(
            ApiKey::new("abc").scrub("got abc and abc"),
            "got *** and ***"
        );
    }
}
