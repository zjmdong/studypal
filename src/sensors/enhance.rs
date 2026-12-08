//! Scanner-style clean-up for the page images sent to the model.
use anyhow::Result;
use opencv::{
    core::{self, Mat, Size},
    imgproc,
    prelude::*,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    #[default]
    Original,
    /// Even lighting, white paper and dark, crisp ink. Colours stay.
    Enhanced,
    Mono,
}
impl Style {
    pub fn parse(text: &str) -> Self {
        match text {
            "enhanced" => Self::Enhanced,
            "mono" => Self::Mono,
            _ => Self::Original,
        }
    }
}
/// The value below which `share` of the histogram lies.
pub fn percentile(gray: &Mat, share: f32) -> Result<f32> {
    let mut counts = [0u32; 256];
    for &v in gray.data_bytes()? {
        counts[v as usize] += 1;
    }
    let wanted = share * gray.total() as f32;
    let mut seen = 0;
    for (v, n) in counts.into_iter().enumerate() {
        seen += n;
        if seen as f32 > wanted {
            return Ok(v as f32);
        }
    }
    Ok(255.)
}
pub fn apply(image: &Mat, style: Style) -> Result<Mat> {
    if style == Style::Original {
        return Ok(image.try_clone()?);
    }
    let mut gray = Mat::default();
    imgproc::cvt_color_def(image, &mut gray, imgproc::COLOR_BGR2GRAY)?;
    let size = gray.size()?;
    // Paper brightness around each point, with the writing removed.
    let shrink = (size.width.max(size.height) / 220).max(1);
    let mut small = Mat::default();
    imgproc::resize(
        &gray,
        &mut small,
        Size::new((size.width / shrink).max(1), (size.height / shrink).max(1)),
        0.,
        0.,
        imgproc::INTER_AREA,
    )?;
    let kernel = imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(7, 7))?;
    let mut paper = Mat::default();
    imgproc::dilate_def(&small, &mut paper, &kernel)?;
    imgproc::median_blur(&paper, &mut small, 15)?;
    imgproc::gaussian_blur_def(&small, &mut paper, Size::new(0, 0), 4.)?;
    let mut light = Mat::default();
    imgproc::resize(&paper, &mut light, size, 0., 0., imgproc::INTER_LINEAR)?;
    // Brightness relative to the paper. Dark desks are not stretched into noise.
    let light = light.data_bytes()?;
    if style == Style::Enhanced {
        return enhanced(image, &gray, light);
    }
    let mut level = gray.try_clone()?;
    for (v, &p) in level.data_bytes_mut()?.iter_mut().zip(light) {
        let gain = (245. / f32::from(p).max(1.)).clamp(1., 3.);
        *v = (f32::from(*v) * gain * 255. / 245.).min(255.) as u8;
    }
    let ink = 1. - percentile(&level, 0.015)? / 255.;
    let mut near = Mat::default();
    imgproc::blur_def(&level, &mut near, Size::new(31, 31))?;
    let cut = 0.16 * ink.max(0.2) + 0.012;
    let mut out = level.try_clone()?;
    for (v, &m) in out.data_bytes_mut()?.iter_mut().zip(near.data_bytes()?) {
        let depth = (f32::from(m) - f32::from(*v)) / 255.;
        *v = (255. / (1. + ((depth - cut) * 60.).exp())) as u8;
    }
    let mut color = Mat::default();
    imgproc::cvt_color_def(&out, &mut color, imgproc::COLOR_GRAY2BGR)?;
    Ok(color)
}

