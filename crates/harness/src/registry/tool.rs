//! What a tool is (harness.md §6.1): its spec, the context it runs in, and its result.
//! Running one goes through the [`Executor`](super::executor::Executor), which checks
//! arguments and permission, applies the time limit, cancellation and truncation.

use crate::agent::events::{Card, ToolFailure, TurnEvent};
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The default for [`ToolSpec::result_limit`], in characters.
pub const DEFAULT_RESULT_LIMIT: usize = 4000;

/// What a tool may do, which decides how the executor treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Only reads: runs straight away.
    Read,
    /// Changes the student's data: runs, shows a card, and can be undone if the tool
    /// supports it.
    Write,
    /// Reaches outside the app: runs only if the caller allowed it (a setting the
    /// student turned on and confirmed).
    External,
}

/// A tool's description, for the model and for the executor.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    /// Unique, lower case with underscores.
    pub name: &'static str,
    /// For the model: what it does, when to use it and when not to.
    pub description: &'static str,
    /// JSON Schema (draft 2020-12) of the arguments, an object.
    pub parameters: Value,
    pub permission: Permission,
    pub timeout: Duration,
    /// Whether a write can be undone ([`Tool::undo`]).
    pub undo: bool,
    /// Most characters of [`ToolResult::content`] the model gets. Longer results are
    /// saved whole and the model gets the start plus the saved result's id.
    pub result_limit: usize,
}

impl ToolSpec {
    /// A spec with the defaults: 10 s, no undo, [`DEFAULT_RESULT_LIMIT`].
    pub fn new(
        name: &'static str,
        description: &'static str,
        parameters: Value,
        permission: Permission,
    ) -> ToolSpec {
        ToolSpec {
            name,
            description,
            parameters,
            permission,
            timeout: Duration::from_secs(10),
            undo: false,
            result_limit: DEFAULT_RESULT_LIMIT,
        }
    }
}

/// Why a tool call did not succeed. The model gets it as the tool's result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum ToolError {
    /// The arguments are not JSON or do not match the schema. The tool did not run.
    InvalidArgs(String),
    BadPages(&'static str),
    TooManyPages {
        max: u32,
    },
    PageOutOfRange {
        page: u32,
        total: u32,
    },
    FileMissing,
    /// No such tool, or what it looked for does not exist.
    NotFound(String),
    /// Not allowed (an external tool the student has not turned on).
    Denied(String),
    Timeout(String),
    /// The turn was cancelled while the tool ran.
    Cancelled(String),
    Failed(String),
}

impl ToolError {
    pub fn message(&self) -> Cow<'_, str> {
        match self {
            ToolError::InvalidArgs(m)
            | ToolError::NotFound(m)
            | ToolError::Denied(m)
            | ToolError::Timeout(m)
            | ToolError::Cancelled(m)
            | ToolError::Failed(m) => m.as_str().into(),
            Self::BadPages(m) => (*m).into(),
            Self::TooManyPages { max } => format!("每次最多 {max} 页，请分批读取").into(),
            Self::FileMissing => "找不到这个附件，请重新添加。".into(),
            Self::PageOutOfRange { page, total } => {
                format!("这份 PDF 共 {total} 页，没有第 {page} 页。").into()
            }
        }
    }

    /// Only this allowlist crosses the turn event boundary. Never quote a backend error.
    pub(crate) fn for_display(&self) -> Box<ToolFailure> {
        let mut params = json!({});
        let (code, message) = match self {
            Self::PageOutOfRange { page, total } => {
                params = json!({"page": page, "total": total});
                (
                    "page_out_of_range",
                    format!("这份讲义只有 {total} 页，没有第 {page} 页。"),
                )
            }
            Self::TooManyPages { max } => {
                params = json!({"max": max});
                (
                    "too_many_pages",
                    format!("一次最多读取 {max} 页，请分批读取。"),
                )
            }
            Self::BadPages(_) => ("bad_pages", "页码格式不正确，请从第 1 页开始填写。".into()),
            Self::FileMissing => ("file_missing", "找不到这个附件，请重新添加。".into()),
            Self::Timeout(_) => ("timeout", "操作超时，请重试。".into()),
            Self::Cancelled(_) => ("cancelled", "本轮已取消。".into()),
            Self::Denied(_) => ("denied", "本轮无法使用这个工具。".into()),
            _ => ("failed", "工具未能完成，请稍后重试。".into()),
        };
        Box::new(ToolFailure {
            code,
            params,
            message,
        })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::InvalidArgs(_) | Self::BadPages(_) | Self::TooManyPages { .. } => "invalid_args",
            Self::FileMissing | Self::PageOutOfRange { .. } | Self::NotFound(_) => "not_found",
            ToolError::Denied(_) => "denied",
            ToolError::Timeout(_) => "timeout",
            ToolError::Cancelled(_) => "cancelled",
            ToolError::Failed(_) => "failed",
        }
    }
}

