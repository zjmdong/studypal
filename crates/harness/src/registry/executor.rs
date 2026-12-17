//! Runs tool calls the same way for every tool (harness.md §6.1): look up the tool →
//! check the arguments → check permission → run with a time limit and the cancel
//! signal → truncate the result. Nothing here panics or returns early with an error: every
//! problem becomes a [`ToolResult`] with an error, for the model to read.

use super::schema::{tool_schema, ArgsValidator, SpecError};
use super::tool::{Permission, Tool, ToolContext, ToolError, ToolResult};
use crate::agent::events::TurnEvent;
use crate::llm::types::{ToolCall, ToolSchema};
use futures_util::FutureExt;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use tokio::time::{sleep_until, Instant};

/// A tool that cannot be registered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("工具 {0} 重复注册")]
    Duplicate(String),
    #[error(transparent)]
    Spec(#[from] SpecError),
}

struct Entry<'a> {
    tool: Arc<dyn Tool + 'a>,
    validator: ArgsValidator,
}

/// An executor for tools that own all their dependencies.
pub type Executor = ScopedExecutor<'static>;

/// Tools for one turn can borrow its provider.
#[derive(Default)]
pub struct ScopedExecutor<'a> {
    tools: BTreeMap<&'static str, Entry<'a>>,
    external_allowed: HashSet<String>,
    pub(crate) first: Option<&'static str>,
    pub(crate) first_while_thinking: bool,
}

