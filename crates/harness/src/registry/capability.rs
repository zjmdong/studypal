//! A capability declares what a turn needs. The app supplies its selected model and services.
use crate::agent::{context::ANSWER_TOKENS, r#loop::Budget};
use crate::llm::{catalog::ModelNeed, LlmError, Purpose};
use crate::runtime::turn::TurnSteps;
use async_trait::async_trait;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Live,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    Button(&'static str, &'static str),
    Command(&'static str),
    Default(Kind),
}

pub enum Prompt {
    /// The caller combines the student's current style and output instructions.
    Caller,
    Fixed(&'static str),
}

pub enum OutputMode {
    Sentences,
    Text,
    /// Validate the completed JSON object against the module's precompiled schema.
    Json(Arc<jsonschema::Validator>),
}

pub struct ContextRecipe {
    pub max_context: u32,
}

impl Default for ContextRecipe {
    fn default() -> Self {
        Self {
            max_context: crate::agent::context::CONVERSATION_LIMIT,
        }
    }
}

#[derive(Clone, Copy)]
pub struct TurnBudget {
    pub tools: Budget,
    pub output_tokens: u32,
}

impl Default for TurnBudget {
    fn default() -> Self {
        Self {
            tools: Budget::default(),
            output_tokens: ANSWER_TOKENS,
        }
    }
}

#[async_trait]
pub trait Pipeline: Send + Sync {
    /// Steps share the turn, cancellation signal, message history and usage.
    async fn run(&self, steps: &mut TurnSteps<'_>, question: &str) -> Result<(), LlmError>;
}

pub enum RunMode {
    Loop,
    Pipeline(Box<dyn Pipeline>),
}

pub struct CapabilityManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub entries: &'static [Entry],
    pub prompt: Prompt,
    pub tools: &'static [&'static str],
    pub recipe: ContextRecipe,
    pub model: ModelNeed,
    pub purpose: Purpose,
    pub budget: TurnBudget,
    pub output: OutputMode,
    pub speak: bool,
    pub run: RunMode,
}

/// The same tutor capability serves the text and live entry points. Other
/// capabilities keep their own purpose (for example Practice) in either view.
impl CapabilityManifest {
    pub fn purpose_for(&self, kind: Kind) -> Purpose {
        match self.purpose {
            Purpose::Live | Purpose::Chat => match kind {
                Kind::Live => Purpose::Live,
                Kind::Text => Purpose::Chat,
            },
            purpose => purpose,
        }
    }
}
