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
/// Paper brightness around each point, with the writing removed.
fn light_map(gray: &Mat) -> Result<Mat> {
    let size = gray.size()?;
    let shrink = (size.width.max(size.height) / 220).max(1);
    let mut small = Mat::default();
    imgproc::resize(
        gray,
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
    Ok(light)
}
pub fn apply(image: &Mat, style: Style) -> Result<Mat> {
    if style == Style::Original {
        return Ok(image.try_clone()?);
    }
    if style == Style::Enhanced {
        return enhanced(image);
    }
    let mut gray = Mat::default();
    imgproc::cvt_color_def(image, &mut gray, imgproc::COLOR_BGR2GRAY)?;
    // Brightness relative to the paper. Dark desks are not stretched into noise.
    let light = light_map(&gray)?;
    let mut level = gray.try_clone()?;
    for (v, &p) in level.data_bytes_mut()?.iter_mut().zip(light.data_bytes()?) {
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

/// Even lighting, white paper and dark, crisp ink, keeping colours.
fn enhanced(image: &Mat) -> Result<Mat> {
    let size = image.size()?;
    // Paper colour per channel and region: lamp casts and screen glow are measured
    // where they fall, so print under a coloured light is not mistaken for coloured ink.
    let mut channels = core::Vector::<Mat>::new();
    core::split(image, &mut channels)?;
    let maps = channels
        .iter()
        .map(|channel| light_map(&channel))
        .collect::<Result<Vec<_>>>()?;
    let maps = [
        maps[0].data_bytes()?,
        maps[1].data_bytes()?,
        maps[2].data_bytes()?,
    ];
    // Work from an edge-preserving smoothed copy: camera noise and the JPEG ripples
    // around strokes would otherwise be stretched by the contrast curve into specks.
    let mut smooth = Mat::default();
    imgproc::bilateral_filter_def(image, &mut smooth, 5, 18., 3.)?;
    let mut color = vec![0f32; smooth.total() * 3];
    // How paper-like each point is: dark desks keep their colour and texture.
    let mut paperness = vec![0f32; smooth.total()];
    for (i, (pixel, out)) in smooth
        .data_bytes()?
        .as_chunks::<3>()
        .0
        .iter()
        .zip(color.as_chunks_mut::<3>().0)
        .enumerate()
    {
        let paper: [f32; 3] = std::array::from_fn(|c| f32::from(maps[c][i]));
        let mean = (paper[0] + paper[1] + paper[2]) / 3.;
        let w = ((mean - 110.) / 70.).clamp(0., 1.);
        let gain = (245. / mean.max(1.)).clamp(1., 3.) * 255. / 245.;
        for c in 0..3 {
            let tint = 1. + ((mean / paper[c].max(1.)).clamp(0.7, 1.45) - 1.) * w;
            out[c] = f32::from(pixel[c]) * gain * tint;
        }
        paperness[i] = w;
    }
    let mut level = Mat::new_size_with_default(size, core::CV_8UC1, core::Scalar::all(0.))?;
    for (v, c) in level
        .data_bytes_mut()?
        .iter_mut()
        .zip(color.as_chunks::<3>().0)
    {
        let y = 0.114 * c[0] + 0.587 * c[1] + 0.299 * c[2];
        *v = y.clamp(0., 255.).round() as u8;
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
    // How strong the finishing may be. Strokes only two or three pixels wide (a 1080p
    // camera, small print) are fattened and turned blocky by a strong curve and
    // sharpening, so those get the gentle settings; wide strokes get the strong ones.
    let bold = ((stroke_width(&level, &paperness)? - 2.5) / 3.).clamp(0., 1.);
    let ink = 1. - percentile(&level, 0.015)? / 255.;
    // Faint writing is pulled towards black, strong print keeps its range. On paper
    // with wide strokes the ramp bends so stroke cores go solid; thin strokes and
    // other areas keep a straight ramp, so the grey edges of small strokes keep their
    // steps instead of filling the gaps inside tiny digits and exponents.
    let black = 1. - (ink * 1.15).clamp(0.22, 0.85);
    let ramp = |power: f32| -> [f32; 256] {
        std::array::from_fn(|i| {
            let n = i as f32 / 255.;
            let t = ((n - black) / (0.955 - black)).clamp(0., 1.);
            (0.06 + 0.94 * t.powf(power)) / n.max(0.02)
        })
    };
    let (straight, bent) = (ramp(1.), ramp(1. + 0.5 * bold));
    let mut out = smooth;
    for (((pixel, c), &n), &w) in out
        .data_bytes_mut()?
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(color.as_chunks::<3>().0)
        .zip(level.data_bytes()?)
        .zip(&paperness)
    {
        let top = c.iter().copied().fold(1., f32::max);
        let low = c.iter().copied().fold(top, f32::min);
        // Red corrections and highlighter keep their colour instead of turning into dark ink.
        let vivid = ((1. - low / top - 0.2) * 5.).clamp(0., 0.92);
        let n = n as usize;
        let curve = bent[n] * w + straight[n] * (1. - w);
        let tone = curve * (1. - vivid) + vivid;
        for (v, &c) in pixel.iter_mut().zip(c) {
            *v = ((top - (top - c) * (1. + 0.7 * vivid)) * tone).clamp(0., 255.) as u8;
        }
    }
    // Sharpen brightness only: the same detail is added to all three channels, so
    // colour fringes are not amplified. Small differences (noise) are left alone, and
    // no pixel goes past the darkest or lightest point near it, so strokes get crisper
    // without light or dark halos. Wide strokes on paper get a wider radius and more
    // strength; thin strokes and desk grain are not pushed as hard.
    let mut luma = Mat::default();
    imgproc::cvt_color_def(&out, &mut luma, imgproc::COLOR_BGR2GRAY)?;
    let mut soft = Mat::default();
    imgproc::gaussian_blur_def(
        &luma,
        &mut soft,
        Size::new(0, 0),
        f64::from(1. + 0.8 * bold),
    )?;
    let reach = if bold > 0.5 { 5 } else { 3 };
    let square =
        imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(reach, reach))?;
    let (mut darkest, mut lightest) = (Mat::default(), Mat::default());
    imgproc::erode_def(&luma, &mut darkest, &square)?;
    imgproc::dilate_def(&luma, &mut lightest, &square)?;
    for (((((pixel, &y), &s), &lo), &hi), &w) in out
        .data_bytes_mut()?
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(luma.data_bytes()?)
        .zip(soft.data_bytes()?)
        .zip(darkest.data_bytes()?)
        .zip(lightest.data_bytes()?)
        .zip(&paperness)
    {
        let y = f32::from(y);
        let d = y - f32::from(s);
        let detail = d.signum() * (d.abs() - 2.).max(0.) * (1. + bold * w);
        let change = (y + detail).clamp(f32::from(lo), f32::from(hi)) - y;
        for v in pixel {
            *v = (f32::from(*v) + change).clamp(0., 255.) as u8;
        }
    }
    Ok(out)
}

/// Typical width in pixels of the dark strokes on paper: twice the ink area over its
/// outline, which is about the width for long, thin strokes.
fn stroke_width(level: &Mat, paperness: &[f32]) -> Result<f32> {
    let mut ink = level.try_clone()?;
    for (v, &w) in ink.data_bytes_mut()?.iter_mut().zip(paperness) {
        *v = u8::from(*v < 160 && w > 0.5);
    }
    let mut inner = Mat::default();
    let square = imgproc::get_structuring_element_def(imgproc::MORPH_RECT, Size::new(3, 3))?;
    imgproc::erode_def(&ink, &mut inner, &square)?;
    let (mut area, mut outline) = (0u32, 0u32);
    for (&v, &i) in ink.data_bytes()?.iter().zip(inner.data_bytes()?) {
        area += u32::from(v);
        outline += u32::from(v > i);
    }
    Ok(if area < 50 {
        0.
    } else {
        2. * area as f32 / outline.max(1) as f32
    })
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

    #[test]
    fn stroke_width_tells_thin_print_from_wide() -> Result<()> {
        let width = |thickness| -> Result<f32> {
            let mut level =
                Mat::new_rows_cols_with_default(400, 400, core::CV_8UC1, Scalar::all(250.))?;
            for k in 0..10 {
                let y = 30 + 36 * k;
                let (a, b) = (Point::new(20, y), Point::new(380, y));
                imgproc::line(
                    &mut level,
                    a,
                    b,
                    Scalar::all(40.),
                    thickness,
                    imgproc::LINE_8,
                    0,
                )?;
            }
            stroke_width(&level, &[1.; 400 * 400])
        };
        let (thin, wide) = (width(2)?, width(9)?);
        assert!(thin < 3. && wide > 7., "thin {thin}, wide {wide}");
        Ok(())
    }

    #[test]
    fn colour_cast_is_removed_and_print_goes_dark() -> Result<()> {
        // Paper under a bluish screen glow, with grey print that shares the cast.
        let paper = Scalar::new(215., 180., 150., 0.);
        let mut page = Mat::new_rows_cols_with_default(600, 420, core::CV_8UC3, paper)?;
        for k in 0..8 {
            let y = 150 + 30 * k;
            let (a, b) = (Point::new(40, y), Point::new(380, y));
            imgproc::line(
                &mut page,
                a,
                b,
                Scalar::new(140., 110., 90., 0.),
                3,
                imgproc::LINE_AA,
                0,
            )?;
        }
        let out = apply(&page, Style::Enhanced)?;
        let at = |x, y| out.at_2d::<Vec3b>(y, x).unwrap().0.map(i32::from);
        let white = at(200, 80);
        assert!(white.iter().all(|&v| v > 235), "paper {white:?}");
        let ink = at(200, 150);
        let (top, low) = (*ink.iter().max().unwrap(), *ink.iter().min().unwrap());
        assert!(top < 110 && top - low < 30, "ink {ink:?}");
        Ok(())
    }
}
