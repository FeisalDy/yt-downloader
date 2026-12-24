use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::storage;

// the same as in the application menu; the desktop skips it once the app is uninstalled
const ENTRY: &str = include_str!("../../packaging/yt-downloader.desktop");
// how desktops turn an entry off without removing it
const TURNED_OFF: [&str; 2] = ["Hidden=true", "X-GNOME-Autostart-enabled=false"];

/// Whether the desktop starts the app at login. Kept only as the desktop's own autostart entry,
/// because the user can also change that in the desktop's settings.
pub struct Autostart {
    file: PathBuf,
}

impl Autostart {
    /// `config` is the user's folder for the settings of all apps.
    pub fn new(config: &Path) -> Self {
        Self { file: config.join("autostart/yt-downloader.desktop") }
    }

    pub fn is_on(&self) -> bool {
        fs::read_to_string(&self.file)
            .is_ok_and(|entry| !entry.lines().any(|line| TURNED_OFF.contains(&line.trim())))
    }

    pub fn set(&self, on: bool) {
        let changed = if on { storage::write(&self.file, ENTRY.as_bytes()) } else { fs::remove_file(&self.file) };
        if let Err(e) = changed
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("cannot change {}: {e}", self.file.display());
        }
    }
}
