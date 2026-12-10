//! The output and speech text channels against 0.2.0 (H-72).
//!
//! `fixtures/output/replies-0.2.0.json` was recorded with the 0.2.0 code (`answer()` and
//! `reply()` in src/cloud.rs) before it was removed: 50 streamed replies, 30 of them real
//! answers to the golden question set, cut into pieces of varying size. For each one it
//! holds the sentences given out, their captions with paragraph breaks, what was said
//! aloud, and the error, if any.

use serde_json::Value;
use studypal_harness::channels::output::{Captions, Line, ReplyEnd, ReplyProcessor, Sentences};
use studypal_harness::channels::scene::asks_in_chinese;
use studypal_harness::channels::speech::spoken_text;

#[test]
fn replies_come_out_as_in_0_2_0() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/output/replies-0.2.0.json"
    );
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let wake: Vec<String> = serde_json::from_value(fixture["wake_words"].clone()).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 50);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let question = case["question"].as_str().unwrap();
        let mut sentences = Sentences::new(asks_in_chinese(question));
        let mut lines: Vec<Line> = Vec::new();
        let mut result = Ok(());
        for chunk in case["chunks"].as_array().unwrap() {
            result = sentences.push(chunk.as_str().unwrap(), &mut lines);
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            let end = ReplyEnd {
                complete: case["done"].as_bool().unwrap(),
                cut: case["cut"].as_bool().unwrap(),
            };
            result = sentences.finish(end, &mut lines);
        }
        let expected = &case["expected"];
        assert_eq!(
            result.err().map(|e| format!("{e:#}")).as_deref(),
            expected["error"].as_str(),
            "{name}: error"
        );
        let want = expected["lines"].as_array().unwrap();
        assert_eq!(lines.len(), want.len(), "{name}: sentence count");
        let mut captions = Captions::new();
        for (line, want) in lines.iter().zip(want) {
            assert_eq!(line.display, want["display"].as_str().unwrap(), "{name}");
            assert_eq!(line.speech, want["speech"].as_str().unwrap(), "{name}");
            assert_eq!(
                captions.caption(&line.display),
                want["caption"].as_str().unwrap(),
                "{name}: caption"
            );
            assert_eq!(
                spoken_text(&line.display, &line.speech, &wake),
                want["spoken"].as_str().unwrap(),
                "{name}: spoken text"
            );
        }
        assert_eq!(
            captions.text(),
            expected["answer"].as_str().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn sentences_come_out_as_soon_as_they_are_complete() {
    let mut sentences = Sentences::new(true);
    let mut out = Vec::new();
    sentences
        .push(r#"{"sentences":[{"display":"一","speech":"一"#, &mut out)
        .unwrap();
    assert!(out.is_empty());
    sentences.push(r#""},{"display":"二""#, &mut out).unwrap();
    assert_eq!(out.len(), 1, "the first sentence closed");
    sentences.push(r#","speech":"二"}]}"#, &mut out).unwrap();
    assert_eq!(out.len(), 2);
    sentences
        .finish(
            ReplyEnd {
                complete: true,
                cut: false,
            },
            &mut out,
        )
        .unwrap();
    assert_eq!(out.len(), 2, "nothing is given out twice");
    assert_eq!(sentences.count(), 2);
}

#[test]
fn sentences_before_an_error_are_kept() {
    let mut sentences = Sentences::new(true);
    let mut out = Vec::new();
    let err = sentences
        .push(
            r#"{"sentences":[{"display":"好","speech":"好"},{"display":"空","speech":" "}]}"#,
            &mut out,
        )
        .unwrap_err();
    assert_eq!(err.to_string(), "模型返回空句");
    assert_eq!(out.len(), 1);
}
