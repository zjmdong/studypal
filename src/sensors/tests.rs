use super::{audio, vision};
use opencv::{
    core::{self, Mat, Point, Rect, Scalar, Size},
    imgproc,
    prelude::*,
    videoio,
};
use std::{fs, path::Path};

fn sheet() -> anyhow::Result<Mat> {
    let mut frame =
        Mat::new_rows_cols_with_default(540, 800, core::CV_8UC3, Scalar::new(45., 47., 50., 0.))?;
    imgproc::rectangle(
        &mut frame,
        Rect::new(44, 42, 706, 459),
        Scalar::new(241., 242., 244., 0.),
        -1,
        imgproc::LINE_8,
        0,
    )?;
    for (y, text) in [(122, "Solve for x"), (222, "2x + 6 = 14"), (314, "2x = 8")] {
        imgproc::put_text(
            &mut frame,
            text,
            Point::new(265, y),
            imgproc::FONT_HERSHEY_SIMPLEX,
            1.65,
            Scalar::all(28.),
            3,
            imgproc::LINE_AA,
            false,
        )?;
    }
    imgproc::line(
        &mut frame,
        Point::new(799, 326),
        Point::new(458, 325),
        Scalar::new(61., 86., 147., 0.),
        22,
        imgproc::LINE_AA,
        0,
    )?;
    Ok(frame)
}
#[test]
#[ignore = "generates local replay fixtures"]
fn make_sheet() -> anyhow::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("local-data/tutor-test");
    fs::create_dir_all(&dir)?;
    let mut writer = videoio::VideoWriter::new(
        dir.join("sheet.avi"),
        videoio::VideoWriter::fourcc('M', 'J', 'P', 'G')?,
        12.,
        Size::new(800, 540),
        true,
    )?;
    assert!(writer.is_opened()?);
    let frame = sheet()?;
    for _ in 0..12 {
        writer.write(&frame)?
    }
    writer.release()?;
    Ok(())
}
#[test]
fn partial_finger_and_covered_corner() -> anyhow::Result<()> {
    let mut flow = vision::Flow::new()?;
    let mut frame = sheet()?;
    let (quad, tip, image) = flow.analyze(&frame, 0., 0, true)?;
    let quad = quad.expect("paper");
    let tip = tip.expect("finger");
    assert!(vision::dist(tip, vision::pt(447., 325.)) < 12.);
    assert!(image.unwrap().roi.is_some());
    imgproc::rectangle(
        &mut frame,
        Rect::new(695, 0, 105, 75),
        Scalar::new(63., 90., 150., 0.),
        -1,
        imgproc::LINE_8,
        0,
    )?;
    let (covered, _, _) = flow.analyze(&frame, 0.12, 90, true)?;
    for (a, b) in quad.into_iter().zip(covered.unwrap()) {
        assert!(vision::dist(a, b) < 5.);
    }
    Ok(())
}
#[test]
fn missing_speech_times_out() -> anyhow::Result<()> {
    let mut recorder = audio::Recorder::new();
    recorder.arm(0., true);
    assert!(recorder.feed([0.; audio::BLOCK], 0.1)?.is_none());
    assert!(matches!(
        recorder.feed([0.; audio::BLOCK], 6.5)?,
        Some(audio::Event::Empty)
    ));
    Ok(())
}
#[test]
fn custom_wake_words() -> anyhow::Result<()> {
    audio::Keywords::new("阿墨", "Hello Friend", "小派")?.detector("", &[])?;
    assert!(audio::Keywords::new("小派", "NoSuchLexiconEntry", "").is_err());
    Ok(())
}

#[test]
#[ignore = "uses the first annotated OpenCV Zoo handpose demo frame"]
fn open_palm_landmarks() -> anyhow::Result<()> {
    let path = std::env::var_os("STUDYPAL_TEST_HAND_IMAGE").expect("set the test frame path");
    let frame = opencv::imgcodecs::imread(path, opencv::imgcodecs::IMREAD_COLOR)?;
    let mut hands = super::hands::Hands::new()?;
    let (present, tip) = hands.locate(&frame, 0.)?;
    assert!(present);
    assert!(tip.is_none(), "An open palm should not select a line");
    assert!(hands
        .skeletons
        .iter()
        .any(|(points, _)| vision::dist(points[8], vision::pt(257., 120.)) < 24.));
    Ok(())
}
