//! The golden question set (H-17): about 30 typical questions across subjects,
//! languages, entry points (live and text), tutor styles and histories, with the chat
//! request the app sends for each. `scripts/golden-run.mjs` sends these requests with your
//! own key and reports latency, tokens, the answers and how many parse as sentence JSON,
//! so a new version can be compared side by side with this one.
//!
//! Each case is a pair of files in `tests/golden/`: `<case>.input.json` (same format as
//! the H-00 baseline inputs) and `<case>.request.json` (the body, byte for byte). To keep
//! the inputs readable, a picture is written as its file name, `images/<name>.jpg`; it
//! becomes a data URL when the request is built. The pictures are synthetic, drawn by
//! `scripts/golden-images.py`.
//!
//! The requests are recorded, not a contract like the H-00 baseline: after an intended
//! change, run `STUDYPAL_BLESS_GOLDEN=1 cargo test golden` and review the diff.

use super::baseline::{first_difference, preset, wire, Case};
use super::*;
use anyhow::Context;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use std::path::{Path, PathBuf};
use studypal_harness::channels::scene::asks_in_chinese;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// Every option the cases use: DeepSeek's own API with the app's default model, so the
/// requests can be sent as they are.
fn options(prompt: &str) -> Value {
    json!({
        "apis": {"chat": {"url": "https://api.deepseek.com", "model": "", "key": ""}},
        "systemPrompt": prompt,
        "preferences": "",
        "wakeWords": ["小派"],
    })
}

fn style(name: &str) -> String {
    let index = ["auto", "hints", "mistakes", "answer", "teach", "review"]
        .iter()
        .position(|s| *s == name)
        .expect("a built-in style");
    preset(studypal_harness::modules::tutor::STYLES[index].1)
}

fn img(name: &str) -> String {
    format!("images/{name}.jpg")
}

fn page(name: &str, page_id: u64) -> Value {
    json!({"page_id": page_id, "page": img(&format!("{name}-page")), "roi": img(&format!("{name}-roi"))})
}

fn page_only(name: &str, page_id: u64) -> Value {
    json!({"page_id": page_id, "page": img(&format!("{name}-page"))})
}

fn attached(files: Value) -> Value {
    json!({"page_id": 0, "attachments": files})
}

fn file(name: &str, images: &[String], text: &str) -> Value {
    json!({"name": name, "images": images, "text": text})
}

fn none() -> Value {
    json!({"page_id": 0})
}

fn live(style_name: &str, question: &str, scene: Value) -> Value {
    json!({"mode": "live", "options": options(&style(style_name)), "question": question, "scene": scene})
}

fn text(style_name: &str, question: &str, scene: Value) -> Value {
    json!({"mode": "text", "options": options(&style(style_name)), "question": question, "scene": scene})
}

fn with(mut case: Value, key: &str, value: Value) -> Value {
    case[key] = value;
    case
}

