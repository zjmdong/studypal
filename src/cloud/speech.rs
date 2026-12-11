use super::Cloud;
use anyhow::Result;
use tokio_util::sync::CancellationToken;

// Recognition and synthesis live in the harness (listen and speech channels).
impl Cloud {
    /// The text of a recording, with the configured recognition service.
    pub(crate) async fn transcribe(&self, wav: Vec<u8>) -> Result<String> {
        self.listen.transcribe(wav).await
    }

    /// Speaks one text with the configured voice, after anything already queued.
    pub async fn speak(&self, text: &str, audio: impl FnMut(&[u8])) -> Result<()> {
        self.speech
            .say(text, &CancellationToken::new(), audio)
            .await
            .map(drop)
    }
}
