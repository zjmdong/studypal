//! The interface every model source implements.

use super::error::{ErrorCode, LlmError};
use super::types::{Catalog, ChatRequest, StreamEvent};
use async_trait::async_trait;
use futures_util::stream::BoxStream;
use tokio_util::sync::CancellationToken;

/// A streamed reply: events until [`StreamEvent::Done`] or an error.
pub type EventStream = BoxStream<'static, Result<StreamEvent, LlmError>>;

/// A model source: your own API key at a provider (`byok`), or StudyPal Cloud
/// (`cloud`). Both speak the same protocol. Speech recognition and synthesis keep their
/// current implementation in 0.3.0 and are not part of this trait.
#[async_trait]
pub trait Provider: Send + Sync {
    /// `"byok"` or `"cloud"`.
    fn id(&self) -> &str;

    /// The models on offer and the default for each purpose.
    async fn catalog(&self) -> Result<Catalog, LlmError>;

    /// Start a streamed chat request. Cancelling the token ends the stream with a
    /// `Cancelled` error.
    async fn chat(
        &self,
        request: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, LlmError>;

    /// Embeddings, if the source offers them. The default: not supported.
    async fn embed(&self, _texts: &[String]) -> Result<Vec<Vec<f32>>, LlmError> {
        Err(LlmError::new(
            ErrorCode::ModelUnsupported,
            "this model source has no embeddings",
        ))
    }
}
