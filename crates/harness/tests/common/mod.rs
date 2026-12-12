//! Helpers shared by the harness's integration tests.
#![allow(dead_code)]

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use studypal_harness::llm::*;

/// A file from tests/fixtures/llm.
pub fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/llm")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// One recorded 0.2.0 request from tests/fixtures/baseline-0.2.0 (H-00), read only.
pub struct Baseline {
    pub name: String,
    /// The exact bytes 0.2.0 sent.
    pub bytes: Vec<u8>,
    pub request: ChatRequest,
    pub wire: Wire,
    /// The recorded input (`<name>.input.json`): options, history, question, scene.
    pub input: Value,
}

pub fn baseline_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/baseline-0.2.0")
}

/// All recorded requests, sorted by name.
pub fn baselines() -> Vec<Baseline> {
    let mut all: Vec<Baseline> = std::fs::read_dir(baseline_folder())
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let file = path.file_name()?.to_str()?.to_owned();
            let name = file.strip_suffix(".request.json")?.to_owned();
            let bytes = std::fs::read(&path).unwrap();
            let (request, wire) = request_from_body(&serde_json::from_slice(&bytes).unwrap());
            let input =
                std::fs::read(baseline_folder().join(format!("{name}.input.json"))).unwrap();
            Some(Baseline {
                name,
                bytes,
                request,
                wire,
                input: serde_json::from_slice(&input).unwrap(),
            })
        })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(all.len(), 23, "every recorded 0.2.0 request is found");
    all
}

/// Reads a recorded 0.2.0 request body back into a [`ChatRequest`] and [`Wire`].
pub fn request_from_body(body: &Value) -> (ChatRequest, Wire) {
    let messages = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| match m["role"].as_str().unwrap() {
            "system" => Message::System(m["content"].as_str().unwrap().into()),
            "assistant" => Message::Assistant {
                reasoning_content: String::new(),
                content: Some(m["content"].as_str().unwrap().into()),
                tool_calls: Vec::new(),
            },
            "user" => Message::User(match &m["content"] {
                Value::String(s) => Content::Text(s.clone()),
                Value::Array(parts) => Content::Parts(
                    parts
                        .iter()
                        .map(|p| match p["type"].as_str().unwrap() {
                            "text" => Part::Text(p["text"].as_str().unwrap().into()),
                            "image_url" => {
                                Part::Image(p["image_url"]["url"].as_str().unwrap().into())
                            }
                            other => panic!("unexpected part {other}"),
                        })
                        .collect(),
                ),
                other => panic!("unexpected content {other}"),
            }),
            other => panic!("unexpected role {other}"),
        })
        .collect();
    assert_eq!(body["stream"], json!(true));
    let thinking = body.get("thinking").is_some();
    if thinking {
        assert_eq!(body["thinking"], json!({"type": "disabled"}));
    }
    let request = ChatRequest {
        model: body["model"].as_str().unwrap().into(),
        messages,
        tools: Vec::new(),
        tool_choice: ToolChoice::Auto,
        response_format: (body["response_format"] == json!({"type": "json_object"}))
            .then_some(ResponseFormat::JsonObject),
        max_output: body["max_tokens"].as_u64().map(|n| n as u32),
        reasoning: if thinking {
            Reasoning::Off
        } else {
            Reasoning::Default
        },
        purpose: Purpose::Chat,
        request_id: new_request_id(),
    };
    let wire = Wire {
        reasoning: if thinking {
            ReasoningField::Thinking
        } else {
            ReasoningField::None
        },
        include_usage: body["stream_options"]["include_usage"] == true,
    };
    (request, wire)
}
