//! The chat models the student can choose. OpenCode Go publishes its list, so the app
//! fetches it; for every other service the configured model is all that is known.

use serde_json::{json, Value};
use std::time::{Duration, Instant};
use studypal_harness::llm::catalog::{
    provider_for, select_for_settings, ChatSettings, ModelNeed, ProviderId, DEFAULT_MODEL,
};
use studypal_harness::llm::{opencode, Effort, InputKind, Purpose, ReasoningSupport};
use tokio::sync::Mutex;

/// How the app names itself to a service that asks.
pub const AGENT: &str = concat!("StudyPal/", env!("CARGO_PKG_VERSION"));

/// How long a fetched list is used, and how long to wait after a failure.
const FRESH: Duration = Duration::from_secs(3600);
const RETRY: Duration = Duration::from_secs(60);
const LIST_LIMIT: usize = 4 << 20;

struct Attempt {
    origin: String,
    at: Instant,
    ok: bool,
}
static LAST: Mutex<Option<Attempt>> = Mutex::const_new(None);

fn go_origin(url: &str) -> Option<String> {
    (provider_for(url) == Some(ProviderId::OpenCodeGo))
        .then(|| reqwest::Url::parse(url.trim()).ok())
        .flatten()
        .map(|url| url.origin().ascii_serialization())
}

async fn fetch(origin: &str) -> anyhow::Result<Vec<opencode::Model>> {
    use futures_util::StreamExt;
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent(AGENT)
        .build()?;
    let response = http.get(opencode::list_url(origin)).send().await?;
    let mut stream = response.error_for_status()?.bytes_stream();
    let mut body = Vec::new();
    while let Some(part) = stream.next().await {
        body.extend_from_slice(&part?);
        anyhow::ensure!(body.len() <= LIST_LIMIT, "the model list is too long");
    }
    opencode::parse(&body).ok_or_else(|| anyhow::anyhow!("no models in the list"))
}

/// Whether the newest list is in use afterwards. Without one the built-in list stays.
async fn refresh(origin: &str, force: bool) -> bool {
    let mut last = LAST.lock().await;
    if let Some(done) = last.as_ref().filter(|l| l.origin == origin && !force) {
        if done.at.elapsed() < if done.ok { FRESH } else { RETRY } {
            return done.ok;
        }
    }
    let ok = match fetch(origin).await {
        Ok(models) => {
            opencode::set_models(models);
            true
        }
        Err(e) => {
            crate::diag!("cloud", "OpenCode Go model list: {e:#}");
            false
        }
    };
    *last = Some(Attempt {
        origin: origin.into(),
        at: Instant::now(),
        ok,
    });
    ok
}

/// The configured model first, then the others of the same service.
fn available(url: &str, model: &str) -> Result<Vec<Value>, String> {
    let describe = |id: &str| {
        let settings = ChatSettings {
            url: url.into(),
            model: id.into(),
        };
        let found = select_for_settings(&settings, Purpose::Chat, ModelNeed::default())
            .map_err(|_| "模型不可用")?;
        let mut thinking = Vec::new();
        if !found.efforts.is_empty() {
            thinking.push(json!("none"));
            thinking.extend(found.efforts.iter().map(|e: &Effort| json!(e)));
        }
        let id = found.model.id;
        Ok::<_, String>(json!({
            "name": found.model.display_name,
            "image": id != "deepseek-v4-pro" && found.model.input.contains(&InputKind::Image),
            "always": found.model.reasoning == ReasoningSupport::Always,
            "thinking": thinking,
            "id": id,
        }))
    };
    let mut all = vec![describe(model)?];
    let first = all[0]["id"].clone();
    match provider_for(url) {
        Some(ProviderId::DeepSeek) if first != DEFAULT_MODEL => all.push(describe(DEFAULT_MODEL)?),
        Some(ProviderId::OpenCodeGo) => {
            for m in opencode::models().iter() {
                if first != m.id.as_str() && !m.training {
                    all.push(describe(&m.id)?);
                }
            }
        }
        _ => {}
    }
    Ok(all)
}

/// Whether some listed model lets the student choose how long it thinks.
pub fn adjustable(id: &str) -> bool {
    id == DEFAULT_MODEL || opencode::models().iter().any(|m| m.id == id)
}

#[tauri::command]
pub async fn chat_models(url: Option<String>, model: Option<String>) -> Result<Vec<Value>, String> {
    let url = url.unwrap_or_default();
    if let Some(origin) = go_origin(&url) {
        refresh(&origin, false).await;
    }
    available(&url, &model.unwrap_or_default())
}

/// The list for the settings page. `live` is false when it is only the built-in one.
#[tauri::command]
pub async fn opencode_models(url: String, force: bool) -> Result<Value, String> {
    let origin = go_origin(&url).ok_or("服务地址无效")?;
    let live = refresh(&origin, force).await;
    let models: Vec<Value> = opencode::models()
        .iter()
        .filter(|m| !m.training)
        .map(|m| json!({"id": m.id, "name": m.name, "image": m.image}))
        .collect();
    Ok(json!({"live": live, "models": models}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_can_be_adjusted_only_where_it_is_known_to_work() {
        let levels = |url: &str, model: &str| available(url, model).unwrap()[0]["thinking"].clone();
        assert_eq!(levels("", ""), json!(["none", "low", "high", "max"]));
        assert_eq!(levels("https://example.invalid", ""), json!([]));
        let deepseek = available("", "deepseek-v4-pro").unwrap();
        assert_eq!(deepseek.len(), 2);
        assert_eq!(deepseek[0]["image"], false);
        assert_eq!(deepseek[1]["id"], DEFAULT_MODEL);
    }

    #[test]
    fn opencode_go_offers_its_list_with_the_configured_model_first() {
        let all = available(opencode::BASE_URL, "kimi-k3").unwrap();
        assert_eq!(all[0]["id"], "kimi-k3");
        assert_eq!(all[0]["name"], "Kimi K3");
        assert_eq!(all[0]["thinking"], json!(["none", "high"]));
        assert!(all.len() > 20);
        let ids: Vec<_> = all.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids.iter().filter(|id| **id == "kimi-k3").count(), 1);
        assert!(!ids.contains(&"iceman-contributor-free"), "{ids:?}");
        let named = |id: &str| all.iter().find(|m| m["id"] == id).unwrap();
        assert_eq!(named("glm-5.3")["image"], false);
        assert_eq!(named("grok-4.7")["always"], true);
        assert!(adjustable("kimi-k3") && !adjustable("mine"));
    }

    #[tokio::test]
    async fn the_list_is_fetched_without_a_key_and_a_failure_keeps_the_old_one() {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", server.local_addr().unwrap());
        let seen = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for status in ["200 OK", "500 Oops"] {
                let (mut socket, _) = server.accept().unwrap();
                let mut buffer = [0; 4096];
                let n = socket.read(&mut buffer).unwrap();
                heads.push(String::from_utf8_lossy(&buffer[..n]).to_lowercase());
                let body = r#"{"data":[{"id":"kimi-k3"}]}"#;
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            heads
        });
        assert_eq!(fetch(&origin).await.unwrap()[0].id, "kimi-k3");
        assert!(fetch(&origin).await.is_err());
        let heads = seen.join().unwrap();
        assert!(heads[0].starts_with("get /inference/go/v1/models "));
        assert!(heads[0].contains("user-agent: studypal/"));
        assert!(!heads[0].contains("authorization"));
    }
}
