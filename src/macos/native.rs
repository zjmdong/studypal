use anyhow::{anyhow, ensure, Context, Result};
use opencv::{core::Mat, imgproc, prelude::*, videoio};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::PathBuf,
    ptr::NonNull,
};

extern "C" {
    fn sp_devices() -> *mut c_char;
    fn sp_permission(camera: bool, request: bool) -> bool;
    fn sp_modes(id: *const c_char) -> *mut c_char;
    fn sp_open(id: *const c_char, width: i32, height: i32) -> *mut c_void;
    fn sp_read(camera: *mut c_void, width: *mut i32, height: *mut i32) -> *mut u8;
    fn sp_close(camera: *mut c_void);
    fn sp_free(ptr: *mut c_void);
    pub(super) fn sp_pdf(
        data: *const u8,
        len: usize,
        pages: *const u32,
        count: usize,
    ) -> *mut c_char;
}

pub fn contents() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    (dir.file_name()? == "MacOS" && dir.parent()?.file_name()? == "Contents")
        .then(|| dir.parent().unwrap().to_owned())
}

pub fn init_ort() -> Result<()> {
    let frameworks = if let Some(dir) = contents() {
        Some(dir.join("Frameworks"))
    } else {
        std::env::current_exe()?
            .parent()
            .and_then(|dir| dir.parent())
            .map(|dir| dir.join("Frameworks"))
            .filter(|dir| dir.is_dir())
    };
    if let Some(dir) = frameworks {
        let lib = dir.join("libonnxruntime.dylib");
        ensure!(lib.is_file(), "安装包缺少推理运行库");
        ort::init_from(lib.to_string_lossy()).commit()?;
    }
    Ok(())
}

/// Gives memory that was freed back to the system at once.
pub fn return_memory() {
    extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    }
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

pub fn permission(camera: bool, request: bool) -> Result<()> {
    if unsafe { sp_permission(camera, request) } {
        return Ok(());
    }
    Err(anyhow!(if camera {
        "请在系统设置 → 隐私与安全性 → 摄像头中允许 StudyPal。"
    } else {
        "请在系统设置 → 隐私与安全性 → 麦克风中允许 StudyPal。"
    }))
}

pub(super) fn owned_text(p: *mut c_char) -> Option<String> {
    let p = NonNull::new(p)?;
    let text = unsafe { CStr::from_ptr(p.as_ptr()).to_string_lossy().into_owned() };
    unsafe { sp_free(p.as_ptr().cast()) };
    Some(text)
}

#[derive(serde::Deserialize)]
struct Device {
    name: String,
    id: String,
}
fn devices() -> Result<Vec<Device>> {
    let mut list: Vec<Device> =
        serde_json::from_str(&owned_text(unsafe { sp_devices() }).context("无法列出摄像头")?)?;
    let mut counts = std::collections::HashMap::new();
    for d in &list {
        *counts.entry(d.name.clone()).or_insert(0) += 1;
    }
    for d in &mut list {
        if counts[&d.name] > 1 {
            d.name = format!("{} ({})", d.name, d.id);
        }
    }
    Ok(list)
}
pub fn camera_names() -> Result<Vec<String>> {
    Ok(devices()?.into_iter().map(|d| d.name).collect())
}
fn find(selected: &str) -> Result<Device> {
    let mut list = devices()?;
    let index = if selected.is_empty() {
        list.iter()
            .position(|d| d.name.contains("C920"))
            .or((!list.is_empty()).then_some(0))
    } else {
        list.iter().position(|d| d.name == selected)
    }
    .context("找不到所选摄像头")?;
    Ok(list.swap_remove(index))
}
pub fn camera_modes(selected: &str) -> Result<Vec<(i32, i32, f64)>> {
    let id = CString::new(find(selected)?.id)?;
    let modes = owned_text(unsafe { sp_modes(id.as_ptr()) }).context("找不到所选摄像头")?;
    Ok(serde_json::from_str(&modes)?)
}
pub struct LiveCamera(NonNull<c_void>);
impl Drop for LiveCamera {
    fn drop(&mut self) {
        unsafe {
            sp_close(self.0.as_ptr());
        }
    }
}
pub enum Capture {
    Live(LiveCamera),
    Replay(videoio::VideoCapture),
}
pub fn open_camera(selected: &str, size: Option<(i32, i32)>) -> Result<(Capture, String)> {
    permission(
        true,
        std::env::args().nth(1).as_deref() != Some("--sensors"),
    )?;
    let device = find(selected)?;
    let (width, height) = size.unwrap_or_default();
    let id = CString::new(device.id.as_str())?;
    let ptr =
        NonNull::new(unsafe { sp_open(id.as_ptr(), width, height) }).context("无法打开摄像头")?;
    Ok((Capture::Live(LiveCamera(ptr)), device.name))
}
impl Capture {
    pub fn read(&mut self, frame: &mut Mat) -> Result<bool> {
        match self {
            Self::Replay(cap) => Ok(cap.read(frame)?),
            Self::Live(cam) => {
                let (mut w, mut h) = (0, 0);
                let ptr = unsafe { sp_read(cam.0.as_ptr(), &mut w, &mut h) };
                let Some(ptr) = NonNull::new(ptr) else {
                    return Ok(false);
                };
                // Native code allocates one tightly packed BGRA image, independent of AVFoundation's pool.
                let bytes = unsafe {
                    std::slice::from_raw_parts(ptr.as_ptr(), w as usize * h as usize * 4)
                };
                let result = (|| -> opencv::Result<()> {
                    let data = Mat::from_slice(bytes)?;
                    imgproc::cvt_color_def(&data.reshape(4, h)?, frame, imgproc::COLOR_BGRA2BGR)
                })();
                unsafe { sp_free(ptr.as_ptr().cast()) };
                result?;
                Ok(true)
            }
        }
    }
    pub fn set(&mut self, prop: i32, value: f64) -> Result<bool> {
        match self {
            Self::Replay(cap) => Ok(cap.set(prop, value)?),
            Self::Live(_) => Ok(false),
        }
    }
}
