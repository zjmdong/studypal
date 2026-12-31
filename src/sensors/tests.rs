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
/// Against plain area averaging, on pictures of the sizes cameras give.
#[test]
fn shrinking_in_steps_changes_nothing_visible() -> anyhow::Result<()> {
    for (width, height) in [(1280, 720), (1920, 1080), (2592, 1944), (3840, 2160)] {
        let mut frame = Mat::default();
        imgproc::resize(
            &sheet()?,
            &mut frame,
            Size::new(width, height),
            0.,
            0.,
            imgproc::INTER_CUBIC,
        )?;
        for limit in [192., 480., 1400.] {
            let size = vision::scaled(&frame, (limit / width as f64).min(1.));
            let mut plain = Mat::default();
            imgproc::resize(&frame, &mut plain, size, 0., 0., imgproc::INTER_AREA)?;
            let fast = vision::shrink(&frame, size)?;
            let off = plain
                .data_bytes()?
                .iter()
                .zip(fast.data_bytes()?)
                .map(|(a, b)| a.abs_diff(*b) as f64);
            let (worst, mean) = (
                off.clone().fold(0., f64::max),
                off.sum::<f64>() / plain.data_bytes()?.len() as f64,
            );
            assert!(mean < 0.5 && worst < 16., "{width} {limit}: {mean} {worst}");
        }
    }
    Ok(())
}
#[test]
fn partial_finger_and_covered_corner() -> anyhow::Result<()> {
    let mut flow = vision::Flow::new()?;
    let mut frame = sheet()?;
    let (quad, tip, image) = flow.analyze(&frame, 0., true)?;
    let quad = quad.expect("paper");
    let tip = tip.expect("finger");
    assert!(vision::dist(tip, vision::pt(447., 325.)) < 12.);
    assert!(image.unwrap().shot.pointed());
    imgproc::rectangle(
        &mut frame,
        Rect::new(695, 0, 105, 75),
        Scalar::new(63., 90., 150., 0.),
        -1,
        imgproc::LINE_8,
        0,
    )?;
    let (covered, _, _) = flow.analyze(&frame, 0.12, true)?;
    for (a, b) in quad.into_iter().zip(covered.unwrap()) {
        assert!(vision::dist(a, b) < 5.);
    }
    Ok(())
}
/// A printed page lying on a dark desk, turned clockwise by any angle.
fn desk(angle: f64, width: i32) -> anyhow::Result<(Mat, core::Point2f)> {
    let mut page = Mat::new_rows_cols_with_default(990, 700, core::CV_8UC3, Scalar::all(240.))?;
    for (i, text) in [
        "Find the derivative of the function",
        "and show every step of your work.",
        "1. Solve for x when 2x + 6 = 14",
        "2. Divide both sides by two",
        "3. Explain why the slope is equal",
        "to the rate of change over time.",
        "4. Draw the graph of the line",
        "5. Write the answer in the box",
    ]
    .into_iter()
    .cycle()
    .take(16)
    .enumerate()
    {
        imgproc::put_text(
            &mut page,
            text,
            Point::new(50, 80 + 54 * i as i32),
            imgproc::FONT_HERSHEY_COMPLEX,
            0.95,
            Scalar::all(35.),
            2,
            imgproc::LINE_AA,
            false,
        )?;
    }
    let height = width * 9 / 16;
    let scale = 0.72 * height as f64 / 1212.;
    let (sin, cos) = angle.to_radians().sin_cos();
    let place = |x: f64, y: f64| {
        let (x, y) = ((x - 350.) * scale, (y - 495.) * scale);
        vision::pt(
            (x * cos - y * sin + width as f64 / 2.) as f32,
            (x * sin + y * cos + height as f64 / 2.) as f32,
        )
    };
    let matrix = imgproc::get_affine_transform_slice(
        [
            vision::pt(0., 0.),
            vision::pt(700., 0.),
            vision::pt(0., 990.),
        ],
        [place(0., 0.), place(700., 0.), place(0., 990.)],
    )?;
    let mut frame = Mat::default();
    imgproc::warp_affine(
        &page,
        &mut frame,
        &matrix,
        Size::new(width, height),
        imgproc::INTER_AREA,
        core::BORDER_CONSTANT,
        Scalar::new(45., 47., 50., 0.),
    )?;
    Ok((frame, place(0., 0.)))
}
#[test]
fn pages_at_any_angle_come_out_upright() -> anyhow::Result<()> {
    let mut flow = vision::Flow::new()?;
    flow.lab = true;
    for (i, angle) in (0..360).step_by(20).enumerate() {
        // Far enough apart in time that each angle is a new page. Every third frame is 4K.
        let width = if i % 3 == 0 { 3840 } else { 1920 };
        let (frame, corner) = desk(angle as f64, width)?;
        let (_, _, image) = flow.analyze(&frame, 5. * i as f64, true)?;
        let page = image.expect("page").lab.unwrap();
        let off = vision::dist(page.corners[0], corner) / width as f32;
        assert!(
            off < 0.02,
            "{angle} degrees at {width}: top-left off by {off}"
        );
    }
    Ok(())
}
#[test]
fn turning_a_page_keeps_its_corners() -> anyhow::Result<()> {
    let mut flow = vision::Flow::new()?;
    flow.lab = true;
    // Two degrees per frame, resting for ten frames every 60 degrees.
    let mut step = 0;
    for stop in 1..=6 {
        for i in 1..=40 {
            let angle = (60 * (stop - 1) + 2 * i.min(30)) as f64;
            let (frame, corner) = desk(angle, 1920)?;
            step += 1;
            let (_, _, image) = flow.analyze(&frame, 0.05 * step as f64, true)?;
            let image = image.expect("page");
            assert_eq!(image.turned, 0, "flipped at {angle} degrees");
            let off = vision::dist(image.lab.unwrap().corners[0], corner) / 1920.;
            // The outline may trail a moving page, but never by a whole corner.
            let limit = if i == 40 { 0.02 } else { 0.1 };
            assert!(off < limit, "{angle} degrees, frame {i}: off by {off}");
        }
    }
    assert_eq!(flow.view, 0);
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
// The bundled voice check, repeated as a 4-second question, over steady pink noise.
fn noisy_question(voice: &[f32], noise_db: f32) -> (Vec<f32>, f64, f64) {
    let rate = 16000.;
    let voice = &voice[1120..9600];
    let rms = (voice
        .iter()
        .filter(|v| v.abs() > 0.01)
        .map(|v| v * v)
        .sum::<f32>()
        / voice.iter().filter(|v| v.abs() > 0.01).count() as f32)
        .sqrt();
    let mut x = vec![0f32; 3 * 16000 + 4800];
    let start = x.len() as f64 / rate;
    for _ in 0..6 {
        x.extend(voice.iter().map(|v| v / rms * 0.05));
        x.resize(x.len() + 2400, 0.);
    }
    let end = (x.len() - 2400) as f64 / rate;
    x.resize(x.len() + 16000 * 12, 0.);
    let noise = pink(x.len(), noise_db);
    for (s, n) in x.iter_mut().zip(noise) {
        *s += n;
    }
    (x, start, end)
}
// Pink noise (Paul Kellet's filter) from a fixed linear congruential generator, the given
// number of dB below a 0.05 RMS voice.
fn pink(len: usize, below_voice_db: f32) -> Vec<f32> {
    let (mut seed, mut b) = (1u32, [0f32; 3]);
    let pink: Vec<f32> = (0..len)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = (seed >> 8) as f32 / (1 << 23) as f32 - 1.;
            b[0] = 0.99765 * b[0] + white * 0.099046;
            b[1] = 0.96300 * b[1] + white * 0.29652;
            b[2] = 0.57000 * b[2] + white * 1.05269;
            b[0] + b[1] + b[2] + white * 0.1848
        })
        .collect();
    let power = (pink.iter().map(|v| v * v).sum::<f32>() / pink.len() as f32).sqrt();
    let level = 0.05 * 10f32.powf(-below_voice_db / 20.) / power;
    pink.into_iter().map(|n| n * level).collect()
}