impl<'a> ScopedExecutor<'a> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Request a specific first tool for an unambiguous user command. The
    /// runner still checks model support and the capability's allowed tools.
    pub fn require_first(&mut self, name: &'static str) {
        self.first = Some(name);
    }

    /// The same while the model thinks, for services that accept it.
    pub fn require_first_always(&mut self, name: &'static str) {
        self.first = Some(name);
        self.first_while_thinking = true;
    }

    /// Adds a tool, checking its spec. Fails on a duplicate name or a bad spec.
    pub fn register(&mut self, tool: Arc<dyn Tool + 'a>) -> Result<(), RegisterError> {
        let spec = tool.spec();
        if self.tools.contains_key(spec.name) {
            return Err(RegisterError::Duplicate(spec.name.to_owned()));
        }
        let validator = ArgsValidator::new(spec)?;
        self.tools.insert(spec.name, Entry { tool, validator });
        Ok(())
    }

    /// Lets an [`External`](Permission::External) tool run: the student turned it on and
    /// confirmed.
    pub fn allow_external(&mut self, name: &str) {
        self.external_allowed.insert(name.to_owned());
    }

    pub fn forbid_external(&mut self, name: &str) {
        self.external_allowed.remove(name);
    }

    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }

    pub fn spec(&self, name: &str) -> Option<&super::tool::ToolSpec> {
        self.tools.get(name).map(|entry| entry.tool.spec())
    }

    /// Registered tool names, sorted.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.tools.keys().copied()
    }

    /// The definitions of these tools for a model request, in the given order. Unknown
    /// names are skipped.
    pub fn schemas(&self, names: &[&str]) -> Vec<ToolSchema> {
        names
            .iter()
            .filter_map(|n| self.tools.get(n))
            .map(|e| tool_schema(e.tool.spec()))
            .collect()
    }

    /// Runs one call from the model, reporting `ToolStarted` and `ToolFinished`.
    pub async fn run(&self, ctx: &ToolContext, call: &ToolCall) -> ToolResult {
        self.run_for_turn(ctx, call, true, None).await
    }

    /// One pair of events per call, including those rejected before a tool can run.
    /// The turn budget covers persistence as well as the tool's own time limit.
    pub(crate) async fn run_for_turn(
        &self,
        ctx: &ToolContext,
        call: &ToolCall,
        offered: bool,
        deadline: Option<Instant>,
    ) -> ToolResult {
        let mut child = ctx.for_call(&call.id);
        child.cancel = ctx.cancel.child_token();
        let call_id = safe_identifier(&call.id).unwrap_or("unknown").to_owned();
        child.emit(TurnEvent::ToolStarted {
            call_id: call_id.clone(),
            name: safe_identifier(&call.name).unwrap_or("unknown").to_owned(),
            args_preview: arguments_for_display(call),
        });
        let cancelled = || ToolResult::error(ToolError::Cancelled("本轮已取消".into()));
        let timed_out = || ToolResult::error(ToolError::Timeout("工具轮时间已用完".into()));
        let result = if !offered {
            ToolResult::error(ToolError::Denied("本轮未开放此工具".into()))
        } else if child.cancel.is_cancelled() {
            cancelled()
        } else if deadline.is_some_and(|end| Instant::now() >= end) {
            timed_out()
        } else {
            let budget = async {
                match deadline {
                    Some(end) => sleep_until(end).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                _ = child.cancel.cancelled() => cancelled(),
                _ = budget => {
                    child.cancel.cancel();
                    timed_out()
                }
                result = self.run_and_truncate(&child, call) => {
                    if child.cancel.is_cancelled() { cancelled() } else { result }
                }
            }
        };
        let error = result.error.as_ref().map(ToolError::for_display);
        let summary = error
            .as_ref()
            .map_or_else(|| "已完成".to_owned(), |failure| failure.message.clone());
        child.emit(TurnEvent::ToolFinished {
            call_id,
            ok: result.is_ok(),
            summary,
            card: result.card.clone().filter(|_| result.is_ok()),
            error,
        });
        result
    }

    async fn run_and_truncate(&self, ctx: &ToolContext, call: &ToolCall) -> ToolResult {
        let mut result = self.execute(ctx, call).await;
        if let Some(entry) = self.tools.get(call.name.as_str()) {
            truncate(ctx, &call.name, entry.tool.spec().result_limit, &mut result).await;
        }
        result
    }

    async fn execute(&self, ctx: &ToolContext, call: &ToolCall) -> ToolResult {
        let Some(entry) = self.tools.get(call.name.as_str()) else {
            return ToolResult::error(ToolError::NotFound(format!(
                "没有名为 {} 的工具",
                call.name
            )));
        };
        let spec = entry.tool.spec();
        let args = match entry.validator.parse(&call.arguments) {
            Ok(args) => args,
            Err(message) => {
                if spec.name == crate::pdf::NAME {
                    let value = serde_json::from_str::<Value>(&call.arguments).unwrap_or_default();
                    if !value["pages"].is_string() {
                        return ToolResult::error(ToolError::BadPages("页码格式无效"));
                    }
                }
                return ToolResult::error(ToolError::InvalidArgs(message));
            }
        };
        if spec.permission == Permission::External && !self.external_allowed.contains(spec.name) {
            return ToolResult::error(ToolError::Denied(format!(
                "{} 需要访问外部服务，学生还没有在设置里开启",
                spec.name
            )));
        }
        if ctx.cancel.is_cancelled() {
            return ToolResult::error(ToolError::Cancelled("本轮已取消".into()));
        }
        let running = AssertUnwindSafe(entry.tool.call(ctx, args)).catch_unwind();
        let mut result = tokio::select! {
            biased;
            _ = ctx.cancel.cancelled() => {
                return ToolResult::error(ToolError::Cancelled("本轮已取消".into()));
            }
            outcome = tokio::time::timeout(spec.timeout, running) => match outcome {
                Err(_) => {
                    return ToolResult::error(ToolError::Timeout(format!(
                        "{} 超过 {} 秒没有完成",
                        spec.name,
                        spec.timeout.as_secs_f32()
                    )))
                }
                Ok(Err(_panic)) => {
                    return ToolResult::error(ToolError::Failed(format!("{} 内部出错", spec.name)))
                }
                Ok(Ok(result)) => result,
            },
        };
        if let Some(error) = result.error.take() {
            // Keep the tool's own wording, in the same shape as other errors.
            let card = result.card.take();
            return ToolResult {
                card,
                ..ToolResult::error(error)
            };
        }
        if !(spec.undo && spec.permission == Permission::Write) {
            result.undo_token = None;
        }
        result
    }

    /// Reverses a write by its undo token.
    pub async fn undo(&self, ctx: &ToolContext, tool: &str, token: &str) -> Result<(), ToolError> {
        let Some(entry) = self.tools.get(tool) else {
            return Err(ToolError::NotFound(format!("没有名为 {tool} 的工具")));
        };
        let spec = entry.tool.spec();
        if !(spec.undo && spec.permission == Permission::Write) {
            return Err(ToolError::Denied(format!("{tool} 不支持撤销")));
        }
        let undoing = AssertUnwindSafe(entry.tool.undo(ctx, token)).catch_unwind();
        match tokio::time::timeout(spec.timeout, undoing).await {
            Err(_) => Err(ToolError::Timeout(format!("撤销 {tool} 超时"))),
            Ok(Err(_panic)) => Err(ToolError::Failed(format!("撤销 {tool} 时内部出错"))),
            Ok(Ok(Err(e))) => Err(ToolError::Failed(format!("撤销 {tool} 失败：{e:#}"))),
            Ok(Ok(Ok(()))) => Ok(()),
        }
    }
}

