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

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use opencv::{core::Vector, imgcodecs, prelude::*};
    use std::fmt::Write;

    fn document(pages: usize) -> Vec<u8> {
        // Integer offsets are byte offsets because this fixture is ASCII.
        let kids = (0..pages)
            .map(|n| format!("{} 0 R", n + 3))
            .collect::<Vec<_>>()
            .join(" ");
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>"),
        ];
        for _ in 0..pages {
            objects
                .push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1000 500] /Rotate 90 >>".into());
        }
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = vec![];
        for (id, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            writeln!(pdf, "{} 0 obj\n{obj}\nendobj", id + 1).unwrap();
        }
        let start = pdf.len();
        writeln!(pdf, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1).unwrap();
        for offset in offsets {
            writeln!(pdf, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            pdf,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF",
            objects.len() + 1
        )
        .unwrap();
        pdf.into_bytes()
    }

    #[test]
    fn renders_rotated_jpegs_and_enforces_page_limit() {
        let pages = render(&document(6)).unwrap();
        assert_eq!(pages.len(), 6);
        for data in pages {
            let bytes = STANDARD
                .decode(data.strip_prefix("data:image/jpeg;base64,").unwrap())
                .unwrap();
            let image =
                imgcodecs::imdecode(&Vector::from_slice(&bytes), imgcodecs::IMREAD_COLOR).unwrap();
            assert_eq!((image.cols(), image.rows()), (700, 1400));
        }
        assert!(render(&document(7))
            .unwrap_err()
            .to_string()
            .contains("1–6"));
        assert!(render(b"invalid").is_err());
    }
}
