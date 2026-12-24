use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::{env, io, thread};

use serde::{Deserialize, Serialize};

use crate::platform::process;
use crate::storage;

const BETWEEN_CHECKS: Duration = Duration::from_secs(24 * 60 * 60);
// a check that failed, for example offline, is repeated after this
const BETWEEN_TRIES: Duration = Duration::from_secs(60 * 60);
const FOLDER: &str = "yt-dlp";
const PROGRAM: &str = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };

/// The yt-dlp that Downloads run: the one that came with the app, until an update succeeds.
///
/// A running yt-dlp keeps reading its own file, so an update never replaces one. Each version has
/// its own folder instead, named after it.
pub struct YtDlp {
    shipped: Arc<PathBuf>,
    folder: PathBuf,
    /// The newest is last. Earlier ones are there only while Downloads use them.
    updated: Mutex<Vec<Arc<PathBuf>>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Checked {
    at: Option<SystemTime>,
}

impl YtDlp {
    /// Finds the updated copy in the `data` folder. Has to be called before any Download starts,
    /// because it removes older copies.
    pub fn load(data: &Path, shipped: PathBuf) -> Self {
        let folder = data.join(FOLDER);
        let mut versions: Vec<_> = fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_str().is_some_and(is_version))
            .map(|entry| Arc::new(entry.path().join(PROGRAM)))
            .filter(|program| program.is_file())
            .collect();
        versions.sort();
        remove_unused(&mut versions);
        Self { shipped: Arc::new(shipped), folder, updated: Mutex::new(versions) }
    }

    /// What to run now. It stays on disk for as long as the result is held.
    pub fn current(&self) -> Arc<PathBuf> {
        self.updated.lock().unwrap().last().unwrap_or(&self.shipped).clone()
    }

    /// Goes back to the shipped version if the updated copy no longer runs, because such a copy
    /// could not update itself either.
    pub fn discard_if_broken(&self) {
        let program = self.current();
        if program == self.shipped {
            return;
        }
        if let Err(e) = version(&program) {
            eprintln!("going back to the shipped yt-dlp: {e}");
            self.updated.lock().unwrap().retain(|updated| *updated != program);
            if let Some(folder) = program.parent() {
                let _ = fs::remove_dir_all(folder);
            }
        }
    }

    pub fn keep_updated(&self) -> ! {
        self.discard_if_broken();
        loop {
            self.update_if_due(SystemTime::now());
            // short enough that time spent suspended, which does not count, hardly delays a check
            thread::sleep(BETWEEN_TRIES);
        }
    }

    /// Updates if the last check was a day ago. On any failure the current version stays.
    pub fn update_if_due(&self, now: SystemTime) {
        let file = self.folder.join("checked.json");
        let checked: Checked = storage::read(&file);
        // a time in the future means the clock was changed
        let recent = |at| now.duration_since(at).is_ok_and(|passed| passed < BETWEEN_CHECKS);
        if checked.at.is_some_and(recent) {
            return;
        }

        let staging = self.folder.join("new");
        match self.update(&staging) {
            Ok(()) => storage::save(&file, &Checked { at: Some(now) }),
            Err(e) => eprintln!("cannot update yt-dlp: {e}"),
        }
        let _ = fs::remove_dir_all(staging);
    }

    /// Updates a copy and starts using it if it works. A broken one is no error, because trying
    /// again soon would only fetch the same one.
    fn update(&self, staging: &Path) -> io::Result<()> {
        // quitting can have cut off an earlier update
        let _ = fs::remove_dir_all(staging);
        fs::create_dir_all(staging)?;
        let program = staging.join(PROGRAM);
        fs::copy(&*self.current(), &program)?;
        process::make_executable(&program)?;

        // yt-dlp compares the checksum of what it fetched itself
        run(&program, &["--ignore-config", "--update-to", "nightly"])?;
        let version = match version(&program) {
            Ok(version) => version,
            Err(e) => {
                eprintln!("the updated yt-dlp is broken: {e}");
                return Ok(());
            }
        };

        let folder = self.folder.join(&version);
        let installed = Arc::new(folder.join(PROGRAM));
        let mut updated = self.updated.lock().unwrap();
        if updated.contains(&installed) {
            return Ok(());
        }
        // or a power cut could leave an empty file under the final name
        // Windows only does this for a file that is open for writing, but Linux would then refuse to run it
        OpenOptions::new().read(true).write(cfg!(windows)).open(&program)?.sync_all()?;
        // on Windows yt-dlp leaves the version it replaced
        let _ = fs::remove_file(staging.join(format!("{PROGRAM}.old")));
        storage::retried(|| fs::rename(staging, &folder))?;
        updated.push(installed);
        remove_unused(&mut updated);
        Ok(())
    }
}

/// The yt-dlp that came with the app, or the first one on the `PATH` if the app is not installed.
pub fn shipped() -> PathBuf {
    env::split_paths(&search_path())
        .map(|folder| folder.join(PROGRAM))
        .find(|file| file.is_file())
        .unwrap_or_else(|| PROGRAM.into())
}

/// The `PATH` with the app's own folder first, where the package puts yt-dlp and Deno.
pub fn search_path() -> OsString {
    let path = env::var_os("PATH").unwrap_or_default();
    let own = env::current_exe().ok().and_then(|app| app.parent().map(Path::to_owned));
    env::join_paths(own.into_iter().chain(env::split_paths(&path))).unwrap_or(path)
}

/// Removes all but the newest version and those that Downloads still use.
fn remove_unused(versions: &mut Vec<Arc<PathBuf>>) {
    let newest = versions.last().cloned();
    versions.retain(|program| {
        let used = newest.as_ref() == Some(program) || Arc::strong_count(program) > 1;
        if !used && let Some(folder) = program.parent() {
            let _ = fs::remove_dir_all(folder);
        }
        used
    });
}

/// Fails if the program does not work.
fn version(program: &Path) -> io::Result<String> {
    let printed = run(program, &["--ignore-config", "--version"])?;
    if is_version(&printed) { Ok(printed) } else { Err(io::Error::other(format!("its version is {printed:?}"))) }
}

/// Versions are dates, such as 2026.12.22.232701, so they sort as text.
fn is_version(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Quitting stops it.
fn run(program: &Path, args: &[&str]) -> io::Result<String> {
    let output = process::output(Command::new(program).args(args).stdin(Stdio::null()))?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!("{}: {}", output.status, errors.trim())));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
