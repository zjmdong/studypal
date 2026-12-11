//! Transcription against a local mock server (H-70): each service's address, sign-in,
//! request format and result parsing, and the errors.

mod mock_http;

use base64::{engine::general_purpose::STANDARD, Engine};
use mock_http::{endpoint, nowhere, Reply, Server, KEY};
use serde_json::json;
use studypal_harness::channels::endpoint::{Endpoint, Provider};
use studypal_harness::channels::listen::Transcriber;

/// A stand-in recording: the bytes only need to arrive unchanged.
fn wav() -> Vec<u8> {
    b"RIFF\x24\0\0\0WAVEfmt fake recording".to_vec()
}

async fn transcribe(ep: Endpoint) -> anyhow::Result<String> {
    Transcriber::new(reqwest::Client::new(), ep)
        .transcribe(wav())
        .await
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test]
async fn deepseek_and_openai_compatible_services_upload_a_file() {
    for (provider, base, path, model) in [
        (Some(Provider::Deepseek), "/v1", "/v1/tools/asr", None),
        (None, "/v1", "/v1/audio/transcriptions", Some("whisper-1")),
        (
            Some(Provider::Zhipu),
            "/api/paas/v4",
            "/api/paas/v4/audio/transcriptions",
            Some("glm-asr"),
        ),
        (
            Some(Provider::Siliconflow),
            "/v1",
            "/v1/audio/transcriptions",
            Some("sense"),
        ),
    ] {
        let server = Server::start(Reply::json(json!({"text": "  这一步怎么来的？ "}))).await;
        let ep = endpoint(&server, provider, base, model.unwrap_or("ignored"));
        assert_eq!(
            transcribe(ep).await.unwrap(),
            "这一步怎么来的？",
            "{provider:?}"
        );
        let seen = &server.seen()[0];
        assert_eq!(seen.path, path, "{provider:?}");
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
        assert!(seen
            .header("content-type")
            .unwrap()
            .starts_with("multipart/form-data"));
        assert!(contains(
            &seen.raw,
            br#"name="file"; filename="question.wav""#
        ));
        assert!(contains(&seen.raw, b"Content-Type: audio/wav"));
        assert!(contains(&seen.raw, &wav()));
        let sends_model = contains(&seen.raw, br#"name="model""#);
        match model {
            Some(m) => {
                assert!(sends_model, "{provider:?}");
                assert!(contains(&seen.raw, m.as_bytes()));
            }
            None => assert!(!sends_model, "DeepSeek takes no model field"),
        }
    }
}

#[tokio::test]
async fn bailian_sends_the_audio_as_a_chat_message() {
    let server = Server::start(Reply::json(
        json!({"choices": [{"message": {"content": " 为什么要移项 "}}]}),
    ))
    .await;
    let ep = endpoint(
        &server,
        Some(Provider::Bailian),
        "/compatible-mode/v1",
        "qwen3-asr-flash",
    );
    assert_eq!(transcribe(ep).await.unwrap(), "为什么要移项");
    let seen = &server.seen()[0];
    assert_eq!(seen.path, "/compatible-mode/v1/chat/completions");
    assert_eq!(
        seen.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    let audio = format!("data:audio/wav;base64,{}", STANDARD.encode(wav()));
    assert_eq!(
        seen.body,
        json!({"model": "qwen3-asr-flash", "stream": false, "messages": [{"role": "user", "content": [
            {"type": "input_audio", "input_audio": {"data": audio}}
        ]}]})
    );
}

#[tokio::test]
async fn doubao_signs_in_with_its_own_headers_and_reports_a_status() {
    let ok =
        Reply::json(json!({"result": {"text": "下一步"}})).header("X-Api-Status-Code", "20000000");
    let server = Server::start(ok).await;
    let ep = endpoint(&server, Some(Provider::Doubao), "", "volc.bigasr.auc_turbo");
    assert_eq!(transcribe(ep).await.unwrap(), "下一步");
    let seen = &server.seen()[0];
    assert_eq!(seen.path, "/api/v3/auc/bigmodel/recognize/flash");
    assert_eq!(seen.header("x-api-key"), Some(KEY));
    assert_eq!(seen.header("authorization"), None);
    assert_eq!(seen.header("x-api-sequence"), Some("-1"));
    assert_eq!(
        seen.header("x-api-resource-id"),
        Some("volc.bigasr.auc_turbo")
    );
    let id = seen.header("x-api-request-id").unwrap();
    assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 4);
    assert_eq!(
        seen.body,
        json!({"user": {"uid": "studypal"}, "audio": {"data": STANDARD.encode(wav())}, "request": {"model_name": "bigmodel"}})
    );

    let failed = Reply::json(json!({})).header("X-Api-Status-Code", "45000001");
    let server = Server::start(failed).await;
    let ep = endpoint(&server, Some(Provider::Doubao), "", "m");
    assert_eq!(
        transcribe(ep).await.unwrap_err().to_string(),
        "豆包语音识别失败（45000001）"
    );
    let server = Server::start(Reply::json(json!({"result": {"text": "x"}}))).await;
    let ep = endpoint(&server, Some(Provider::Doubao), "", "m");
    assert_eq!(
        transcribe(ep).await.unwrap_err().to_string(),
        "豆包识别响应缺少状态码"
    );
}

#[tokio::test]
async fn errors_say_what_went_wrong_without_the_key() {
    let mut errors = Vec::new();
    let mut check = |e: anyhow::Error, want: &str| {
        assert_eq!(e.to_string(), want);
        errors.push(format!("{e:#} {e:?}"));
    };
    let status = Server::start(Reply {
        status: 401,
        ..Reply::json(json!({"error": format!("bad key {KEY}")}))
    })
    .await;
    check(
        transcribe(endpoint(&status, None, "", "m"))
            .await
            .unwrap_err(),
        "语音识别返回 HTTP 401",
    );
    let missing = Server::start(Reply::json(json!({"echo": KEY}))).await;
    check(
        transcribe(endpoint(&missing, None, "", "m"))
            .await
            .unwrap_err(),
        "语音识别响应缺少文本字段",
    );
    let garbage = Server::start(Reply::ok("text/plain", vec![KEY.as_bytes().to_vec()])).await;
    let e = transcribe(endpoint(&garbage, None, "", "m"))
        .await
        .unwrap_err();
    let not_json = format!("{e:#} {e:?}");
    check(transcribe(nowhere()).await.unwrap_err(), "语音识别连接失败");
    check(
        transcribe(Endpoint {
            url: "http://example.test".into(),
            ..Default::default()
        })
        .await
        .unwrap_err(),
        "远程服务需要 HTTPS 地址",
    );
    check(
        transcribe(Endpoint::default()).await.unwrap_err(),
        "请配置 DeepSeek API Key",
    );
    for e in errors.iter().chain([&not_json]) {
        assert!(!e.contains(KEY), "{e}");
    }
}
