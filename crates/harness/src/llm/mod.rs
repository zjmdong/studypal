//! The model interface: request and response types, the streaming parser, unified
//! errors and the [`Provider`] trait. Every model source (your own API key today,
//! StudyPal Cloud later) speaks the same OpenAI-compatible protocol through these.

pub mod catalog;
pub mod client;
pub mod error;
pub mod opencode;
pub mod provider;
pub mod stream;
pub mod tokens;
pub mod types;

pub use client::{
    ApiKey, ByokConfig, ByokProvider, ChatStream, ConfigError, Identity, RetryPolicy, Timing,
    TimingHandle,
};
pub use error::{ErrorCode, Language, LlmError};
pub use provider::{EventStream, Provider};
pub use stream::{events, ChunkParser, SseDecoder, ToolCallAssembler};
pub use types::*;
