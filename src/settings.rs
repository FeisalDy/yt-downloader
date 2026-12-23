use std::fs::{self, File};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::{io, process};

use serde::{Deserialize, Serialize};

use crate::engine::{Format, Quality};
use crate::storage;

pub const DOWNLOADS_AT_ONCE: RangeInclusive<usize> = 1..=5;

/// What the user chose, as it is stored on disk.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Choices {
    /// Missing until the user chooses one.
    folder: Option<PathBuf>,
    format: Format,
    quality: Quality,
    downloads_at_once: usize,
    quit_on_close: bool,
    notify_finished: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            folder: None,
            format: Format::Video,
            quality: Quality::P1080,
            downloads_at_once: *DOWNLOADS_AT_ONCE.start(),
            quit_on_close: false,
            notify_finished: true,
        }
    }
}

/// The user's settings, saved on every change.
pub struct Settings {
    file: PathBuf,
    default_folder: PathBuf,
    choices: Choices,
}

impl Settings {
    /// Reads the settings from the `data` folder.
    pub fn load(data: &Path, default_folder: PathBuf) -> Self {
        let file = data.join("settings.json");
        let mut choices: Choices = storage::read(&file);
        // the file can be edited by hand, and with a limit of 0 nothing would ever start
        choices.downloads_at_once =
            choices.downloads_at_once.clamp(*DOWNLOADS_AT_ONCE.start(), *DOWNLOADS_AT_ONCE.end());
        Self { file, default_folder, choices }
    }

    pub fn folder(&self) -> &Path {
        self.choices.folder.as_deref().unwrap_or(&self.default_folder)
    }

    pub fn default_folder(&self) -> &Path {
        &self.default_folder
    }

    pub fn format(&self) -> Format {
        self.choices.format
    }

    pub fn quality(&self) -> Quality {
        self.choices.quality
    }

    pub fn downloads_at_once(&self) -> usize {
        self.choices.downloads_at_once
    }

    pub fn quit_on_close(&self) -> bool {
        self.choices.quit_on_close
    }

    pub fn notify_finished(&self) -> bool {
        self.choices.notify_finished
    }

    /// Fails, and keeps the current folder, if files cannot be saved in the new one.
    pub fn set_folder(&mut self, folder: PathBuf) -> io::Result<()> {
        // JSON cannot hold such a name, so nothing could be saved any more
        if folder.to_str().is_none() {
            return Err(io::Error::new(io::ErrorKind::InvalidFilename, "the name is not valid UTF-8"));
        }
        check_writable(&folder)?;
        self.change(|choices| choices.folder = Some(folder));
        Ok(())
    }

    pub fn set_format(&mut self, format: Format) {
        self.change(|choices| choices.format = format);
    }

    pub fn set_quality(&mut self, quality: Quality) {
        self.change(|choices| choices.quality = quality);
    }

    pub fn set_downloads_at_once(&mut self, limit: usize) {
        self.change(|choices| choices.downloads_at_once = limit);
    }

    pub fn set_quit_on_close(&mut self, quit: bool) {
        self.change(|choices| choices.quit_on_close = quit);
    }

    pub fn set_notify_finished(&mut self, notify: bool) {
        self.change(|choices| choices.notify_finished = notify);
    }

    fn change(&mut self, change: impl FnOnce(&mut Choices)) {
        change(&mut self.choices);
        storage::save(&self.file, &self.choices);
    }
}

/// Permissions alone do not tell, for example on a read-only disk.
fn check_writable(folder: &Path) -> io::Result<()> {
    let probe = folder.join(format!(".yt-downloader-{}", process::id()));
    File::create_new(&probe)?;
    fs::remove_file(probe)
}
