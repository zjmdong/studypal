use super::*;
use chrono::{DateTime, Datelike, Timelike};
use serde_json::json;
use studypal_harness::llm::{
    catalog::{select_for_settings, ChatSettings, ModelNeed, ProviderId, DEFAULT_MODEL},
    Purpose, Usage,
};

pub(super) const MIGRATION: Migration = Migration {
    id: "desktop/0004_usage",
    logged: &[],
    sql: "ALTER TABLE turns ADD COLUMN cost_cny INTEGER;
         ALTER TABLE turns ADD COLUMN cost_usd INTEGER;
         ALTER TABLE turns ADD COLUMN context_json TEXT;
         ALTER TABLE turns ADD COLUMN request_usage TEXT;",
};

fn peak(ms: i64) -> bool {
    let Some(t) = DateTime::from_timestamp_millis(ms) else {
        return false;
    };
    // Both UTC intervals fall on the same Beijing calendar day. State Council holiday
    // schedules for 2026/2027. Refresh when the next annual notice is published.
    let holiday = match t.year() {
        2026 => {
            matches!(
                t.month() * 100 + t.day(),
                101..=103 | 215..=223 | 404..=406
                    | 501..=505 | 619..=621 | 925..=927 | 1001..=1007
            )
        }
        2027 => {
            matches!(
                t.month() * 100 + t.day(),
                101..=103 | 205..=213 | 403..=405
                    | 501..=505 | 609 | 915 | 1001..=1007
            )
        }
        _ => false,
    };
    !holiday && t.weekday().number_from_monday() <= 5 && matches!(t.hour(), 1..=3 | 6..=9)
}

// Official DeepSeek Flash BYOK rates, verified 2026-12-11 on
// api-docs.deepseek.com/{zh-cn/,}quick_start/pricing. Integer billionths of
// a currency unit per token, so adding many requests never accumulates cent rounding.
fn price(u: Usage, ms: i64) -> [i64; 2] {
    const CNY: [i64; 3] = [20, 1000, 4000];
    const USD: [i64; 3] = [3, 150, 600];
    let hit = i64::from(u.cached_tokens);
    let miss = i64::from(
        u.cache_miss
            .unwrap_or_else(|| u.input_tokens.saturating_sub(u.cached_tokens)),
    );
    let factor = if peak(ms) { 2 } else { 1 };
    [CNY, USD].map(|[a, b, c]| factor * (hit * a + miss * b + i64::from(u.output_tokens) * c))
}

fn cost(pair: [i64; 2], en: bool) -> Value {
    json!({"amount":pair[usize::from(en)] as f64/1e9,"currency":if en{"USD"}else{"CNY"}})
}

#[derive(Default, Clone)]
pub struct Bill {
    pub requests: Vec<Value>,
    pub totals: Option<[i64; 2]>,
}
impl Bill {
    pub fn add(&mut self, u: Usage, ms: i64, flash: bool, en: bool, id: &str) -> Value {
        let mut row = json!({"turn_id":id,"input":u.input_tokens,"cache_hit":u.cached_tokens,
            "cache_miss":u.cache_miss,"output":u.output_tokens,"reasoning":u.reasoning});
        if flash {
            let pair = price(u, ms);
            let totals = self.totals.get_or_insert([0, 0]);
            for i in 0..2 {
                totals[i] += pair[i];
            }
            row["cost"] = cost(pair, en);
        }
        self.requests.push(row.clone());
        row
    }
}

pub(super) const BACKGROUND: Migration = Migration {
    id: "desktop/0089_background_usage",
    logged: &[],
    sql: "CREATE TABLE background_usage(
              conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
              kind TEXT NOT NULL,
              requested_at INTEGER NOT NULL,
              input_tokens INTEGER NOT NULL, cached_tokens INTEGER NOT NULL,
              output_tokens INTEGER NOT NULL, thinking_tokens INTEGER NOT NULL,
              cost_cny INTEGER, cost_usd INTEGER
          );
          CREATE INDEX background_chat ON background_usage(conversation_id);",
};

