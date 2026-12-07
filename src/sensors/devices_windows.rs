//! Media Foundation cameras, in the order OpenCV numbers them.
use super::{super::Apartment, Mode};
use anyhow::{Context, Result};
use windows::Win32::{Media::MediaFoundation::*, System::Com::CoTaskMemFree};

struct Media;
impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
fn with_devices<T>(f: impl FnOnce(Vec<Option<IMFActivate>>) -> Result<T>) -> Result<T> {
    let _apartment = Apartment::new()?;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
        let _media = Media;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.context("无法列出摄像头")?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut raw = std::ptr::null_mut();
        let mut len = 0;
        MFEnumDeviceSources(&attrs, &mut raw, &mut len)?;
        let mut devices = Vec::new();
        if !raw.is_null() {
            for i in 0..len as usize {
                devices.push((*raw.add(i)).take());
            }
            CoTaskMemFree(Some(raw.cast()));
        }
        f(devices)
    }
}
fn labels(devices: &[Option<IMFActivate>]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (i, dev) in devices.iter().enumerate() {
        let name = dev
            .as_ref()
            .and_then(|d| unsafe {
                let len = d
                    .GetStringLength(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                    .ok()?;
                let mut text = vec![0; len as usize + 1];
                d.GetString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut text, None)
                    .ok()?;
                Some(String::from_utf16_lossy(&text[..len as usize]))
            })
            .unwrap_or_else(|| format!("Camera {i}"));
        let mut label = name.clone();
        let mut n = 2;
        while names.contains(&label) {
            label = format!("{name} ({n})");
            n += 1;
        }
        names.push(label);
    }
    names
}
pub fn choose(names: &[String], selected: &str) -> Option<usize> {
    if selected.is_empty() {
        names
            .iter()
            .position(|n| n.contains("C920"))
            .or((!names.is_empty()).then_some(0))
    } else {
        names.iter().position(|n| n == selected)
    }
}
pub fn names() -> Result<Vec<String>> {
    with_devices(|devices| Ok(labels(&devices)))
}
pub fn modes(selected: &str) -> Result<Vec<Mode>> {
    with_devices(|mut devices| {
        let device = choose(&labels(&devices), selected)
            .and_then(|i| devices[i].take())
            .context("找不到所选摄像头")?;
        unsafe {
            let source: IMFMediaSource = device.ActivateObject()?;
            let modes = read_modes(&source);
            let _ = source.Shutdown();
            let _ = device.ShutdownObject();
            modes
        }
    })
}
/// Reads the first video stream. Later ones are still-photo or infrared pins.
unsafe fn read_modes(source: &IMFMediaSource) -> Result<Vec<Mode>> {
    let streams = source.CreatePresentationDescriptor()?;
    for i in 0..streams.GetStreamDescriptorCount()? {
        let mut selected = Default::default();
        let mut stream = None;
        streams.GetStreamDescriptorByIndex(i, &mut selected, &mut stream)?;
        let handler = stream.context("无法列出摄像头")?.GetMediaTypeHandler()?;
        if handler.GetMajorType()? != MFMediaType_Video {
            continue;
        }
        let mut modes = Vec::new();
        for k in 0..handler.GetMediaTypeCount()? {
            let kind = handler.GetMediaTypeByIndex(k)?;
            let (Ok(size), Ok(rate)) = (
                kind.GetUINT64(&MF_MT_FRAME_SIZE),
                kind.GetUINT64(&MF_MT_FRAME_RATE),
            ) else {
                continue;
            };
            let fps = (rate >> 32) as f64 / (rate as u32).max(1) as f64;
            modes.push(((size >> 32) as i32, size as u32 as i32, fps));
        }
        return Ok(modes);
    }
    Ok(Vec::new())
}
