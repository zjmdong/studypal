//! Debug builds started by the tests and tours of the apps get a throwaway folder in
//! `STUDYPAL_TEST_DATA_DIR`. While it is set, the app keeps away from the person's own
//! data: conversations and logs go to that folder, and service keys live in memory only,
//! so a test neither reads a key saved in the app nor writes one into the system store.
//! A test that needs a real service passes its key in `DEEPSEEK_API_KEY`. Release
//! builds never enter this mode.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// The test's folder, or None outside a test (always None in release builds).
pub fn data_dir() -> Option<PathBuf> {
    path("STUDYPAL_TEST_DATA_DIR")
}

/// A path the test passes in the environment: the folder, or a recording that stands in for
/// the microphone or the camera.
pub fn path(name: &str) -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        std::env::var_os(name).map(PathBuf::from)
    } else {
        None
    }
}

/// Keys saved during a test run, by credential name. Gone when the app exits.
static KEYS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

pub fn key(name: &str) -> Option<String> {
    KEYS.lock().unwrap().get(name).cloned()
}

/// Saves `key` under `name`; an empty key removes it.
pub fn save_key(name: &str, key: &str) {
    let mut keys = KEYS.lock().unwrap();
    if key.is_empty() {
        keys.remove(name);
    } else {
        keys.insert(name.to_owned(), key.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keys_stay_in_memory_and_empty_removes() {
        assert_eq!(key("StudyPal/chat/https://example.invalid"), None);
        save_key("StudyPal/chat/https://example.invalid", "fixture-only");
        assert_eq!(
            key("StudyPal/chat/https://example.invalid").as_deref(),
            Some("fixture-only")
        );
        save_key("StudyPal/chat/https://example.invalid", "");
        assert_eq!(key("StudyPal/chat/https://example.invalid"), None);
    }
}
