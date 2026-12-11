//! Runs tool calls the same way for every tool (harness.md §6.1): look up the tool →
//! check the arguments → check permission → run with a time limit and the cancel
//! signal → truncate the result. Nothing here panics or returns early with an error: every
//! problem becomes a [`ToolResult`] with an error, for the model to read.

use super::schema::{tool_schema, ArgsValidator, SpecError};
use super::tool::{Permission, Tool, ToolContext, ToolError, ToolResult};
use crate::agent::events::TurnEvent;
use crate::llm::types::{ToolCall, ToolSchema};
use futures_util::FutureExt;
use std::collections::{BTreeMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

/// Characters of the arguments shown in `ToolStarted`.
const ARGS_PREVIEW: usize = 200;
/// Characters of the result shown in `ToolFinished`.
const SUMMARY: usize = 80;

/// A tool that cannot be registered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("工具 {0} 重复注册")]
    Duplicate(String),
    #[error(transparent)]
    Spec(#[from] SpecError),
}

struct Entry {
    tool: Arc<dyn Tool>,
    validator: ArgsValidator,
}

/// The registered tools and how to run them.
#[derive(Default)]
pub struct Executor {
    tools: BTreeMap<&'static str, Entry>,
    external_allowed: HashSet<String>,
}

impl Executor {
    pub fn new() -> Executor {
        Executor::default()
    }

    /// Adds a tool, checking its spec. Fails on a duplicate name or a bad spec.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), RegisterError> {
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
        let ctx = ctx.for_call(&call.id);
        ctx.emit(TurnEvent::ToolStarted {
            call_id: call.id.clone(),
            name: call.name.clone(),
            args_preview: preview(&call.arguments, ARGS_PREVIEW),
        });
        let mut result = self.execute(&ctx, call).await;
        if let Some(entry) = self.tools.get(call.name.as_str()) {
            truncate(
                &ctx,
                &call.name,
                entry.tool.spec().result_limit,
                &mut result,
            )
            .await;
        }
        ctx.emit(TurnEvent::ToolFinished {
            call_id: call.id.clone(),
            ok: result.is_ok(),
            summary: preview(&result.content, SUMMARY),
            card: result.card.clone(),
        });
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
            Err(message) => return ToolResult::error(ToolError::InvalidArgs(message)),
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

/// The first `max` characters, with "…" if there were more.
fn preview(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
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
