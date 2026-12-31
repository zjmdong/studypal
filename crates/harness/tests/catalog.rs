//! Tests of the model catalog and selection rules.

mod common;

use std::collections::HashMap;
use studypal_harness::llm::catalog::*;
use studypal_harness::llm::*;

fn settings(url: &str, model: &str) -> ChatSettings {
    ChatSettings {
        url: url.into(),
        model: model.into(),
    }
}

/// Every purpose's selection, with no special needs.
fn selections(settings: &ChatSettings) -> Result<HashMap<Purpose, Selection>, LlmError> {
    PURPOSES
        .iter()
        .map(|p| Ok((*p, select_for_settings(settings, *p, ModelNeed::default())?)))
        .collect()
}

const VISION: ModelNeed = ModelNeed {
    vision: true,
    tools: false,
    min_context: 0,
};

#[test]
fn the_0_2_0_requests_get_the_same_model_and_wire() {
    for case in common::baselines() {
        let chat = &case.input["options"]["apis"]["chat"];
        let chat = settings(
            chat["url"].as_str().unwrap(),
            chat["model"].as_str().unwrap(),
        );
        let purpose = match case.input["mode"].as_str().unwrap() {
            "live" => Purpose::Live,
            _ => Purpose::Chat,
        };
        let pick = select_for_settings(&chat, purpose, VISION)
            .unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert_eq!(pick.model.id, case.request.model, "{}", case.name);
        assert_eq!(pick.wire, case.wire, "{}", case.name);
        assert_eq!(pick.reasoning, case.request.reasoning, "{}", case.name);

        // With no tools attached, the request built with them is the recorded one.
        let mut request = case.request.clone();
        request.model = pick.model.id.clone();
        request.reasoning = pick.reasoning;
        let sent = serde_json::to_vec(&request.body(&pick.wire)).unwrap();
        assert!(sent == case.bytes, "{} differs", case.name);
    }
}

#[test]
fn an_empty_model_means_deepseek_flash_everywhere() {
    for url in [
        "",
        "https://api.deepseek.com",
        "https://open.bigmodel.cn/api/paas/v4",
        "https://llm.example.com/v1",
    ] {
        let all = selections(&settings(url, "  ")).unwrap();
        assert_eq!(all.len(), PURPOSES.len());
        for (purpose, pick) in all {
            assert_eq!(pick.model.id, DEFAULT_MODEL, "{url} {purpose:?}");
            assert!(!pick.wire.include_usage, "{url} {purpose:?}");
        }
    }
}

#[test]
fn every_purpose_uses_the_typed_model_as_is() {
    let typed = "glm-4.6v";
    let all = selections(&settings("https://open.bigmodel.cn/api/paas/v4", typed)).unwrap();
    for purpose in PURPOSES {
        let pick = &all[&purpose];
        assert_eq!(pick.model.id, typed);
        assert_eq!(pick.provider, Some(ProviderId::Zhipu));
    }
}

#[test]
fn each_provider_gets_its_request_format() {
    struct Want {
        url: &'static str,
        provider: ProviderId,
        field: ReasoningField,
        reasoning: Reasoning,
        tools_with_json: bool,
        choices: &'static [ToolChoice],
    }
    use ToolChoice::{Auto, None as NoTools, Required};
    let cases = [
        Want {
            url: "https://api.deepseek.com/v1",
            provider: ProviderId::DeepSeek,
            field: ReasoningField::Thinking,
            reasoning: Reasoning::Off,
            tools_with_json: true,
            choices: &[Auto, NoTools, Required],
        },
        Want {
            url: "https://open.bigmodel.cn/api/paas/v4",
            provider: ProviderId::Zhipu,
            field: ReasoningField::Thinking,
            reasoning: Reasoning::Default,
            tools_with_json: false,
            choices: &[Auto],
        },
        Want {
            url: "https://api.siliconflow.cn/v1",
            provider: ProviderId::SiliconFlow,
            field: ReasoningField::EnableThinking,
            reasoning: Reasoning::Default,
            tools_with_json: false,
            choices: &[Auto],
        },
        Want {
            url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
            provider: ProviderId::Bailian,
            field: ReasoningField::EnableThinking,
            reasoning: Reasoning::Off,
            tools_with_json: false,
            choices: &[Auto, NoTools],
        },
        Want {
            url: "https://ark.cn-beijing.volces.com/api/v3",
            provider: ProviderId::Doubao,
            field: ReasoningField::Thinking,
            reasoning: Reasoning::Default,
            tools_with_json: false,
            choices: &[Auto, NoTools, Required],
        },
    ];
    for want in cases {
        let pick =
            select_for_settings(&settings(want.url, "any-model"), Purpose::Live, VISION).unwrap();
        assert_eq!(pick.provider, Some(want.provider), "{}", want.url);
        assert_eq!(pick.wire.reasoning, want.field, "{}", want.url);
        assert!(!pick.wire.include_usage, "{}", want.url);
        assert_eq!(pick.reasoning, want.reasoning, "{}", want.url);
        assert_eq!(pick.tools_with_json, want.tools_with_json, "{}", want.url);
        assert_eq!(pick.tool_choices, want.choices, "{}", want.url);
        assert_eq!(
            pick.model,
            typed_model("any-model", Some(&preset(want.provider)))
        );
        assert!(pick.model.tools && pick.model.input.contains(&InputKind::Image));
    }
}