fn sensitive(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    text.chars().any(char::is_control)
        || text.contains(['\\', '/', ':', '.', '@'])
        || [
            "sk-", "bearer", "api_key", "api-key", "apikey", "token=", "ghp_",
        ]
        .iter()
        .any(|pattern| lower.contains(pattern))
}

fn safe_identifier(text: &str) -> Option<&str> {
    (!text.is_empty()
        && text.len() <= 128
        && !sensitive(text)
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(text)
}

/// Re-encode selected fields so truncation never produces invalid JSON. The desktop
/// maps attachment_id to the conversation's file name before displaying the preview.
fn arguments_for_display(call: &ToolCall) -> String {
    let mut safe = json!({});
    if !matches!(
        call.name.as_str(),
        "read_pdf" | "search_memory" | "read_turns"
    ) {
        return safe.to_string();
    }
    let Ok(args) = serde_json::from_str::<Value>(&call.arguments) else {
        return safe.to_string();
    };
    if call.name == "read_pdf" {
        if let Some(id) = args["attachment_id"].as_str().and_then(safe_identifier) {
            safe["attachment_id"] = json!(id);
        }
        if let Some(pages) = args["pages"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars().all(|c| c.is_ascii_digit() || ", -".contains(c))
        }) {
            safe["pages"] = json!(pages);
        }
        if let Some(mode @ ("image" | "text")) = args["mode"].as_str() {
            safe["mode"] = json!(mode);
        }
    } else if call.name == "read_turns" {
        if let Some(id) = args["id"].as_str().and_then(safe_identifier) {
            safe["id"] = json!(id);
        } else if let Some(seq) = args["seq"].as_u64() {
            safe["seq"] = json!(seq);
        }
    } else if let Some(query) = args["query"].as_str().filter(|text| !sensitive(text)) {
        safe["query"] = json!(query.trim().chars().take(80).collect::<String>());
    }
    safe.to_string()
}

/// Cuts `result.content` to `limit` characters. The whole text goes to the result store
/// first and the model gets its id at the end, to fetch the rest if it needs it.
async fn truncate(ctx: &ToolContext, tool: &str, limit: usize, result: &mut ToolResult) {
    if result.content.chars().count() <= limit {
        return;
    }
    let notice = match ctx
        .results
        .save(&ctx.call_info(tool), &result.content)
        .await
    {
        Ok(id) => format!("\n…（结果过长，已截断；完整结果编号：{id}）"),
        Err(_) => "\n…（结果过长，已截断）".to_owned(),
    };
    let keep = limit.saturating_sub(notice.chars().count());
    let end = result
        .content
        .char_indices()
        .nth(keep)
        .map_or(result.content.len(), |(at, _)| at);
    result.content.truncate(end);
    result.content.push_str(&notice);
}

#[test]
fn turn_tool_can_borrow_its_spec() {
    use super::tool::ToolSpec;

    struct Borrowed<'a>(&'a ToolSpec);
    #[async_trait::async_trait]
    impl Tool for Borrowed<'_> {
        fn spec(&self) -> &ToolSpec {
            self.0
        }
        async fn call(&self, _: &ToolContext, _: Value) -> ToolResult {
            ToolResult::ok(self.0.name)
        }
    }
    let spec = ToolSpec::new(
        "borrowed",
        "Test",
        json!({"type":"object"}),
        Permission::Read,
    );
    let mut executor = ScopedExecutor::new();
    executor.register(Arc::new(Borrowed(&spec))).unwrap();
    assert!(std::ptr::eq(executor.spec("borrowed").unwrap(), &spec));
}
