//! The scene channel (harness.md §6.4): what the student is looking at this turn, and the
//! user message that shows it to the model.
//!
//! The camera pipeline (the app's `sensors/`) keeps running as it is; the app hands each
//! turn's scene to the harness through [`SceneSource`]. Attachments (photos, PDF pages the
//! page turned into pictures and text) arrive inside the scene, so every picture the model
//! sees goes through here.
//!
//! The JSON shapes, the checks and every word of the message are those of 0.2.0: the
//! request baseline (`tests/fixtures/baseline-0.2.0/`) must not change.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// A file the student attached: pictures (data URLs) and/or text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Attachment {
    pub name: String,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub text: String,
}

/// This turn's scene, as the capture process and the page send it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Scene {
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// The whole page, with a red crosshair where the fingertip is.
    pub page: Option<String>,
    /// A close-up around the fingertip.
    pub roi: Option<String>,
    /// Which sheet of paper this is; 0 when unknown. A new id means a new page.
    pub page_id: u64,
    /// The in-app example problem is showing instead of the camera.
    #[serde(default)]
    pub example: bool,
}

/// Gives the harness the latest scene for a turn. The app implements it with what the
/// capture process and the page sent; the harness never touches the camera.
pub trait SceneSource: Send + Sync {
    /// The scene for the turn starting now, if there is one.
    fn current(&self) -> Option<Scene>;
}

/// Attachments that may not be sent. The messages are shown to the student.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SceneError {
    #[error("每条消息最多添加 6 个附件")]
    TooManyAttachments,
    #[error("附件名称或文本过长")]
    TooLong,
    #[error("附件为空")]
    Empty,
    #[error("图片格式无效")]
    BadImage,
    #[error("图片总量过大，请减少附件")]
    TooMuchImage,
}

const MAX_ATTACHMENTS: usize = 6;
const MAX_NAME_CHARS: usize = 255;
const MAX_TEXT_CHARS: usize = 40000;
const MAX_IMAGES: usize = 12;
const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const IMAGE_PREFIXES: [&str; 3] = [
    "data:image/jpeg;base64,",
    "data:image/png;base64,",
    "data:image/webp;base64,",
];

/// Checks attachments before they are sent: at most 6, names and text not too long,
/// none empty, pictures as JPEG/PNG/WebP data URLs, at most 12 pictures and 20 MB.
pub fn validate_attachments(items: &[Attachment]) -> Result<(), SceneError> {
    if items.len() > MAX_ATTACHMENTS {
        return Err(SceneError::TooManyAttachments);
    }
    let mut images = 0;
    let mut size = 0;
    for item in items {
        if item.name.chars().count() > MAX_NAME_CHARS || item.text.chars().count() > MAX_TEXT_CHARS
        {
            return Err(SceneError::TooLong);
        }
        if item.images.is_empty() && item.text.trim().is_empty() {
            return Err(SceneError::Empty);
        }
        for url in &item.images {
            if !IMAGE_PREFIXES.iter().any(|p| url.starts_with(p)) {
                return Err(SceneError::BadImage);
            }
            images += 1;
            size += url.len();
        }
    }
    if images > MAX_IMAGES || size > MAX_IMAGE_BYTES {
        return Err(SceneError::TooMuchImage);
    }
    Ok(())
}

/// Adds attachments to a message's content: each one's name and text, then its pictures.
pub fn append_files(parts: &mut Vec<Value>, files: &[Attachment]) {
    for item in files {
        parts.push(json!({"type":"text","text":format!("学生附件《{}》\n{}",item.name,item.text)}));
        for url in &item.images {
            parts.push(json!({"type":"image_url","image_url":{"url":url}}));
        }
    }
}

/// Whether the question is written in Chinese, which sets the language of the reply.
pub fn asks_in_chinese(question: &str) -> bool {
    question
        .chars()
        .any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

/// The line telling the model which language to answer in.
pub fn language_hint(question: &str) -> &'static str {
    if asks_in_chinese(question) {
        "本轮使用中文作答。"
    } else {
        "Answer this question in English, including display and speech."
    }
}

/// What the pictures of this turn show: the example problem, the page and fingertip,
/// the page alone, attached pictures, or nothing.
pub fn describe(scene: &Scene) -> &'static str {
    match (&scene.page, &scene.roi) {
        _ if scene.example => "正在看应用内示例题面：3(x + 2) = 15，下一行是 3x + 6 = 15。",
        (_, Some(_)) => "有整页及指尖局部。",
        (Some(_), _) => "只有整页，当前未定位到指尖。",
        _ if scene.attachments.iter().any(|file| !file.images.is_empty()) => {
            "学生附上了题图，请结合图中的标记和学生的问题讲解。"
        }
        _ => "当前没有可用纸面图像。",
    }
}

