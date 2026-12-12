//! In-memory developer traces. A recording session is dropped on disable; a
//! recorder held by an older turn cannot write into a newly enabled session.
#[cfg(debug_assertions)]
pub mod demo;
mod image;
use super::{
    context::Ledger,
    events::{Envelope, EventSink, TurnEvent, TurnStatus},
};
use crate::llm::{Catalog, ChatRequest, Content, EventStream, LlmError, Message, Part, Provider};
use async_trait::async_trait;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex, Weak},
};
use tokio_util::sync::CancellationToken;

const LIMIT: usize = 50;
type Session = Mutex<VecDeque<TurnRecord>>;

#[derive(Clone, Serialize)]
pub struct TurnRecord {
    pub turn_id: String,
    pub conversation_id: String,
    pub capability: String,
    pub model: String,
    pub status: Option<TurnStatus>,
    pub first_ms: Option<u64>,
    pub total_ms: Option<u64>,
    pub ledgers: Vec<Value>,
    /// One list of actually sent messages per model call, including tool follow-ups.
    pub requests: Vec<Vec<Value>>,
    pub tools: Vec<Value>,
    pub compactions: Vec<Value>,
    pub usage: Option<Value>,
    pub errors: Vec<Value>,
}

#[derive(Default)]
pub struct DevLog(Mutex<Option<Arc<Session>>>);
impl DevLog {
    pub fn set_enabled(&self, enabled: bool) {
        let mut session = self.0.lock().unwrap();
        if enabled {
            session.get_or_insert_with(Default::default);
        } else {
            *session = None;
        }
    }

    /// Pass the caller's configured service keys to redact even unlabelled echoes.
    /// Keys belong only to this short-lived sink and never to the retained records.
    pub fn recorder(&self, keys: &[&str]) -> Option<Recorder> {
        self.0.lock().unwrap().as_ref().map(|s| {
            let mut secrets: Vec<_> = keys
                .iter()
                .filter(|k| !k.is_empty())
                .map(|k| k.to_string())
                .collect();
            secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
            Recorder {
                session: Arc::downgrade(s),
                secrets,
                on_finished: None,
            }
        })
    }
    pub fn record(&self, id: &str) -> Option<TurnRecord> {
        let session = self.0.lock().unwrap();
        let records = session.as_ref()?.lock().unwrap();
        records.iter().find(|r| r.turn_id == id).cloned()
    }

    pub fn records(&self) -> Vec<TurnRecord> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.lock().unwrap().iter().rev().cloned().collect())
            .unwrap_or_default()
    }
}

pub struct Recorder {
    session: Weak<Session>,
    secrets: Vec<String>,
    on_finished: Option<Box<dyn Fn() + Send + Sync>>,
}
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?ix)\b(?:bearer\s+[^\s"',;}]+|sk-[a-z0-9_-]+|(?:api[_-]?key|key|access[_-]?token|token|authorization|secret)["']?\s*[:=]\s*["']?(?:bearer\s+)?[^\s"',;}]+)"#
).unwrap()
});