#[test]
fn bailian_turns_thinking_off_because_json_mode_needs_it() {
    let pick = select_for_settings(
        &settings(
            "https://ws-1.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            "qwen3.7-plus",
        ),
        Purpose::Chat,
        VISION,
    )
    .unwrap();
    let mut request = common::baselines().remove(0).request;
    request.reasoning = pick.reasoning;
    let body = request.body(&pick.wire);
    assert_eq!(body["enable_thinking"], false);
    assert!(body.get("thinking").is_none());
    assert_eq!(body["response_format"]["type"], "json_object");
}

#[test]
fn needs_a_model_cannot_meet_are_refused() {
    let tools = ModelNeed {
        tools: true,
        ..ModelNeed::default()
    };
    let error = select_for_settings(
        &settings("https://llm.example.com/v1", "mine"),
        Purpose::Chat,
        tools,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::ModelUnsupported);
    assert!(error.message.contains("mine"));
    // A built-in provider's models call tools.
    let ok = select_for_settings(
        &settings("https://api.deepseek.com", ""),
        Purpose::Chat,
        tools,
    );
    assert!(ok.unwrap().model.tools);
}

#[test]
fn custom_services_get_conservative_defaults() {
    let pick = select_for_settings(
        &settings("https://llm.example.com/v1", "example-vision-1"),
        Purpose::Live,
        VISION,
    )
    .unwrap();
    assert_eq!(pick.provider, None);
    assert_eq!(pick.wire, Wire::default());
    assert_eq!(pick.reasoning, Reasoning::Default);
    assert!(!pick.tools_with_json);
    assert_eq!(pick.tool_choices, &[ToolChoice::Auto]);
    let m = &pick.model;
    assert_eq!(m, &unlisted_model("example-vision-1"));
    assert!(
        m.input.contains(&InputKind::Image),
        "0.2.0 sent pictures to every model"
    );
    assert!(m.json_mode, "0.2.0 asked every model for JSON");
    assert!(!m.tools);
    assert_eq!((m.context_window, m.max_output), (0, 0), "limits unknown");
}

