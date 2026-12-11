use std::sync::Arc;
use studypal_harness::{
    agent::events::EventBus,
    channels::scene::Scene,
    llm::{
        catalog::{ModelNeed, Selection},
        tokens::TokenEstimator,
        Provider, Purpose,
    },
    registry::{capability::*, executor::Executor, tool::MemoryResults},
    runtime::turn::*,
};

pub const ANSWER: &str = r#"{"sentences":[{"display":"First.","speech":"First."},{"display":"Second.","speech":"Second."}]}"#;

pub fn capability() -> CapabilityManifest {
    CapabilityManifest {
        id: "example",
        name: "Example",
        entries: &[Entry::Default(Kind::Text)],
        prompt: Prompt::Caller,
        tools: &[],
        recipe: ContextRecipe::default(),
        model: ModelNeed::default(),
        purpose: Purpose::Chat,
        budget: TurnBudget::default(),
        output: OutputMode::Sentences,
        speak: true,
        run: RunMode::Loop,
    }
}

pub fn runner<'a>(
    provider: &'a dyn Provider,
    selection: &'a Selection,
    executor: &'a Executor,
    bus: &'a EventBus,
    estimator: &'a TokenEstimator,
) -> TurnRunner<'a> {
    TurnRunner {
        provider,
        selection,
        executor,
        bus,
        estimator,
        results: Arc::new(MemoryResults::default()),
        speech: None,
    }
}

pub fn input(scene: &Scene) -> TurnInput<'_> {
    TurnInput {
        conversation_id: "c",
        kind: Kind::Text,
        system: "Caller prompt",
        history: &[],
        scene,
        question: "A question",
    }
}
