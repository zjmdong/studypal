//! Assemble one tutor request from the seven context blocks (harness.md §7).
use crate::channels::scene::{self, Attachment, Scene, SceneError};
use crate::llm::catalog::Selection;
use crate::llm::tokens::TokenEstimator;
use crate::llm::*;
use serde_json::{json, Value};

pub const CONVERSATION_LIMIT: u32 = 256_000;
pub const ANSWER_TOKENS: u32 = 8192;

pub struct AnsweredTurn {
    pub seq: u64,
    pub replay: Vec<Message>,
    pub page_id: u64,
    pub question: String,
    pub answer: String,
    pub attachments: Vec<Attachment>,
}

impl AnsweredTurn {
    /// Record what was visible when this live question was answered.
    pub fn from_scene(seq: u64, question: String, answer: String, scene: &Scene) -> Self {
        Self {
            seq,
            replay: vec![],
            page_id: scene.page_id,
            question,
            answer,
            attachments: scene.attachments.clone(),
        }
    }
}

/// Optional blocks, empty in 0.3.0. Split profiles into lines and recall into items,
/// most important first, so their tails can be removed within budget.
#[derive(Default)]
pub struct ExtraBlocks {
    pub profile: Vec<Entry>,
    pub recall: Vec<Entry>,
    pub checkpoint: Vec<Entry>,
}

pub struct Entry {
    pub id: String,
    pub text: String,
}

pub struct Context<'a> {
    pub system: &'a str,
    pub extras: &'a ExtraBlocks,
    pub history: &'a [AnsweredTurn],
    pub scene: &'a Scene,
    pub question: &'a str,
    pub purpose: Purpose,
    pub max_context: u32,
}

#[derive(Default, Debug, serde::Serialize)]
pub struct BlockUsage {
    pub tokens: u64,
    pub entries: Vec<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct Ledger {
    /// Stable prefix, profile, recall, checkpoint, recent turns, scene, student input.
    pub blocks: [BlockUsage; 7],
    pub turns: Vec<u64>,
    pub available: u32,
    /// Number of entries removed to fit the shared conversation budget.
    pub trimmed: usize,
}

impl Ledger {
    pub fn total(&self) -> u64 {
        self.blocks
            .iter()
            .map(|b| b.tokens)
            .fold(0, u64::saturating_add)
    }
}

pub struct Assembled {
    pub request: ChatRequest,
    pub wire: Wire,
    pub ledger: Ledger,
}

#[derive(Debug, thiserror::Error)]
pub enum ContextError {
    #[error(transparent)]
    Scene(#[from] SceneError),
    #[error("unexpected scene message shape")]
    SceneMessage,
}

fn parts(value: Value) -> Result<Vec<Part>, ContextError> {
    let Value::Array(parts) = value else {
        return Err(ContextError::SceneMessage);
    };
    parts
        .into_iter()
        .map(|mut p| {
            if let Value::String(text) = p["text"].take() {
                Ok(Part::Text(text))
            } else if let Value::String(url) = p["image_url"]["url"].take() {
                Ok(Part::Image(url))
            } else {
                Err(ContextError::SceneMessage)
            }
        })
        .collect()
}

struct Group {
    id: String,
    seq: Option<u64>,
    messages: Vec<Message>,
    cost: u64,
}

impl Group {
    fn new(id: String, seq: Option<u64>, messages: Vec<Message>, est: &TokenEstimator) -> Self {
        let cost = messages.iter().map(|m| est.message(m)).sum();
        Self {
            id,
            seq,
            messages,
            cost,
        }
    }
}

fn entries(items: &[Entry], est: &TokenEstimator) -> Vec<Group> {
    items
        .iter()
        .map(|e| {
            Group::new(
                e.id.clone(),
                None,
                vec![Message::System(e.text.clone())],
                est,
            )
        })
        .collect()
}

impl Context<'_> {
    pub fn assemble(
        &self,
        selection: &Selection,
        est: &TokenEstimator,
    ) -> Result<Assembled, ContextError> {
        self.assemble_for(selection, est, ANSWER_TOKENS, false)
    }