#[test]
fn opencode_go_requests_fit_each_model() {
    let pick = |model: &str| {
        select_for_settings(
            &settings("https://opencode.ai/inference/go", model),
            Purpose::Chat,
            VISION,
        )
        .unwrap()
    };
    let mut request = common::baselines().remove(0).request;
    request.messages = vec![
        Message::System("规则".into()),
        Message::User(Content::Parts(vec![
            Part::Text("看图".into()),
            Part::Image("data:image/png;base64,AA==".into()),
        ])),
    ];
    request.tools = vec![ToolSchema {
        name: "remember".into(),
        description: "save".into(),
        parameters: serde_json::json!({"type": "object"}),
    }];
    request.tool_choice = ToolChoice::Required;
    request.response_format = Some(ResponseFormat::JsonObject);
    request.reasoning = Reasoning::Off;

    let flash = pick("deepseek-v4.1-flash");
    assert_eq!(flash.provider, Some(ProviderId::OpenCodeGo));
    assert!(flash.tools_with_json);
    assert_eq!(flash.model.context_window, 1_000_000);
    let body = request.body(&flash.wire);
    assert_eq!(body["reasoning_effort"], "none");
    assert_eq!(body["response_format"]["type"], "json_object");
    assert_eq!(body["tool_choice"], "required");
    assert_eq!(body["messages"][0]["content"], "规则");
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["messages"][1]["content"][1]["type"], "image_url");
    assert!(body.get("thinking").is_none());

    // JSON mode would keep Kimi from calling the tool, and it ignores "required".
    let kimi = pick("kimi-k3").wire;
    let body = request.body(&kimi);
    assert!(body.get("response_format").is_none());
    assert_eq!(body["tool_choice"], "auto");
    assert!(body["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("JSON"));
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    let rules = body["messages"][0]["content"].as_str().unwrap();
    assert!(rules.contains("没有调用工具，就不能说"));
    request.tool_choice = ToolChoice::Auto;
    let mut strict = request.clone();
    strict.response_format = Some(ResponseFormat::JsonStrict);
    assert_eq!(strict.body(&kimi)["response_format"]["type"], "json_object");
    assert_eq!(strict.body(&flash.wire), request.body(&flash.wire));

    // A text-only model is told about the picture instead of failing.
    let glm = pick("glm-5.3");
    assert_eq!(glm.model.input, [InputKind::Text]);
    let body = request.body(&glm.wire);
    assert_eq!(body["messages"][1]["content"][1]["type"], "text");
    assert!(!body.to_string().contains("base64"));

    request.reasoning = Reasoning::Effort(Effort::Max);
    request.tool_choice = ToolChoice::Required;
    let body = request.body(&pick("grok-4.7").wire);
    assert_eq!(body["tool_choice"], "auto");
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    request.tool_choice = ToolChoice::Auto;
    let qwen = pick("qwen3.7-plus");
    assert_eq!(request.body(&qwen.wire)["thinking"]["type"], "enabled");
    assert_eq!(qwen.output(8192), 8192);
    let deep = Selection {
        reasoning: Reasoning::Effort(Effort::Max),
        ..qwen
    };
    assert_eq!(deep.output(8192), 65_536, "the model's own limit");
    let body = request.body(&pick("minimax-m3").wire);
    assert_eq!(body["thinking"]["type"], "adaptive");
    assert_eq!(body["reasoning_split"], true);
}

// ---- the general rules, on hand-made catalogs ----

fn info(id: &str, vision: bool, tools: bool, context: u32) -> ModelInfo {
    ModelInfo {
        input: if vision {
            vec![InputKind::Text, InputKind::Image]
        } else {
            vec![InputKind::Text]
        },
        tools,
        context_window: context,
        max_output: 1,
        ..unlisted_model(id)
    }
}

fn test_catalog() -> Catalog {
    let mut catalog = Catalog {
        models: vec![
            info("text-small", false, false, 8_000),
            info("text-tools", false, true, 128_000),
            info("seeing", true, false, 32_000),
            info("seeing-tools", true, true, 256_000),
        ],
        ..Catalog::default()
    };
    catalog.defaults.insert(Purpose::Chat, "text-small".into());
    catalog
}

#[test]
fn rule_1_a_chosen_model_is_used_or_refused() {
    let catalog = test_catalog();
    let got = select(&catalog, Some("seeing"), Purpose::Chat, VISION).unwrap();
    assert_eq!(got.id, "seeing");
    let error = select(&catalog, Some("text-tools"), Purpose::Chat, VISION).unwrap_err();
    assert_eq!(
        error.code,
        ErrorCode::ModelUnsupported,
        "not swapped behind the student's back"
    );
    let blank = select(&catalog, Some("  "), Purpose::Chat, ModelNeed::default()).unwrap();
    assert_eq!(blank.id, "text-small", "a blank choice is no choice");
}

#[test]
fn rule_2_the_purpose_default() {
    let got = select(&test_catalog(), None, Purpose::Chat, ModelNeed::default()).unwrap();
    assert_eq!(got.id, "text-small");
}

#[test]
fn rule_3_the_first_model_that_meets_the_need() {
    let catalog = test_catalog();
    assert_eq!(
        select(&catalog, None, Purpose::Chat, VISION).unwrap().id,
        "seeing"
    );
    let both = ModelNeed {
        vision: true,
        tools: true,
        min_context: 0,
    };
    assert_eq!(
        select(&catalog, None, Purpose::Chat, both).unwrap().id,
        "seeing-tools"
    );
    let long = ModelNeed {
        min_context: 100_000,
        ..ModelNeed::default()
    };
    assert_eq!(
        select(&catalog, None, Purpose::Chat, long).unwrap().id,
        "text-tools"
    );
    // A purpose without a default goes straight to the first fit.
    let any = select(&catalog, None, Purpose::Memory, ModelNeed::default()).unwrap();
    assert_eq!(any.id, "text-small");
}

#[test]
fn rule_3_skips_retired_models() {
    let mut catalog = test_catalog();
    catalog.models[2].status = ModelStatus::Retired;
    assert_eq!(
        select(&catalog, None, Purpose::Chat, VISION).unwrap().id,
        "seeing-tools"
    );
    let error = select(
        &catalog,
        Some("seeing"),
        Purpose::Chat,
        ModelNeed::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::ModelUnsupported);
}

#[test]
fn rule_4_nothing_fits() {
    let huge = ModelNeed {
        vision: true,
        tools: false,
        min_context: 1_000_000,
    };
    let error = select(&test_catalog(), None, Purpose::Chat, huge).unwrap_err();
    assert_eq!(error.code, ErrorCode::ModelUnsupported);
    let empty = select(
        &Catalog::default(),
        None,
        Purpose::Chat,
        ModelNeed::default(),
    );
    assert_eq!(empty.unwrap_err().code, ErrorCode::ModelUnsupported);
}

#[test]
fn enable_thinking_goes_where_bailian_and_siliconflow_read_it() {
    let mut request = common::baselines().remove(0).request;
    let wire = Wire {
        reasoning: ReasoningField::EnableThinking,
        ..Default::default()
    };
    request.reasoning = Reasoning::Off;
    assert_eq!(request.body(&wire)["enable_thinking"], false);
    request.reasoning = Reasoning::On;
    assert_eq!(request.body(&wire)["enable_thinking"], true);
    request.reasoning = Reasoning::Default;
    assert!(request.body(&wire).get("enable_thinking").is_none());
}