// Record independently of checkpoint/episode transactions. A rejected response is
// still billable, and finishing an old chat must not bill the newly selected chat.
pub(super) async fn charge(
    active: &turn::Active,
    kind: &'static str,
    flash: bool,
    receipt: studypal_harness::agent::compact::Receipt,
    notify: &crate::tutor_turn::Notify,
) {
    let chat = active.chat.clone();
    let u = receipt.usage;
    let ms = receipt.requested_at;
    let pair = flash.then(|| price(u, ms));
    let saved = active
        .store
        .write(move |tx| {
            Ok(tx.execute(
                "INSERT INTO background_usage(
                conversation_id,kind,requested_at,input_tokens,cached_tokens,output_tokens,
                thinking_tokens,cost_cny,cost_usd
             ) SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9
               FROM conversations WHERE client_id=?1 AND deleted=0",
                params![
                    chat,
                    kind,
                    ms,
                    u.input_tokens,
                    u.cached_tokens,
                    u.output_tokens,
                    u.reasoning,
                    pair.map(|p| p[0]),
                    pair.map(|p| p[1])
                ],
            )?)
        })
        .await;
    match saved {
        Ok(1) => notify("background_usage", json!({"conversation_id":active.chat})),
        Err(_) => crate::diag!("usage", "background usage write failed"),
        _ => (),
    }
}

pub(super) fn usage(c: &Connection, id: &str, en: bool) -> DbResult<Value> {
    let mut stmt = c.prepare(
        "WITH charges AS (
             SELECT 'answer' AS kind,input_tokens,cached_tokens,output_tokens,thinking_tokens,cost_cny,cost_usd
             FROM turns WHERE conversation_id=?1 AND input_tokens IS NOT NULL
             UNION ALL
             SELECT 'background',input_tokens,cached_tokens,output_tokens,thinking_tokens,cost_cny,cost_usd
             FROM background_usage WHERE conversation_id=?1
         )
         SELECT kind,sum(input_tokens),sum(cached_tokens),sum(output_tokens),sum(thinking_tokens),
                count(*),sum(cost_cny),sum(cost_usd),count(cost_cny)
         FROM charges GROUP BY kind
         UNION ALL
         SELECT 'total',sum(input_tokens),sum(cached_tokens),sum(output_tokens),sum(thinking_tokens),
                count(*),sum(cost_cny),sum(cost_usd),count(cost_cny)
         FROM charges HAVING count(*)>0"
    )?;
    let Some(chat) = c
        .query_row(
            "SELECT id FROM conversations WHERE client_id=? AND deleted=0",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(Value::Null);
    };
    let mut parts = Value::Null;
    let mut turns = 0;
    let mut rows = stmt.query([chat])?;
    while let Some(r) = rows.next()? {
        let name: String = r.get(0)?;
        let count: i64 = r.get(5)?;
        let mut row = json!({
            "input":r.get::<_,i64>(1)?,"cache_hit":r.get::<_,Option<i64>>(2)?.unwrap_or_default(),
            "output":r.get::<_,Option<i64>>(3)?.unwrap_or_default(),"reasoning":r.get::<_,Option<i64>>(4)?.unwrap_or_default()
        });
        if r.get::<_, i64>(8)? == count {
            row["cost"] = cost([r.get(6)?, r.get(7)?], en);
        }
        if name == "answer" {
            turns = count;
        }
        parts[name] = row;
    }
    if parts.is_null() {
        return Ok(Value::Null);
    }
    let mut total = parts["total"].take();
    total["turns"] = json!(turns);
    total["last_turn_id"] = json!(c.query_row(
        "SELECT runtime_id FROM turns WHERE conversation_id=(SELECT id FROM conversations WHERE client_id=?)
         AND input_tokens IS NOT NULL ORDER BY seq DESC LIMIT 1", [id],
        |r| r.get::<_, Option<String>>(0),
    ).optional()?.flatten());
    total["answer"] = parts["answer"].take();
    total["background"] = parts["background"].take();
    Ok(total)
}

