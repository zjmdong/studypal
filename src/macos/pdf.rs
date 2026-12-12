use anyhow::{bail, Context, Result};

pub fn render(bytes: &[u8], pages: &[u32]) -> Result<Vec<String>> {
    let response = crate::native::owned_text(unsafe {
        crate::native::sp_pdf(bytes.as_ptr(), bytes.len(), pages.as_ptr(), pages.len())
    })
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
        // A landscape page shifted away from the origin, rotated clockwise for display.
        // Only its bottom-left quarter is black.
        let content = pages + 3;
        for _ in 0..pages {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [100 50 1100 550] /Rotate 90 /Contents {content} 0 R >>"
            ));
        }
        let ink = "0 g 100 50 500 250 re f";
        objects.push(format!(
            "<< /Length {} >>\nstream\n{ink}\nendstream",
            ink.len()
        ));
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
    fn renders_rotated_jpegs_and_checks_requested_pages() {
        let pages = render(&document(6), &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(pages.len(), 6);
        for data in pages {
            let bytes = STANDARD
                .decode(data.strip_prefix("data:image/jpeg;base64,").unwrap())
                .unwrap();
            let image =
                imgcodecs::imdecode(&Vector::from_slice(&bytes), imgcodecs::IMREAD_COLOR).unwrap();
            // 1000x500 points at 1.4x, shown upright as 700x1400 pixels.
            assert_eq!((image.cols(), image.rows()), (700, 1400));
            // The page must fill the bitmap, and the bottom-left quarter of the
            // unrotated page must end up in the top-left after a clockwise turn.
            let luma = |x: i32, y: i32| {
                let px = image.at_2d::<opencv::core::Vec3b>(y, x).unwrap();
                px.0.iter().map(|&c| c as u32).sum::<u32>() / 3
            };
            for (x, y) in [(6, 6), (344, 694), (175, 350)] {
                assert!(luma(x, y) < 60, "expected ink at {x},{y}");
            }
            for (x, y) in [
                (694, 6),
                (6, 1393),
                (694, 1393),
                (525, 1050),
                (360, 350),
                (175, 710),
            ] {
                assert!(luma(x, y) > 200, "expected paper at {x},{y}");
            }
        }
        assert_eq!(render(&document(7), &[7]).unwrap().len(), 1);
        assert!(render(&document(6), &[7]).is_err());
        assert!(render(b"invalid", &[1]).is_err());
    }
}