impl Recorder {
    pub fn on_finished(mut self, notify: impl Fn() + Send + Sync + 'static) -> Self {
        self.on_finished = Some(Box::new(notify));
        self
    }
    fn clean(&self, value: &str) -> String {
        let mut clean = value.to_owned();
        for secret in &self.secrets {
            clean = clean.replace(secret, "[redacted]");
        }
        CREDENTIAL.replace_all(&clean, "[redacted]").into_owned()
    }
    fn clean_value(&self, value: &mut Value) {
        match value {
            Value::String(s) => *s = self.clean(s),
            Value::Array(a) => a.iter_mut().for_each(|v| self.clean_value(v)),
            Value::Object(o) => {
                for (key, mut value) in std::mem::take(o) {
                    if matches!(
                        key.to_ascii_lowercase().replace(['-', '_'], "").as_str(),
                        "apikey" | "key" | "authorization" | "accesstoken" | "token" | "secret"
                    ) {
                        value = json!("[redacted]");
                    } else {
                        self.clean_value(&mut value);
                    }
                    o.insert(self.clean(&key), value);
                }
            }
            _ => {}
        }
    }
    fn update(&self, id: &str, action: impl FnOnce(&mut TurnRecord)) {
        if let Some(session) = self.session.upgrade() {
            let id = self.clean(id);
            let mut records = session.lock().unwrap();
            if let Some(record) = records.iter_mut().find(|r| r.turn_id == id) {
                action(record);
            }
        }
    }
    pub fn compaction(&self, turn: &str, to_seq: u64, failure: Option<&'static str>) {
        self.update(turn, |r| {
            r.compactions.push(json!({
                "from_seq":1, "to_seq":to_seq, "failed":failure.is_some(), "reason":failure,
            }));
            if let Some(reason) = failure {
                r.errors
                    .push(json!({"message":format!("自动整理失败 ({reason})")}));
            }
        });
        self.refresh();
    }
    pub fn background_usage(&self, turn: &str, kind: &'static str, u: crate::llm::Usage) {
        self.update(turn, |r| {
            let total = r.usage.get_or_insert_with(|| json!({}));
            for (key, n) in [
                ("input", u.input_tokens),
                ("cached", u.cached_tokens),
                ("output", u.output_tokens),
            ] {
                total[key] = json!(total[key].as_u64().unwrap_or_default() + u64::from(n));
            }
            let entries = total
                .as_object_mut()
                .unwrap()
                .entry("background")
                .or_insert_with(|| json!([]));
            entries
                .as_array_mut()
                .unwrap()
                .push(json!({"kind":kind, "usage":u}));
        });
        self.refresh();
    }
    fn refresh(&self) {
        if self.session.strong_count() > 0 {
            if let Some(notify) = &self.on_finished {
                notify();
            }
        }
    }
    pub fn ledger(&self, turn: &str, ledger: &Ledger) {
        self.update(turn, |r| {
            let mut value = serde_json::to_value(ledger).expect("ledger serializes");
            self.clean_value(&mut value);
            r.ledgers.push(value);
        })
    }
    pub fn provider<'a>(&'a self, turn: &'a str, provider: &'a dyn Provider) -> impl Provider + 'a {
        RecordingProvider {
            recorder: self,
            turn,
            provider,
        }
    }
    fn message(&self, m: &Message) -> Value {
        let mut value = if let Message::User(Content::Parts(parts)) = m {
            let parts: Vec<_> = parts.iter().map(|part| match part {
                Part::Text(t) => json!({"type":"text","text":t}),
                Part::Image(url) => {
                    let preview: String = url.chars().take(44.min(url.len().saturating_sub(1))).collect();
                    json!({"type":"image_url","dimensions":image::dimensions(url),"preview":preview})
                }
            }).collect();
            json!({"role":"user","content":parts})
        } else {
            m.to_json()
        };
        self.clean_value(&mut value);
        value
    }
}

impl EventSink for Recorder {
    fn send(&self, e: &Envelope) {
        if let TurnEvent::Started { capability, model } = &e.event {
            if let Some(session) = self.session.upgrade() {
                let mut records = session.lock().unwrap();
                if records.len() == LIMIT {
                    records.pop_front();
                }
                records.push_back(TurnRecord {
                    turn_id: self.clean(&e.turn_id),
                    conversation_id: self.clean(&e.conversation_id),
                    capability: self.clean(capability),
                    model: self.clean(model),
                    status: None,
                    first_ms: None,
                    total_ms: None,
                    ledgers: vec![],
                    requests: vec![],
                    tools: vec![],
                    compactions: vec![],
                    usage: None,
                    errors: vec![],
                });
            }
            return;
        }
        self.update(&e.turn_id, |r| match &e.event {
            TurnEvent::Text { delta } if !delta.is_empty() => {
                r.first_ms.get_or_insert(e.at_ms);
            }
            TurnEvent::Finished { status } => {
                r.status = Some(*status);
                r.total_ms = Some(e.at_ms);
            }
            TurnEvent::ToolStarted { .. }
            | TurnEvent::ToolFinished { .. }
            | TurnEvent::Compacted { .. }
            | TurnEvent::OmissionFinished { .. }
            | TurnEvent::Usage { .. }
            | TurnEvent::Error { .. } => {
                let mut value = serde_json::to_value(&e.event).expect("event serializes");
                self.clean_value(&mut value);
                value["at_ms"] = json!(e.at_ms);
                match e.event {
                    TurnEvent::Compacted { .. } | TurnEvent::OmissionFinished { .. } => {
                        r.compactions.push(value)
                    }
                    TurnEvent::Usage { .. } => r.usage = Some(value),
                    TurnEvent::Error { .. } => r.errors.push(value),
                    _ => r.tools.push(value),
                }
            }
            _ => {}
        });
        if e.event.is_finished() {
            self.refresh();
        }
    }
}

struct RecordingProvider<'a> {
    recorder: &'a Recorder,
    turn: &'a str,
    provider: &'a dyn Provider,
}
#[async_trait]
impl Provider for RecordingProvider<'_> {
    fn id(&self) -> &str {
        self.provider.id()
    }
    async fn catalog(&self) -> Result<Catalog, LlmError> {
        self.provider.catalog().await
    }
    async fn chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError> {
        self.recorder.update(self.turn, |r| {
            r.requests.push(
                request
                    .messages
                    .iter()
                    .map(|m| self.recorder.message(m))
                    .collect(),
            )
        });
        self.provider.chat(request, cancel).await
    }
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, LlmError> {
        self.provider.embed(texts).await
    }
}