/// A local confirmation shown and spoken after a successful call.
/// Kept out of the tool response sent to the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolReceipt {
    pub text: String,
    /// The receipt answers the entire request. Only honored for a sole,
    /// explicitly requested first tool.
    pub complete: bool,
}

/// What a tool call produced.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolResult {
    /// For the model. The executor truncates it to the spec's `result_limit`.
    pub content: String,
    /// Images follow the entire tool response group in a user message.
    pub images: Vec<String>,
    /// For the student, beside the answer.
    pub card: Option<Card>,
    pub receipt: Option<ToolReceipt>,
    /// Pass to [`Executor::undo`](super::executor::Executor::undo) to reverse a write.
    pub undo_token: Option<String>,
    pub error: Option<ToolError>,
}

impl ToolResult {
    pub fn ok(content: impl Into<String>) -> ToolResult {
        ToolResult {
            content: content.into(),
            ..ToolResult::default()
        }
    }

    pub fn error(error: ToolError) -> ToolResult {
        // Private diagnostics also stay out of the next model request.
        let message = match &error {
            ToolError::Failed(_) => Cow::Borrowed("工具未能完成，请稍后重试。"),
            _ => error.message(),
        };
        ToolResult {
            content: format!("工具出错（{}）：{message}", error.kind()),
            error: Some(error),
            ..ToolResult::default()
        }
    }

    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}

/// Keeps results too long for the model, so it can ask for them by id later
/// (`read_turns`). The app stores them as attachments; tests use [`MemoryResults`].
#[async_trait]
pub trait ResultStore: Send + Sync {
    /// Saves `content` and returns its id.
    async fn save(&self, call: &CallInfo, content: &str) -> anyhow::Result<String>;
    async fn load(&self, id: &str) -> anyhow::Result<Option<String>>;
}

/// Which call a saved result came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallInfo {
    pub conversation_id: String,
    pub turn_id: String,
    pub call_id: String,
    pub tool: String,
}

/// A [`ResultStore`] in memory.
#[derive(Default)]
pub struct MemoryResults {
    saved: Mutex<HashMap<String, String>>,
}

#[async_trait]
impl ResultStore for MemoryResults {
    async fn save(&self, call: &CallInfo, content: &str) -> anyhow::Result<String> {
        let id = format!("result-{}", call.call_id);
        self.saved
            .lock()
            .map_err(|_| anyhow::anyhow!("result store poisoned"))?
            .insert(id.clone(), content.to_owned());
        Ok(id)
    }

    async fn load(&self, id: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .saved
            .lock()
            .map_err(|_| anyhow::anyhow!("result store poisoned"))?
            .get(id)
            .cloned())
    }
}

/// Sends a turn event (the agent loop connects it to the turn's event bus).
pub type Emit = Arc<dyn Fn(TurnEvent) + Send + Sync>;

/// What a tool may use while it runs. In 0.3.0: the ids, events, the cancel signal and
/// the result store. Handles for the store, memory, learning and the scene come with
/// their modules; tools never get a database connection.
#[derive(Clone)]
pub struct ToolContext {
    pub conversation_id: String,
    pub turn_id: String,
    /// This call's id, from the model.
    pub call_id: String,
    emit: Emit,
    pub cancel: CancellationToken,
    pub results: Arc<dyn ResultStore>,
}

impl ToolContext {
    pub fn new(
        conversation_id: impl Into<String>,
        turn_id: impl Into<String>,
        emit: Emit,
        cancel: CancellationToken,
        results: Arc<dyn ResultStore>,
    ) -> ToolContext {
        ToolContext {
            conversation_id: conversation_id.into(),
            turn_id: turn_id.into(),
            call_id: String::new(),
            emit,
            cancel,
            results,
        }
    }

    /// The same context for one call.
    pub fn for_call(&self, call_id: &str) -> ToolContext {
        ToolContext {
            call_id: call_id.to_owned(),
            ..self.clone()
        }
    }

    pub fn emit(&self, event: TurnEvent) {
        (self.emit)(event);
    }

    pub(crate) fn call_info(&self, tool: &str) -> CallInfo {
        CallInfo {
            conversation_id: self.conversation_id.clone(),
            turn_id: self.turn_id.clone(),
            call_id: self.call_id.clone(),
            tool: tool.to_owned(),
        }
    }
}

/// A tool. `dyn Tool` uses `async-trait` (already a dependency, and what H-04's
/// provider trait uses) so tools can be stored as `Arc<dyn Tool>`.
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> &ToolSpec;
    /// Runs the tool. `args` already matches the spec's schema.
    async fn call(&self, ctx: &ToolContext, args: Value) -> ToolResult;
    /// Reverses a write, given the result's `undo_token`.
    async fn undo(&self, _ctx: &ToolContext, _token: &str) -> anyhow::Result<()> {
        Ok(())
    }
}