/// Every case, by name.
fn cases() -> Vec<(&'static str, Value)> {
    vec![
        // Mathematics.
        ("live-math-linear-check", live("auto", "我指的这一步对吗？", page("linear", 1))),
        ("live-math-quadratic-how", live("auto", "这题怎么做？", page_only("quadratic", 2))),
        ("live-math-fraction-hints", live("hints", "这道分数加法我哪里想错了？", page("fraction", 3))),
        ("live-math-inequality-mistakes", live("mistakes", "帮我检查这一步。", page("inequality", 4))),
        ("live-math-example", live("auto", "这一步怎么来的？", json!({"page_id": 0, "example": true}))),
        (
            "text-math-geometry-photo",
            text("auto", "这道几何题怎么求 sin A？", attached(json!([file("几何题.jpg", &[img("geometry")], "")]))),
        ),
        ("text-math-function-answer", text("answer", "f(x) = x² - 4x + 3 的最小值是多少？", none())),
        ("text-math-derivative-teach", text("teach", "为什么 x² 的导数是 2x？", none())),
        (
            "text-math-sequence-review",
            with(
                text("review", "把这类等差数列题的方法总结一下。", attached(json!([file("数列.jpg", &[img("sequence")], "")]))),
                "history",
                json!([
                    ["等差数列的通项公式是什么？", "aₙ = a₁ + (n - 1)d。"],
                    ["前 n 项和呢？", "Sₙ = n(a₁ + aₙ)/2。"]
                ]),
            ),
        ),
        (
            "text-math-pdf-pages",
            text(
                "auto",
                "讲义里这个配方法例题，下一步是什么？",
                attached(json!([file("讲义.pdf", &[img("pdf-page")], "第 1 页\n一元二次方程\n例 1 用配方法解 x² + 6x - 7 = 0")])),
            ),
        ),
        (
            "live-math-follow-up",
            with(
                live("auto", "那下一步呢？", page("quadratic", 2)),
                "events",
                json!([
                    {"question": "第一题怎么因式分解？", "answer": "x² - 5x + 6 = (x - 2)(x - 3)。", "scene": page("quadratic", 2)},
                    {"question": "所以解是多少？", "answer": "x = 2 或 x = 3。", "scene": page_only("quadratic", 2)}
                ]),
            ),
        ),
        (
            "live-math-page-turn",
            with(
                live("auto", "这一页的应用题怎么列式？", page("page-two", 6)),
                "events",
                json!([{"question": "这一步对吗？", "answer": "对，移项正确。", "scene": page("linear", 1)}]),
            ),
        ),
        // Physics.
        ("live-physics-incline-forces", live("auto", "斜面上的物块受几个力？", page("incline", 7))),
        ("live-physics-projectile", live("teach", "为什么竖直方向用自由落体？", page("projectile", 8))),
        ("live-physics-kinematics-answer", live("answer", "直接告诉我 5 秒末的速度。", page("kinematics2", 9))),
        (
            "text-physics-circuit-photo",
            text("auto", "这个电路图里 R1 的电流怎么求？", attached(json!([file("电路图.jpg", &[img("circuit")], "")]))),
        ),
        ("text-physics-momentum", text("teach", "动量守恒的条件是什么？", none())),
        (
            "text-physics-energy-history",
            with(
                text("auto", "那摩擦力做的功怎么算？", none()),
                "history",
                json!([
                    ["木块从斜面顶端滑下，重力做功怎么算？", "W = mgh，h 是竖直高度。"],
                    ["支持力做功吗？", "不做功，支持力和位移垂直。"]
                ]),
            ),
        ),
        // Chemistry, Chinese, biology.
        ("live-chem-mole", live("hints", "这题第一问从哪里入手？", page("mole", 10))),
        ("text-chem-balance", text("auto", "Fe + O₂ → Fe₃O₄ 怎么配平？", none())),
        ("text-chinese-poem", text("teach", "“春风又绿江南岸”的“绿”字好在哪里？", none())),
        ("text-biology-osmosis", text("auto", "植物细胞为什么在浓盐水里会质壁分离？", none())),
        // English.
        ("live-english-grammar", live("mistakes", "Is this sentence correct?", page("grammar", 11))),
        ("live-english-translate", live("hints", "第一句怎么翻译比较地道？", page_only("translate", 12))),
        ("text-english-vocabulary", text("auto", "What does \"reluctant\" mean? Give me an example.", none())),
        (
            "text-english-reading",
            text(
                "auto",
                "这段话的主旨是什么？",
                attached(json!([file(
                    "reading.txt",
                    &[],
                    "Many students think that studying longer always means learning more. Research suggests otherwise: short, focused sessions with breaks help memory more than long, tired ones."
                )])),
            ),
        ),
        // Questions in English about mathematics.
        ("live-math-factor-english", live("auto", "How do I factorise this one?", page("factor", 13))),
        ("text-math-english-review", text("review", "Summarise how to solve quadratic equations.", none())),
        // A custom prompt, and a typed question with a photo during a live session.
        (
            "text-custom-prompt",
            json!({"mode": "text",
                   "options": options("你是一位耐心的物理老师。\n先问我卡在哪里，再一步步提示，不要直接给答案。"),
                   "question": "小派，为什么绕地球转的卫星不会掉下来？", "scene": none()}),
        ),
        (
            "live-typed-photo",
            live("auto", "看一下我刚拍的这道题。", attached(json!([file("拍照.jpg", &[img("geometry")], "")]))),
        ),
    ]
}

