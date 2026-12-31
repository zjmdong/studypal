//! Starts the downloaded installer, as the plugin does on Windows.
use super::{Error, Result, Update};
use std::path::{Path, PathBuf};

pub const TARGET: &str = "windows-x86_64";
/// Passive, over the present version, and open the app again: what earlier versions pass too.
const ARGUMENTS: &str = "/P /UPDATE /R";
const FOLDER: &str = "StudyPal-update-";

pub fn bundle_of(program: &Path) -> Result<PathBuf> {
    Ok(program.to_path_buf())
}

impl Update {
    /// Returns once Windows has started the installer, which means that the person agreed to it.
    /// The interface then quits as usual; the installer waits for that or closes it.
    pub(super) fn install_inner(&self, bytes: &[u8]) -> Result<()> {
        start(&save(&std::env::temp_dir(), &self.version, bytes)?)
    }
}

/// Writes the installer into a new folder of its own, and removes those of earlier updates.
fn save(temp: &Path, version: &str, bytes: &[u8]) -> Result<PathBuf> {
    if !bytes.starts_with(b"MZ") {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the package is not an installer",
        )));
    }
    for entry in std::fs::read_dir(temp)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with(FOLDER) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let folder = tempfile::Builder::new().prefix(FOLDER).tempdir_in(temp)?;
    let file = folder
        .path()
        .join(format!("StudyPal_{version}_x64-setup.exe"));
    std::fs::write(&file, bytes)?;
    // The installer runs from there after this program has ended.
    let _ = folder.keep();
    Ok(file)
}

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.as_ref().encode_wide().chain([0]).collect()
}

fn start(installer: &Path) -> Result<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW};
    let (verb, file, arguments) = (wide("open"), wide(installer), wide(ARGUMENTS));
    // SAFETY: the strings are NUL-terminated and live until the call returns.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            arguments.as_ptr(),
            std::ptr::null(),
            SW_SHOW,
        )
    } as isize;
    if code > 32 {
        return Ok(());
    }
    // The codes that matter are those of Windows itself. 5 is also a "no" to the question for
    // administrator rights.
    Err(Error::Io(match code {
        2 | 3 | 5 | 8 | 11 => std::io::Error::from_raw_os_error(code as i32),
        _ => std::io::Error::other(format!("ShellExecuteW failed with code {code}")),
    }))
}

#[cfg(test)]
mod tests {
    use crate::tests::{release, updater};

    #[test]
    fn an_installer_gets_a_folder_of_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let other = temp.path().join("StudyPal");
        std::fs::create_dir(&other).unwrap();
        let first = super::save(temp.path(), "1.0.0", b"MZ first").unwrap();
        assert!(first.ends_with("StudyPal_1.0.0_x64-setup.exe"));
        let second = super::save(temp.path(), "1.1.0", b"MZ second").unwrap();
        assert_eq!(std::fs::read(&second).unwrap(), b"MZ second");
        assert!(!first.exists() && other.exists());
    }

    #[test]
    fn only_a_program_is_started() {
        let temp = tempfile::tempdir().unwrap();
        assert!(super::save(temp.path(), "1.0.0", b"PK").is_err());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
        let missing = super::start(&temp.path().join("missing.exe"));
        assert!(matches!(missing, Err(crate::Error::Io(e)) if e.raw_os_error() == Some(2)));
        // The package of the shared tests is verified, but it is no program.
        let app = std::path::Path::new("studypal.exe");
        let update = updater("1.0.0", app).update_from(release("2.0.0", super::TARGET));
        assert!(update.unwrap().unwrap().install(b"test").is_err());
    }
}
