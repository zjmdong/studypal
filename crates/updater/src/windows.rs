//! The Windows part. Starting the downloaded installer comes with the installer itself.
use super::{Error, Result, Update};
use std::path::{Path, PathBuf};

pub const TARGET: &str = "windows-x86_64";

pub fn bundle_of(program: &Path) -> Result<PathBuf> {
    Ok(program.to_path_buf())
}

impl Update {
    pub(super) fn install_inner(&self, _bytes: &[u8]) -> Result<()> {
        Err(Error::Io(std::io::ErrorKind::Unsupported.into()))
    }
}