    pub(crate) fn assemble_for(
        &self,
        selection: &Selection,
        est: &TokenEstimator,
        output_tokens: u32,
        with_tools: bool,
    ) -> Result<Assembled, ContextError> {
        let output_tokens = selection.reasoning.output(output_tokens);
        let window_limit = match selection.model.context_window {
            0 => self.max_context,
            known => known.saturating_sub(output_tokens),
        };
        let available = window_limit.min(self.max_context).min(CONVERSATION_LIMIT);
        let mut ledger = Ledger {
            blocks: Default::default(),
            turns: vec![],
            available,
            trimmed: 0,
        };
        let system = Message::System(self.system.into());
        ledger.blocks[0].tokens = est.message(&system);
        let mut current = scene::user_message(self.question, self.scene)?;
        let current = parts(current["content"].take())?;
        // H-71 joins the scene line, language hint and question in one text part.
        // Attribute its question (and the attachment parts) to block 7; block 6
        // gets the remainder and the page/ROI. This counts the shared text only once.
        let attachment_start =
            1 + usize::from(self.scene.page.is_some()) + usize::from(self.scene.roi.is_some());
        let input_cost = est.text(self.question)
            + current[attachment_start..]
                .iter()
                .map(|p| est.part(p))
                .sum::<u64>();
        let current = Message::User(Content::Parts(current));
        ledger.blocks[6].tokens = input_cost;
        ledger.blocks[5].tokens = est.message(&current) - input_cost;

        let recent = self.history;
        let latest = recent.iter().rposition(|t| !t.attachments.is_empty());
        let mut turns = Vec::new();
        for (i, turn) in recent.iter().enumerate() {
            let user = if Some(i) == latest {
                let mut content = vec![json!({"text":turn.question, "type":"text"})];
                scene::append_files(&mut content, &turn.attachments);
                Content::Parts(parts(Value::Array(content))?)
            } else {
                Content::Text(turn.question.clone())
            };
            let answer =
                json!({"sentences":[{"display":turn.answer,"speech":turn.answer}]}).to_string();
            let mut group = vec![Message::User(user)];
            if with_tools && !turn.replay.is_empty() {
                for mut msg in turn.replay.clone() {
                    if !selection.reasoning.enabled() {
                        if let Message::Assistant {
                            reasoning_content, ..
                        } = &mut msg
                        {
                            reasoning_content.clear();
                        }
                    }
                    group.push(msg);
                }
            } else {
                group.push(Message::Assistant {
                    content: Some(answer),
                    tool_calls: vec![],
                    reasoning_content: String::new(),
                });
            }
            turns.push(Group::new(turn.seq.to_string(), Some(turn.seq), group, est));
        }
        // The lowest-priority end of each removable block is at its tail.
        turns.reverse();
        let mut blocks = [
            entries(&self.extras.profile, est),
            entries(&self.extras.recall, est),
            entries(&self.extras.checkpoint, est),
            turns,
        ];
        let mut total = ledger.total() + blocks.iter().flatten().map(|g| g.cost).sum::<u64>();
        for index in [1, 0, 3] {
            while total > u64::from(available) {
                let Some(group) = blocks[index].pop() else {
                    break;
                };
                total -= group.cost;
                ledger.trimmed += 1;
            }
        }
        blocks[3].reverse();
        let mut messages = vec![system];
        for (i, groups) in blocks.into_iter().enumerate() {
            for group in groups {
                let block = &mut ledger.blocks[i + 1];
                block.tokens += group.cost;
                block.entries.push(group.id);
                if let Some(seq) = group.seq {
                    ledger.turns.push(seq)
                }
                messages.extend(group.messages);
            }
        }
        messages.push(current);
        Ok(Assembled {
            request: ChatRequest {
                model: selection.model.id.clone(),
                messages,
                tools: vec![],
                tool_choice: ToolChoice::Auto,
                response_format: Some(ResponseFormat::JsonObject),
                max_output: Some(output_tokens),
                reasoning: selection.reasoning,
                purpose: self.purpose,
                request_id: new_request_id(),
            },
            wire: selection.wire,
            ledger,
        })
    }
}
