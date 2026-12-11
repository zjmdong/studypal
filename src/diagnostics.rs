//! The diagnostic log: what each part of StudyPal did and how hard the computer worked.
//!
//! It never records what was said, written, shown or typed: no questions, answers,
//! transcripts, prompts, page images, file names, service addresses or keys. Callers
//! pass events, timings, counts, device names and error categories only.
use std::{
    fmt::{Display, Write as _},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const FILE: &str = "studypal.log";
const PREVIOUS: &str = "studypal-previous.log";
/// Enough for days of use; a runaway loop cannot fill the disk.
const LIMIT: u64 = 8 << 20;
/// Seconds between performance samples.
const SAMPLE_PERIOD: u64 = 15;

struct Log {
    dir: Option<PathBuf>,
    file: Option<fs::File>,
    /// Lines from before the log folder is known.
    pending: Vec<String>,
    written: u64,
}
static LOG: Mutex<Log> = Mutex::new(Log {
    dir: None,
    file: None,
    pending: Vec::new(),
    written: 0,
});
static START: OnceLock<Instant> = OnceLock::new();
static PERF: Mutex<Perf> = Mutex::new(Perf {
    samples: 0,
    cpu_sum: 0.,
    cpu_max: 0.,
    memory_max: 0,
    last: String::new(),
});

/// Writes one line for `module`. Messages are cut to one short line.
pub fn record(module: &str, message: impl Display) {
    let start = *START.get_or_init(Instant::now);
    let mut text = scrub(&message.to_string());
    if text.chars().count() > 300 {
        text = text.chars().take(300).collect::<String>() + "…";
    }
    let line = format!(
        "{} +{:.1}s [{module}] {text}\n",
        utc(SystemTime::now()),
        start.elapsed().as_secs_f64()
    );
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    if log.written > LIMIT {
        return;
    }
    log.written += line.len() as u64;
    let full = log.written > LIMIT;
    let log = &mut *log;
    match &mut log.file {
        Some(file) => {
            let _ = file.write_all(line.as_bytes());
            if full {
                let _ = file.write_all(b"[log] size limit reached, later lines are dropped\n");
            }
        }
        None if log.pending.len() < 500 => log.pending.push(line),
        None => {}
    }
}

/// Removes service addresses and anything shaped like a key, in case an error repeats them.
fn scrub(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if word.contains("://") || word.contains("www.") {
                "<address>"
            } else if bare.starts_with("sk-")
                || (bare.len() >= 24
                    && bare
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            {
                "<key>"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[macro_export]
macro_rules! diag {
    ($module:expr, $($arg:tt)*) => {
        $crate::diagnostics::record($module, format_args!($($arg)*))
    };
}

/// Opens this launch's log and keeps the previous launch's beside it.
pub fn init(app: &AppHandle) {
    START.get_or_init(Instant::now);
    // A smoke test logs into its own folder, leaving the installed app's log alone.
    let dir = match crate::test_mode::data_dir() {
        Some(test) => test.join("logs"),
        None => match app.path().app_log_dir() {
            Ok(dir) => dir,
            Err(_) => return,
        },
    };
    let _ = fs::create_dir_all(&dir);
    let _ = fs::rename(dir.join(FILE), dir.join(PREVIOUS));
    let file = fs::File::create(dir.join(FILE)).ok();
    {
        let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
        log.file = file;
        log.dir = Some(dir);
        let pending = std::mem::take(&mut log.pending);
        if let Some(file) = &mut log.file {
            for line in pending {
                let _ = file.write_all(line.as_bytes());
            }
        }
    }
    let version = app.package_info().version.to_string();
    record(
        "app",
        format_args!(
            "StudyPal {version} started on {} {} ({}), {} logical cores, {} MB memory",
            sysinfo::System::name().unwrap_or_default(),
            sysinfo::System::os_version().unwrap_or_default(),
            std::env::consts::ARCH,
            cores(),
            total_memory() >> 20,
        ),
    );
    std::thread::spawn(sample_forever);
}

fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn total_memory() -> u64 {
    sysinfo::System::new().map_or(0, |mut system| {
        system.refresh_memory();
        system.total_memory()
    })
}

/// UTC time with milliseconds, without a date library.
fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (days, secs) = ((since.as_secs() / 86400) as i64, since.as_secs() % 86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60,
        since.subsec_millis()
    )
}

struct Perf {
    samples: u32,
    cpu_sum: f64,
    cpu_max: f64,
    memory_max: u64,
    last: String,
}

/// Which part of StudyPal a process is.
fn role(process: &sysinfo::Process, own: sysinfo::Pid, exe: &str) -> &'static str {
    let name = process.name().to_string_lossy().to_lowercase();
    if process.pid() == own {
        "app"
    } else if name == exe {
        "sensors"
    } else if name.contains("webview") || name.contains("webkit") || name.contains("webcontent") {
        "webview"
    } else {
        "other"
    }
}

/// Logs StudyPal's CPU and memory, its own process and everything it started.
fn sample_forever() {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let Ok(own) = sysinfo::get_current_pid() else {
        return;
    };
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let Ok(mut system) = System::new() else {
        return;
    };
    let kind = ProcessRefreshKind::nothing().with_cpu().with_memory();
    let cores = cores() as f64;
    // CPU use is measured between two refreshes.
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    loop {
        std::thread::sleep(Duration::from_secs(SAMPLE_PERIOD));
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let mut family = vec![own];
        let mut i = 0;
        while i < family.len() {
            let parent = family[i];
            family.extend(
                system
                    .processes()
                    .values()
                    .filter(|p| p.parent() == Some(parent))
                    .map(|p| p.pid()),
            );
            i += 1;
        }
        let mut parts: Vec<(&str, f64, u64)> = Vec::new();
        for pid in family {
            let Some(process) = system.process(pid) else {
                continue;
            };
            let name = role(process, own, &exe);
            let cpu = f64::from(process.cpu_usage()) / cores;
            match parts.iter_mut().find(|p| p.0 == name) {
                Some(part) => {
                    part.1 += cpu;
                    part.2 += process.memory();
                }
                None => parts.push((name, cpu, process.memory())),
            }
        }
        let cpu: f64 = parts.iter().map(|p| p.1).sum();
        let memory: u64 = parts.iter().map(|p| p.2).sum();
        let mut line = format!("cpu {cpu:.1}% memory {} MB (", memory >> 20);
        for (k, (name, cpu, memory)) in parts.iter().enumerate() {
            let sep = if k == 0 { "" } else { ", " };
            let _ = write!(line, "{sep}{name} {cpu:.1}% {} MB", memory >> 20);
        }
        line.push(')');
        {
            let mut perf = PERF.lock().unwrap_or_else(|e| e.into_inner());
            perf.samples += 1;
            perf.cpu_sum += cpu;
            perf.cpu_max = perf.cpu_max.max(cpu);
            perf.memory_max = perf.memory_max.max(memory);
            perf.last.clone_from(&line);
        }
        record("perf", line);
    }
}

fn system_report(app: &AppHandle, settings: &str) -> String {
    use sysinfo::{CpuRefreshKind, RefreshKind, System};
    let brand =
        System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()))
            .ok()
            .and_then(|s| s.cpus().first().map(|c| c.brand().trim().to_owned()))
            .unwrap_or_default();
    let perf = PERF.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = String::new();
    let _ = writeln!(out, "StudyPal {}", app.package_info().version);
    let _ = writeln!(out, "Exported {}", utc(SystemTime::now()));
    let _ = writeln!(
        out,
        "System {} {} (kernel {}, {})",
        System::name().unwrap_or_default(),
        System::os_version().unwrap_or_default(),
        System::kernel_version().unwrap_or_default(),
        std::env::consts::ARCH
    );
    let _ = writeln!(out, "Processor {brand}, {} logical cores", cores());
    let _ = writeln!(out, "Memory {} MB", total_memory() >> 20);
    let uptime = START.get().map_or(0, |s| s.elapsed().as_secs());
    let _ = writeln!(out, "Running for {} min", uptime / 60);
    if perf.samples > 0 {
        let _ = writeln!(
            out,
            "CPU average {:.1}%, peak {:.1}% over {} samples; peak memory {} MB",
            perf.cpu_sum / f64::from(perf.samples),
            perf.cpu_max,
            perf.samples,
            perf.memory_max >> 20
        );
        let _ = writeln!(out, "Latest: {}", perf.last);
    }
    let _ = writeln!(out, "\nSettings\n{settings}");
    out
}