/// Replaces every `images/<name>.jpg` string with the picture as a data URL.
fn resolve(value: &mut Value, folder: &Path) -> Result<()> {
    match value {
        Value::String(s) if s.starts_with("images/") && s.ends_with(".jpg") => {
            let bytes = std::fs::read(folder.join(s.as_str()))
                .with_context(|| format!("missing picture {s}"))?;
            *s = format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes));
        }
        Value::Array(items) => {
            for item in items {
                resolve(item, folder)?;
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                resolve(item, folder)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn request(input: &Value) -> Result<Vec<u8>> {
    let mut input = input.clone();
    resolve(&mut input, &folder())?;
    let case: Case = serde_json::from_value(input)?;
    wire(&case)
}

#[test]
fn golden_requests_match() -> Result<()> {
    let cases = cases();
    let dir = folder();
    if std::env::var_os("STUDYPAL_BLESS_GOLDEN").is_some() {
        for old in std::fs::read_dir(&dir)? {
            let path = old?.path();
            if path.extension().is_some_and(|e| e == "json") {
                std::fs::remove_file(path)?;
            }
        }
        for (name, input) in &cases {
            std::fs::write(
                dir.join(format!("{name}.input.json")),
                serde_json::to_string_pretty(input)? + "\n",
            )?;
            std::fs::write(dir.join(format!("{name}.request.json")), request(input)?)?;
        }
    }
    let mut stored: Vec<String> = std::fs::read_dir(&dir)?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".input.json").map(str::to_owned)
        })
        .collect();
    stored.sort();
    let mut names: Vec<String> = cases.iter().map(|(n, _)| n.to_string()).collect();
    names.sort();
    assert_eq!(stored, names, "the golden folder and the case list differ");
    for (name, input) in &cases {
        let text = std::fs::read_to_string(dir.join(format!("{name}.input.json")))?;
        let saved: Value = serde_json::from_str(&text)?;
        assert_eq!(&saved, input, "{name}: the stored input changed");
        let expected = std::fs::read(dir.join(format!("{name}.request.json")))?;
        let actual = request(input)?;
        assert!(
            expected == actual,
            "{name}: the request differs from tests/golden; {}",
            first_difference(&expected, &actual)
        );
    }
    Ok(())
}

#[test]
fn the_set_covers_what_it_should() {
    let cases = cases();
    assert!((28..=32).contains(&cases.len()), "about 30 questions");
    let has = |f: &dyn Fn(&Value) -> bool| cases.iter().filter(|(_, c)| f(c)).count();
    let pictures = |c: &Value| c.to_string().contains("images/");
    assert!(has(&|c| c["mode"] == "live") >= 10);
    assert!(has(&|c| c["mode"] == "text") >= 10);
    assert!(has(&pictures) >= 15, "with pictures");
    assert!(has(&|c| !pictures(c)) >= 10, "without pictures");
    assert!(
        has(&|c| !asks_in_chinese(c["question"].as_str().unwrap())) >= 4,
        "in English"
    );
    assert!(
        has(&|c| c.get("history").is_some() || c.get("events").is_some()) >= 4,
        "with history"
    );
    for name in ["auto", "hints", "mistakes", "answer", "teach", "review"] {
        let prompt = style(name);
        assert!(
            has(&|c| c["options"]["systemPrompt"] == prompt.as_str()) >= 1,
            "{name}"
        );
    }
}

#[test]
fn the_pictures_are_small_jpegs() -> Result<()> {
    let images = folder().join("images");
    let mut count = 0;
    for entry in std::fs::read_dir(&images)? {
        let path = entry?.path();
        let bytes = std::fs::read(&path)?;
        assert!(
            bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
            "{path:?} is not a JPEG"
        );
        assert!(bytes.len() <= 100 * 1024, "{path:?} is over 100 KB");
        count += 1;
    }
    assert!(count > 0);
    // Every picture the cases name exists.
    for (name, input) in cases() {
        request(&input).with_context(|| name.to_owned())?;
    }
    Ok(())
}
