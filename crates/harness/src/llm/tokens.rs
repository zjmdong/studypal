//! Approximate input tokens without tokenizing base64 or loading a model tokenizer.
use super::{Content, Message, Part, Usage};

#[derive(Clone, Copy, Debug)]
pub struct TokenEstimator {
    pub image_tokens: u32,
    scale: f64,
}

impl Default for TokenEstimator {
    fn default() -> Self {
        Self::new(256)
    }
}

impl TokenEstimator {
    pub fn new(image_tokens: u32) -> Self {
        Self {
            image_tokens,
            scale: 1.0,
        }
    }

    pub fn text(&self, text: &str) -> u64 {
        let quarters: u64 = text.chars().map(|c| if c.is_ascii() { 1 } else { 4 }).sum();
        (quarters as f64 * self.scale / 4.).ceil() as u64
    }

    /// Calibrate this model's estimator using the ledger total for the same request.
    pub fn calibrate(&mut self, estimated: u64, actual: Usage) {
        if estimated > 0 && actual.input_tokens > 0 {
            self.scale *= f64::from(actual.input_tokens) / estimated as f64;
            self.scale = self.scale.clamp(0.1, 10.);
        }
    }

    pub fn part(&self, part: &Part) -> u64 {
        match part {
            Part::Text(s) => self.text(s),
            Part::Image(_) => (f64::from(self.image_tokens) * self.scale).ceil() as u64,
        }
    }

    pub fn message(&self, message: &Message) -> u64 {
        match message {
            Message::User(Content::Text(s))
            | Message::System(s)
            | Message::Tool { content: s, .. } => self.text(s),
            Message::User(Content::Parts(parts)) => parts
                .iter()
                .map(|p| self.part(p))
                .fold(0, u64::saturating_add),
            Message::Assistant {
                content,
                tool_calls,
                reasoning_content,
            } => tool_calls.iter().fold(
                self.text(content.as_deref().unwrap_or_default()) + self.text(reasoning_content),
                |total, c| {
                    total
                        .saturating_add(self.text(&c.name))
                        .saturating_add(self.text(&c.arguments))
                },
            ),
        }
    }
}