fn write_zip(path: &Path, dir: Option<&Path>, report: &str) -> anyhow::Result<()> {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(fs::File::create(path)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("system.txt", options)?;
    zip.write_all(report.as_bytes())?;
    if let Some(dir) = dir {
        for name in [FILE, PREVIOUS] {
            if let Ok(bytes) = fs::read(dir.join(name)) {
                zip.start_file(name, options)?;
                zip.write_all(&bytes)?;
            }
        }
    }
    zip.finish()?;
    Ok(())
}

/// Shows the file selected in Explorer or Finder.
fn reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()?;
    Ok(())
}

/// Lines from the interface, such as script errors. The interface sends fixed texts only.
#[tauri::command]
pub fn diag_log(module: String, message: String) {
    let module: String = module
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    record(&format!("ui-{module}"), message);
}

/// Packs the logs into a zip in Downloads and shows it. Returns the zip's path.
#[tauri::command]
pub async fn export_diagnostics(app: AppHandle, settings: String) -> Result<String, String> {
    record("app", "diagnostic log exported");
    let report = system_report(&app, &settings);
    let dir = LOG.lock().unwrap_or_else(|e| e.into_inner()).dir.clone();
    let folder = app
        .path()
        .download_dir()
        .or_else(|_| app.path().desktop_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    let stamp: String = utc(SystemTime::now())
        .chars()
        .filter(char::is_ascii_digit)
        .take(14)
        .collect();
    let path = folder.join(format!(
        "StudyPal-diagnostics-{}-{}.zip",
        &stamp[..8],
        &stamp[8..]
    ));
    let target = path.clone();
    tauri::async_runtime::spawn_blocking(move || write_zip(&target, dir.as_deref(), &report))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("无法导出诊断日志：{e}"))?;
    let _ = reveal(&path);
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_addresses_and_keys() {
        assert_eq!(
            scrub("error sending request for url (https://api.example.com/v1/chat)\nstatus 401"),
            "error sending request for url <address> status 401"
        );
        assert_eq!(scrub("bad key sk-abc123: denied"), "bad key <key> denied");
        assert_eq!(
            scrub("token AbCdEfGhIjKlMnOpQrStUvWxYz012345"),
            "token <key>"
        );
        assert_eq!(
            scrub("camera C15-5000D 1920x1080"),
            "camera C15-5000D 1920x1080"
        );
    }

    #[test]
    fn utc_dates() {
        let at = |s: u64| utc(UNIX_EPOCH + Duration::from_millis(s));
        assert_eq!(at(0), "1970-01-01 00:00:00.000Z");
        assert_eq!(at(951_782_400_000), "2000-02-29 00:00:00.000Z");
        assert_eq!(at(1_796_818_245_123), "2026-12-09 12:10:45.123Z");
    }
}