#[tauri::command]
pub async fn conversation_usage(
    db: State<'_, Database>,
    id: String,
    language: Option<String>,
) -> Cmd<Value> {
    db.db()
        .await?
        .read(move |c| usage(c, &id, language.as_deref() == Some("en")))
        .await
}
#[tauri::command]
pub async fn conversation_context(db: State<'_, Database>, id: String) -> Cmd<Value> {
    db.db()
        .await?
        .read(move |c| {
            let row: Option<String> = c
                .query_row(
                    "SELECT context_json FROM turns t
                     JOIN conversations c ON c.id=t.conversation_id
                     WHERE c.client_id=? AND context_json IS NOT NULL
                     ORDER BY seq DESC LIMIT 1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()?;
            match row {
                Some(v) => serde_json::from_str(&v).map_err(|_| invalid()),
                None => {
                    let parts = [
                        "system", "tools", "memory", "summary", "history", "scene", "input",
                    ]
                    .map(|key| json!({"key":key,"tokens":0}));
                    Ok(json!({
                        "conversation_id": id,
                        "used": 0,
                        "limit": 256000,
                        "window": 0,
                        "compact_at": 179200,
                        "parts": parts
                    }))
                }
            }
        })
        .await
}
#[tauri::command]
pub async fn conversation_settings(db: State<'_, Database>, id: String) -> Cmd<turn::Settings> {
    db.db()
        .await?
        .read(move |c| {
            if !c.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversations WHERE client_id=?)",
                [&id],
                |r| r.get::<_, bool>(0),
            )? {
                if let Some(raw) = c
                    .query_row(
                        "SELECT value_json FROM settings_kv WHERE key='chat.last'",
                        [],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                {
                    return serde_json::from_str(&raw).map_err(|_| invalid());
                }
            }
            turn::settings(c, &id)
        })
        .await
}

#[tauri::command]
pub fn chat_models(url: Option<String>, model: Option<String>) -> Cmd<Vec<Value>> {
    let settings = ChatSettings {
        url: url.unwrap_or_default(),
        model: model.unwrap_or_default(),
    };
    let selection = select_for_settings(&settings, Purpose::Chat, ModelNeed::default())
        .map_err(|_| "模型不可用")?;
    let mut ids = vec![selection.model.id.as_str()];
    if selection.provider == Some(ProviderId::DeepSeek) && ids[0] != DEFAULT_MODEL {
        ids.push(DEFAULT_MODEL);
    }
    Ok(ids
        .into_iter()
        .map(|id| {
            let flash = selection.provider == Some(ProviderId::DeepSeek) && id == DEFAULT_MODEL;
            json!({
                "id": id, "name": id,
                "image": id != "deepseek-v4-pro",
                "thinking": if flash { vec!["none","low","high","max"] } else { vec![] }
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_prices_use_request_time_and_count_reasoning_once() {
        let u = Usage {
            input_tokens: 5210,
            cached_tokens: 4096,
            cache_miss: Some(1114),
            output_tokens: 38,
            reasoning: 20,
        };
        let at = |d: &str| DateTime::parse_from_rfc3339(d).unwrap().timestamp_millis();
        let base = [1_347_920, 202_188];
        for (date, scale) in [
            ("2026-12-11T00:59:59Z", 1),
            ("2026-12-11T01:00:00Z", 2),
            ("2026-12-11T04:00:00Z", 1),
            ("2026-12-11T06:00:00Z", 2),
            ("2026-12-11T10:00:00Z", 1),
            ("2026-12-12T02:00:00Z", 1),
            ("2027-02-08T03:00:00Z", 1),
        ] {
            assert_eq!(price(u, at(date)), base.map(|n| n * scale));
        }
        let mut bill = Bill::default();
        assert!(bill.add(u, 0, false, false, "t").get("cost").is_none());
        assert_eq!(bill.add(u, 0, true, true, "t")["cost"]["currency"], "USD");
        assert_eq!(
            chat_models(None, None).unwrap()[0]["thinking"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        assert!(
            chat_models(Some("https://example.invalid".into()), None).unwrap()[0]["thinking"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}
