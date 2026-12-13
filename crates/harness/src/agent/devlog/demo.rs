//! A deterministic, offline turn for the debug desktop panel.
use super::Recorder;
use crate::{
    agent::{
        context::{Context, ExtraBlocks},
        events::{EventBus, TurnStatus},
        r#loop::{append_messages, AgentLoop, Budget, History},
    },
    channels::{output::Sentences, scene::Scene},
    llm::{catalog::*, tokens::TokenEstimator, FinishReason, Message, Purpose},
    registry::{executor::Executor, tool::*},
    testing::{FakeProvider, Script},
};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

struct DemoTool(ToolSpec);
#[async_trait]
impl Tool for DemoTool {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: &ToolContext, _: Value) -> ToolResult {
        ToolResult::ok("3 × 5 = 15")
    }
}
struct NoHistory;
impl History for NoHistory {
    fn record(&mut self, _: &Message) {}
}

pub async fn run(recorder: Arc<Recorder>) -> anyhow::Result<()> {
    let selection = select_for_settings(
        &ChatSettings {
            model: "demo-model".into(),
            ..Default::default()
        },
        Purpose::Chat,
        ModelNeed::default(),
    )?;
    let mut built = Context {
        system: "用一句话解释计算过程。",
        extras: &ExtraBlocks::default(),
        history: &[],
        scene: &Scene::default(),
        question: "每组 3 支铅笔，5 组共有多少支？",
        purpose: Purpose::Chat,
        max_context: 32_000,
    }
    .assemble(&selection, &TokenEstimator::default())?;
    let tool = Arc::new(DemoTool(ToolSpec::new(
        "example_product",
        "计算演示题中的乘积",
        json!({"type":"object"}),
        Permission::Read,
    )));
    let mut executor = Executor::new();
    executor.register(tool.clone())?;
    built.request.tools = executor.schemas(&[tool.spec().name]);
    let fake = FakeProvider::with([Script::call("example","example_product","{}"),
        Script::new().delay(Duration::from_millis(25)).text(r#"{"sentences":[{"display":"3 × 5 = 15，共有 15 支铅笔。","speech":"三乘五等于十五，共有十五支铅笔。"}]}"#)
            .usage(92,16,24).done(FinishReason::Stop)]);
    let bus = EventBus::new(32, vec![recorder.clone()]);
    let turn = bus.start_turn("demo", "tutor-demo", &selection.model.id);
    let id = turn.id().to_owned();
    recorder.ledger(&id, &built.ledger);
    let provider = recorder.provider(&id, &fake);
    let status = AgentLoop {
        accounting: None,
        provider: &provider,
        executor: &executor,
        allowed: &[tool.spec()],
        tool_choices: selection.tool_choices,
        results: Arc::new(MemoryResults::default()),
        reply: &mut || Box::new(Sentences::new(true)),
        history: &mut NoHistory,
        next_request: append_messages,
        budget: Budget::default(),
    }
    .run(built.request, turn, Default::default())
    .await;
    anyhow::ensure!(status == TurnStatus::Completed, "演示回合失败");
    Ok(())
}
