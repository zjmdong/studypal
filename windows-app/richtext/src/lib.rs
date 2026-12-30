//! Markdown and formulas for the Windows interface, without a browser. A reply becomes the same
//! list of blocks that `macos-app/web/rich.js` makes. A formula becomes vector paths in thousandths
//! of the text size, with y pointing down and the baseline `h` below the top.
mod formula;
mod markdown;

use serde_json::{json, Value};

type Answer = extern "C" fn(*const u8, usize);

/// Calls back once, before it returns, with JSON text that is valid only during that call.
unsafe fn answer(
    text: *const u8,
    len: usize,
    out: Answer,
    work: impl Fn(&str) -> Result<Value, String>,
) {
    let text = if len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(text, len)).into_owned()
    };
    // No formula may take the app down with it.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&text)))
        .unwrap_or_else(|_| Err("panic".into()))
        .unwrap_or_else(|error| json!({ "error": error }))
        .to_string();
    out(result.as_ptr(), result.len());
}

/// Answers `{w, h, d, rects, paths}`, or `{error}` when the formula is not valid.
///
/// # Safety
/// `text` points to `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn richtext_formula(text: *const u8, len: usize, display: i32, out: Answer) {
    answer(text, len, out, |tex| formula::draw(tex, display != 0))
}

/// Answers the list of blocks.
///
/// # Safety
/// `text` points to `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn richtext_markdown(text: *const u8, len: usize, out: Answer) {
    answer(text, len, out, |text| Ok(markdown::parse(text)))
}