/// This turn's user message: the language line, the scene line and the question, then
/// the page and fingertip pictures, then the attachments.
pub fn user_message(question: &str, scene: &Scene) -> Result<Value, SceneError> {
    let text = format!(
        "{}\n{}\n学生问：{question}",
        language_hint(question),
        describe(scene)
    );
    let mut parts = vec![json!({"type":"text","text":text})];
    for url in [scene.page.as_ref(), scene.roi.as_ref()]
        .into_iter()
        .flatten()
    {
        parts.push(json!({"type":"image_url","image_url":{"url":url}}));
    }
    validate_attachments(&scene.attachments)?;
    append_files(&mut parts, &scene.attachments);
    Ok(json!({"role":"user","content":parts}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &str = "data:image/jpeg;base64,AAAA";

    fn file(images: usize, text: &str) -> Attachment {
        Attachment {
            name: "图.jpg".into(),
            images: vec![JPEG.into(); images],
            text: text.into(),
        }
    }

    #[test]
    fn attachment_rules_are_those_of_0_2_0() {
        assert_eq!(validate_attachments(&[]), Ok(()));
        assert_eq!(validate_attachments(&vec![file(1, ""); 6]), Ok(()));
        assert_eq!(
            validate_attachments(&vec![file(1, ""); 7]),
            Err(SceneError::TooManyAttachments)
        );
        let mut long_name = file(1, "");
        long_name.name = "名".repeat(256);
        assert_eq!(validate_attachments(&[long_name]), Err(SceneError::TooLong));
        assert_eq!(
            validate_attachments(&[file(0, &"字".repeat(40000))]),
            Ok(())
        );
        assert_eq!(
            validate_attachments(&[file(0, &"字".repeat(40001))]),
            Err(SceneError::TooLong)
        );
        assert_eq!(
            validate_attachments(&[file(0, "  \n")]),
            Err(SceneError::Empty)
        );
        for good in IMAGE_PREFIXES {
            let mut f = file(0, "");
            f.images.push(format!("{good}AAAA"));
            assert_eq!(validate_attachments(&[f]), Ok(()), "{good}");
        }
        for bad in [
            "data:image/gif;base64,AAAA",
            "https://example.com/a.jpg",
            "DATA:IMAGE/JPEG;BASE64,AAAA",
        ] {
            let mut f = file(0, "");
            f.images.push(bad.into());
            assert_eq!(
                validate_attachments(&[f]),
                Err(SceneError::BadImage),
                "{bad}"
            );
        }
        assert_eq!(validate_attachments(&[file(6, ""), file(6, "")]), Ok(()));
        assert_eq!(
            validate_attachments(&[file(6, ""), file(7, "")]),
            Err(SceneError::TooMuchImage)
        );
        let big = format!("{JPEG}{}", "A".repeat(MAX_IMAGE_BYTES));
        let mut f = file(0, "");
        f.images.push(big);
        assert_eq!(validate_attachments(&[f]), Err(SceneError::TooMuchImage));
    }

    #[test]
    fn the_scene_line_follows_the_pictures() {
        let page = Some(JPEG.to_owned());
        let cases = [
            (
                Scene {
                    example: true,
                    page: page.clone(),
                    roi: page.clone(),
                    ..Scene::default()
                },
                "正在看应用内示例题面",
            ),
            (
                Scene {
                    roi: page.clone(),
                    ..Scene::default()
                },
                "有整页及指尖局部。",
            ),
            (
                Scene {
                    page: page.clone(),
                    ..Scene::default()
                },
                "只有整页",
            ),
            (
                Scene {
                    attachments: vec![file(1, "")],
                    ..Scene::default()
                },
                "学生附上了题图",
            ),
            (
                Scene {
                    attachments: vec![file(0, "只有文字")],
                    ..Scene::default()
                },
                "当前没有可用纸面图像。",
            ),
            (Scene::default(), "当前没有可用纸面图像。"),
        ];
        for (scene, want) in cases {
            assert!(describe(&scene).starts_with(want), "{scene:?}");
        }
    }

    #[test]
    fn the_language_follows_the_question() {
        assert!(asks_in_chinese("x 是多少"));
        assert!(asks_in_chinese("㐀"));
        assert!(!asks_in_chinese("Is this right?"));
        assert!(!asks_in_chinese("こんにちは"), "kana alone is not Chinese");
        assert_eq!(language_hint("为什么"), "本轮使用中文作答。");
        assert!(language_hint("why").starts_with("Answer this question in English"));
    }

    #[test]
    fn a_bad_attachment_stops_the_message() {
        let scene = Scene {
            attachments: vec![file(0, "")],
            ..Scene::default()
        };
        assert_eq!(user_message("看看", &scene), Err(SceneError::Empty));
    }

    #[test]
    fn scenes_read_the_json_the_app_sends() {
        let scene: Scene = serde_json::from_str(r#"{"page":null,"roi":null,"page_id":3}"#).unwrap();
        assert_eq!(scene.page_id, 3);
        assert!(scene.attachments.is_empty() && !scene.example);
        assert!(
            serde_json::from_str::<Scene>("{}").is_err(),
            "page_id is required"
        );
        let file: Attachment = serde_json::from_str(r#"{"name":"a"}"#).unwrap();
        assert_eq!(
            file,
            Attachment {
                name: "a".into(),
                ..Attachment::default()
            }
        );
    }
}
