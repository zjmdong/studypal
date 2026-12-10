//! The app's [`SceneSource`]: the latest scene the session received, for the harness.
//!
//! The capture process (`sensors/`) is unchanged: it still sends each utterance's scene
//! (page, fingertip close-up, page id, example flag) and the page sends typed questions'
//! attachments. The session records each one here, and the harness reads it when a turn
//! starts. Not connected to the turn flow yet (H-14 does that).

use std::sync::Mutex;
use studypal_harness::channels::scene::{Scene, SceneSource};

/// Holds the scene of the newest question.
#[derive(Default)]
pub struct LatestScene(Mutex<Option<Scene>>);

impl LatestScene {
    /// The session received the scene for a new question.
    pub fn set(&self, scene: Scene) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(scene);
    }

    /// The session ended or the camera and microphone went off.
    pub fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl SceneSource for LatestScene {
    fn current(&self) -> Option<Scene> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_hands_over_the_newest_scene_as_the_session_got_it() {
        let source = LatestScene::default();
        assert_eq!(source.current(), None);
        // The shape the capture process sends with an utterance.
        let first: Scene = serde_json::from_value(json!({
            "page": "data:image/jpeg;base64,cGFnZS0x", "roi": null, "page_id": 1
        }))
        .unwrap();
        source.set(first.clone());
        assert_eq!(source.current(), Some(first));
        let second: Scene = serde_json::from_value(json!({
            "page": null, "roi": null, "page_id": 0, "example": true
        }))
        .unwrap();
        source.set(second.clone());
        assert_eq!(source.current(), Some(second), "the newest wins");
        source.clear();
        assert_eq!(source.current(), None);
    }
}
