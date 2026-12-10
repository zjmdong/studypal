//! The scene channel against the 0.2.0 request baseline (H-71): for every recorded
//! input, this turn's user message is byte for byte the last message of the recorded
//! request.

mod common;

use serde_json::Value;
use studypal_harness::channels::scene::{user_message, Scene};

#[test]
fn every_recorded_turn_gets_the_same_user_message() {
    for case in common::baselines() {
        let scene: Scene = serde_json::from_value(case.input["scene"].clone())
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let question = case.input["question"].as_str().unwrap();
        let recorded: Value = serde_json::from_slice(&case.bytes).unwrap();
        let last = recorded["messages"]
            .as_array()
            .and_then(|m| m.last())
            .unwrap_or_else(|| panic!("{}: no messages", case.name));
        let built = user_message(question, &scene).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        let want = serde_json::to_vec(last).unwrap();
        let got = serde_json::to_vec(&built).unwrap();
        assert!(
            got == want,
            "{}: the user message differs\n want: {}\n  got: {}",
            case.name,
            String::from_utf8_lossy(&want),
            String::from_utf8_lossy(&got)
        );
        // The recorded bytes contain the message exactly as serialised.
        assert!(
            case.bytes.windows(want.len()).any(|w| w == want.as_slice()),
            "{}",
            case.name
        );
    }
}
