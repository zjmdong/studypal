use anyhow::{bail, Context, Result};

pub fn render(bytes: &[u8]) -> Result<Vec<String>> {
    let response =
        crate::native::owned_text(unsafe { crate::native::sp_pdf(bytes.as_ptr(), bytes.len()) })
            .context("PDF 页面读取不完整")?;
    if !response.starts_with('[') {
        bail!("{response}");
    }
    Ok(serde_json::from_str(&response)?)
}