/// Even lighting, white paper and dark, clean ink, keeping colours.
fn enhanced(image: &Mat, gray: &Mat, light: &[u8]) -> Result<Mat> {
    let size = gray.size()?;
    // Work from edge-preserving smoothed copies: camera noise and the JPEG ripples
    // around strokes would otherwise be stretched by the contrast curve into specks
    // and wavy, broken edges.
    let mut smooth_gray = Mat::default();
    imgproc::bilateral_filter_def(gray, &mut smooth_gray, 5, 18., 3.)?;
    let mut smooth = Mat::default();
    imgproc::bilateral_filter_def(image, &mut smooth, 5, 18., 3.)?;
    let mut level = smooth_gray;
    for (v, &p) in level.data_bytes_mut()?.iter_mut().zip(light) {
        let gain = (245. / f32::from(p).max(1.)).clamp(1., 3.);
        *v = (f32::from(*v) * gain * 255. / 245.).min(255.) as u8;
    }
    // Compare strokes with the surface they are on, so shaded areas keep their tone.
    let reach = (size.width.max(size.height) / 64).max(9) | 1;
    let kernel =
        imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(reach, reach))?;
    let mut filled = Mat::default();
    imgproc::morphology_ex_def(&level, &mut filled, imgproc::MORPH_CLOSE, &kernel)?;
    let mut surface = Mat::default();
    imgproc::blur_def(&filled, &mut surface, Size::new(5, 5))?;
    for (v, &s) in level
        .data_bytes_mut()?
        .iter_mut()
        .zip(surface.data_bytes()?)
    {
        *v = (f32::from(*v) * 255. / f32::from(s).max(1.)).min(255.) as u8;
    }
    let ink = 1. - percentile(&level, 0.015)? / 255.;
    // Faint writing is pulled towards black, strong print keeps its range. The ramp is
    // straight so the grey edges of small strokes keep their steps instead of filling
    // the gaps inside tiny digits and exponents.
    let black = 1. - (ink * 1.15).clamp(0.22, 0.85);
    let curve: [f32; 256] = std::array::from_fn(|i| {
        let n = i as f32 / 255.;
        let t = ((n - black) / (0.955 - black)).clamp(0., 1.);
        (0.06 + 0.94 * t) / n.max(0.02)
    });
    // Neutral paper under warm or bluish lamps.
    let mut bright = Mat::default();
    let threshold = percentile(gray, 0.7)?;
    core::compare(gray, &f64::from(threshold), &mut bright, core::CMP_GE)?;
    let white = core::mean(image, &bright)?;
    let average = (white[0] + white[1] + white[2]) / 3.;
    let balance: [f32; 3] =
        std::array::from_fn(|c| (average / white[c].max(1.)).clamp(0.85, 1.18) as f32);
    let mut out = smooth;
    for ((pixel, &n), &p) in out
        .data_bytes_mut()?
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(level.data_bytes()?)
        .zip(light)
    {
        let gain = (245. / f32::from(p).max(1.)).clamp(1., 3.) * 255. / 245.;
        let color: [f32; 3] = std::array::from_fn(|c| f32::from(pixel[c]) * gain * balance[c]);
        let top = color.into_iter().fold(1., f32::max);
        let low = color.into_iter().fold(top, f32::min);
        // Red corrections and highlighter keep their colour instead of turning into dark ink.
        let vivid = ((1. - low / top - 0.2) * 5.).clamp(0., 0.92);
        let tone = curve[n as usize] * (1. - vivid) + vivid;
        for (v, c) in pixel.iter_mut().zip(color) {
            *v = ((top - (top - c) * (1. + 0.7 * vivid)) * tone).clamp(0., 255.) as u8;
        }
    }
    // Sharpen brightness only, on a fine radius: the same detail is added to all three
    // channels, so colour fringes are not amplified. Small differences (noise) are left
    // alone, and no pixel goes past its darkest or lightest neighbour, so strokes get
    // crisper without light or dark halos.
    let mut luma = Mat::default();
    imgproc::cvt_color_def(&out, &mut luma, imgproc::COLOR_BGR2GRAY)?;
    let mut soft = Mat::default();
    imgproc::gaussian_blur_def(&luma, &mut soft, Size::new(0, 0), 1.)?;
    let square = imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(3, 3))?;
    let (mut darkest, mut lightest) = (Mat::default(), Mat::default());
    imgproc::erode_def(&luma, &mut darkest, &square)?;
    imgproc::dilate_def(&luma, &mut lightest, &square)?;
    for ((((pixel, &y), &s), &lo), &hi) in out
        .data_bytes_mut()?
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(luma.data_bytes()?)
        .zip(soft.data_bytes()?)
        .zip(darkest.data_bytes()?)
        .zip(lightest.data_bytes()?)
    {
        let y = f32::from(y);
        let d = y - f32::from(s);
        let detail = d.signum() * (d.abs() - 2.).max(0.);
        let change = (y + detail).clamp(f32::from(lo), f32::from(hi)) - y;
        for v in pixel {
            *v = (f32::from(*v) + change).clamp(0., 255.) as u8;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencv::core::{Point, Scalar, Vec3b};

    #[test]
    fn faint_writing_darkens_and_colours_stay() -> Result<()> {
        // Washed-out paper in uneven light, with pale grey and red strokes.
        let mut page = Mat::new_rows_cols_with_default(600, 420, core::CV_8UC3, Scalar::all(0.))?;
        for y in 0..600 {
            for x in 0..420 {
                let v = 175 + x / 7;
                *page.at_2d_mut::<Vec3b>(y, x)? = Vec3b::from([v as u8, v as u8, v as u8]);
            }
        }
        for (y, color) in [
            (200, Scalar::all(150.)),
            (400, Scalar::new(120., 120., 215., 0.)),
        ] {
            for k in 0..6 {
                let y = y + 18 * k;
                let (a, b) = (Point::new(40, y), Point::new(380, y));
                imgproc::line(&mut page, a, b, color, 3, imgproc::LINE_AA, 0)?;
            }
        }
        let out = apply(&page, Style::Enhanced)?;
        let at = |image: &Mat, x, y| image.at_2d::<Vec3b>(y, x).unwrap().0.map(i32::from);
        for x in [20, 400] {
            assert!(at(&out, x, 100)[0] > 235, "paper {:?}", at(&out, x, 100));
        }
        assert!(at(&out, 200, 200)[1] < 110, "ink {:?}", at(&out, 200, 200));
        let red = at(&out, 200, 400);
        assert!(red[2] > 150 && red[2] > red[1] + 80, "red {red:?}");
        let mono = apply(&page, Style::Mono)?;
        assert!(at(&mono, 200, 200)[0] < 60 && at(&mono, 200, 100)[0] > 220);
        Ok(())
    }
}