fn sample_voice() -> anyhow::Result<Vec<f32>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cloud/check-voice.wav");
    Ok(hound::WavReader::open(path)?
        .samples::<i16>()
        .map(|s| s.map(|v| v as f32 / 32768.))
        .collect::<Result<_, _>>()?)
}
fn record(recorder: &mut audio::Recorder, x: &[f32], arm: f64) -> anyhow::Result<Option<f64>> {
    for (i, chunk) in x.as_chunks::<{ audio::BLOCK }>().0.iter().enumerate() {
        let now = (i + 1) as f64 * audio::BLOCK as f64 / 16000.;
        if !recorder.recording() && now >= arm && now - arm < 0.05 {
            recorder.arm(now, false);
        }
        if let Some(audio::Event::Utterance(..)) = recorder.feed(*chunk, now)? {
            return Ok(Some(now));
        }
    }
    Ok(None)
}
#[test]
fn stops_soon_after_speech_in_steady_noise() -> anyhow::Result<()> {
    // Noise 7 dB below the voice used to keep the old detector listening until its 28 s cap.
    let (x, start, end) = noisy_question(&sample_voice()?, 7.);
    let stopped = record(&mut audio::Recorder::new(), &x, start - 0.3)?.expect("utterance");
    assert!(
        (end + 0.3..end + 1.2).contains(&stopped),
        "stopped {:.2}s after speech",
        stopped - end
    );
    Ok(())
}
fn quiet_room(len: usize) -> Vec<f32> {
    pink(len, 25.)
}
fn voice_burst(voice: &[f32], gain: f32) -> Vec<f32> {
    let voice = &voice[1120..9600];
    let rms = (voice.iter().map(|v| v * v).sum::<f32>() / voice.len() as f32).sqrt();
    voice.iter().map(|v| v / rms * gain).collect()
}
fn mix(base: &mut [f32], at: f64, part: &[f32]) {
    let at = (at * 16000.) as usize;
    for (s, v) in base[at..].iter_mut().zip(part) {
        *s += v;
    }
}
#[test]
fn keeps_speech_that_ran_into_the_trigger() -> anyhow::Result<()> {
    let voice = sample_voice()?;
    let burst = voice_burst(&voice, 0.05);
    let mut x = quiet_room(16000 * 12);
    // Unrelated speech, a pause, then a question that starts 2.2 s before a pointing trigger.
    mix(&mut x, 0.5, &burst);
    for i in 0..5 {
        mix(&mut x, 2.6 + i as f64 * 0.58, &burst);
    }
    let mut recorder = audio::Recorder::new();
    let mut wav = None;
    for (i, chunk) in x.as_chunks::<{ audio::BLOCK }>().0.iter().enumerate() {
        let now = (i + 1) as f64 * audio::BLOCK as f64 / 16000.;
        if (4.8..4.82).contains(&now) && !recorder.recording() {
            recorder.arm(now, false);
        }
        if let Some(audio::Event::Utterance(data, _)) = recorder.feed(*chunk, now)? {
            wav = Some((data, now));
            break;
        }
    }
    let (wav, stopped) = wav.expect("utterance");
    // The clip must start shortly before 2.6 s: with the question's first word, without
    // the speech before the pause.
    let clip_start = stopped - (wav.len() - 44) as f64 / 32000.;
    assert!(
        (2.2..2.62).contains(&clip_start),
        "clip starts at {clip_start:.2}s"
    );
    Ok(())
}
#[test]
fn waits_through_breaths_and_short_openers() -> anyhow::Result<()> {
    let voice = sample_voice()?;
    let burst = voice_burst(&voice, 0.05);
    let word = &burst[..4000];
    let len = burst.len() as f64 / 16000.;
    // An in-breath: broadband noise 14 dB below the voice.
    let breath = pink(5600, 14.);
    let mut x = quiet_room(16000 * 14);
    // "嗯" then a 0.85 s pause, a question, then a 0.85 s pause with a breath that ends
    // just before the next words.
    mix(&mut x, 1.0, word);
    let start = 1.25 + 0.85;
    mix(&mut x, start, &burst);
    mix(&mut x, start + len + 0.35, &breath);
    let resume = start + len + 0.85;
    mix(&mut x, resume, &burst);
    let end = resume + len;
    let stopped = record(&mut audio::Recorder::new(), &x, 0.9)?.expect("utterance");
    assert!(
        stopped > end,
        "stopped {:.2}s before the speaker finished",
        end - stopped
    );
    assert!(
        stopped < end + 1.1,
        "stopped {:.2}s after speech",
        stopped - end
    );
    Ok(())
}
#[test]
fn finish_transcribes_what_was_said() -> anyhow::Result<()> {
    let (x, start, _) = noisy_question(&sample_voice()?, 20.);
    let mut recorder = audio::Recorder::new();
    assert!(recorder.finish(0.)?.is_none());
    let mut now = 0.;
    for (i, chunk) in x.as_chunks::<{ audio::BLOCK }>().0.iter().enumerate() {
        now = (i + 1) as f64 * audio::BLOCK as f64 / 16000.;
        if now >= start - 0.3 && !recorder.recording() && now < start {
            recorder.arm(now, false);
        }
        if now >= start + 1.5 {
            break;
        }
        assert!(recorder.feed(*chunk, now)?.is_none());
    }
    let Some(audio::Event::Utterance(wav, _)) = recorder.finish(now)? else {
        panic!("expected an utterance");
    };
    assert!(wav.len() > 16000 * 2 * 3 / 2, "kept the speech so far");
    assert!(!recorder.recording());
    recorder.arm(now, false);
    assert!(matches!(
        recorder.finish(now + 0.1)?,
        Some(audio::Event::Empty)
    ));
    Ok(())
}
#[test]
fn custom_wake_words() -> anyhow::Result<()> {
    let words = audio::Keywords::new("阿墨", "Hello Friend", "小派")?;
    words.detector("", &[])?;
    // A custom wake word replaces the default ones.
    assert_eq!(words.tag("小派"), Some("custom"));
    assert_eq!(words.tag("阿墨"), None);
    assert_eq!(words.tag("Hello Friend"), None);
    assert_eq!(
        audio::Keywords::new("阿墨", "Hello Friend", "")?.tag("阿墨"),
        Some("zh")
    );
    assert_eq!(
        audio::active_wake_words("小派", "Hey Pal", " 小星 "),
        ["小星"]
    );
    assert_eq!(
        audio::active_wake_words("小派", "Hey Pal", ""),
        ["小派", "Hey Pal"]
    );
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
