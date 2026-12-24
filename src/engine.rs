use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use std::{mem, thread};

use serde::{Deserialize, Serialize};

use crate::platform::process::{self, Group};
use crate::storage;
use crate::yt_dlp::{self, YtDlp};

const ADULT_AGE: u32 = 18;
/// Keeps a title such as "NUL" from being the name of a device on Windows.
const NAME_PREFIX: &str = "_";
const RETRY_DELAYS: [Duration; 3] =
    [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// An MP4.
    #[default]
    Video,
    /// An M4A.
    Audio,
}

/// The highest resolution a video may have.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Quality {
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "best")]
    Best,
}

impl Quality {
    /// What yt-dlp may choose from.
    fn selector(self) -> String {
        let filter = match self {
            // bounding both sides also keeps out 1440p ultrawide videos, which are under 1080 pixels high
            Self::P720 => "[width<=?1280][height<=?1280]",
            Self::P1080 => "[width<=?1920][height<=?1920]",
            // does not fit in MP4
            Self::Best => "[vcodec!^=?vp8]",
        };
        format!("bv*{filter}+ba/b{filter}")
    }

    /// What yt-dlp prefers, the most important first.
    fn preference(self) -> &'static str {
        match self {
            Self::P720 => "lang,res:720,vcodec:h264,acodec:aac",
            Self::P1080 => "lang,res:1080,vcodec:h264,acodec:aac",
            Self::Best => "lang,res,vcodec:h264,acodec:aac",
        }
    }
}

/// What becomes known about a Download while it is active.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Started,
    Title(String),
    /// A small PNG.
    Thumbnail(Vec<u8>),
    /// Percentage of the whole Download, for an MP4 its video and audio together.
    Progress(u8),
}

/// Every running yt-dlp.
static RUNNING: Mutex<Vec<Group>> = Mutex::new(Vec::new());

/// Held so that one Download does not remove the shared folder while another creates its own in it.
static CHANGING_PARTIALS: Mutex<()> = Mutex::new(());

/// Stops all engine processes because the app is quitting. Partial files stay for the next start.
pub fn stop_for_quit() {
    let running = RUNNING.lock().unwrap();
    for group in running.iter() {
        group.stop();
    }
    // never unlocked, or `download` would take this for a failure and remove the partial file
    mem::forget(running);
}

/// Cancels one Download from any thread, before or while it runs.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<(Mutex<CancelState>, Condvar)>);

#[derive(Debug, Default)]
struct CancelState {
    cancelled: bool,
    running: Option<Group>,
}

impl Cancel {
    pub fn cancel(&self) {
        let (state, changed) = &*self.0;
        let mut state = state.lock().unwrap();
        state.cancelled = true;
        if let Some(group) = &state.running {
            group.stop();
        }
        changed.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.0.lock().unwrap().cancelled
    }

    /// Starts yt-dlp so that it can be cancelled, together with whatever it starts.
    fn spawn(&self, command: &mut Command) -> Result<(Child, Group), Failure> {
        let mut running = RUNNING.lock().unwrap();
        let mut state = self.0.0.lock().unwrap();
        if state.cancelled {
            return Err(Failure::CANCELLED);
        }
        let (child, group) = Group::spawn(command).map_err(|e| {
            eprintln!("cannot run yt-dlp: {e}");
            Failure::permanent("yt-dlp cannot be started")
        })?;
        running.push(group.clone());
        state.running = Some(group.clone());
        Ok((child, group))
    }

    /// Has to be called before waiting for the process, after which its group must not be stopped.
    fn forget(&self, group: &Group) {
        RUNNING.lock().unwrap().retain(|running| running != group);
        self.0.0.lock().unwrap().running = None;
    }

    /// Waits, but not longer than until cancelled.
    fn sleep(&self, duration: Duration) {
        let (state, changed) = &*self.0;
        let _ = changed.wait_timeout_while(state.lock().unwrap(), duration, |s| !s.cancelled);
    }
}

#[derive(Debug, PartialEq)]
struct Failure {
    reason: &'static str,
    /// Whether trying again could help.
    temporary: bool,
}

impl Failure {
    const CANCELLED: Self = Self::permanent("Cancelled");
    const LIVE: Self = Self::permanent("Live and upcoming videos cannot be downloaded");
    const OFFLINE: Self = Self::temporary("No internet connection");
    const AGE_RESTRICTED: Self = Self::permanent("This video is age-restricted");
    const DISK_FULL: Self = Self::permanent("The disk is full");
    const NOT_WRITABLE: Self = Self::permanent("The download folder cannot be written to");

    const fn permanent(reason: &'static str) -> Self {
        Self { reason, temporary: false }
    }

    const fn temporary(reason: &'static str) -> Self {
        Self { reason, temporary: true }
    }

    /// Finds the plain reason in what yt-dlp or the system reported.
    fn from_output(output: &str) -> Self {
        // warnings mention causes that did not make it fail
        let errors: Vec<_> = output.lines().filter(|line| line.starts_with("ERROR:")).collect();
        let error = if errors.is_empty() { output.to_owned() } else { errors.join("\n") };
        let error = error.to_lowercase();
        let has = |texts: &[&str]| texts.iter().any(|text| error.contains(text));

        if has(&["private video"]) {
            Self::permanent("This video is private")
        } else if has(&["channel's members", "members-only"]) {
            Self::permanent("This video is for channel members only")
        } else if has(&["confirm your age", "age-restricted"]) {
            Self::AGE_RESTRICTED
        } else if has(&["live event will begin", "premieres in", "premiere will begin"]) {
            Self::LIVE
        } else if has(&["in your country"]) {
            Self::permanent("This video is not available in your country")
        } else if has(&["video is unavailable", "video unavailable", "video is not available",
            "recording is not available", "has been removed", "been terminated"])
        {
            Self::permanent("This video is unavailable")
        } else if has(&["no space left", "winerror 112]"]) {
            Self::DISK_FULL
        } else if has(&["permission denied", "read-only file system", "winerror 5]"]) {
            Self::NOT_WRITABLE
        } else if has(&["not a bot"]) {
            Self::temporary("YouTube is refusing downloads right now")
        } else if has(&["failed to resolve", "network is unreachable", "no route to host",
            "connection refused", "connection reset", "timed out",
            // the same on Windows, which describes them in the user's language
            "winerror 10051]", "winerror 10054]", "winerror 10060]", "winerror 10061]", "winerror 10065]"])
        {
            Self::OFFLINE
        } else {
            Self::temporary("Something went wrong")
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        eprintln!("{error}");
        // the text is in the user's language on Windows
        match error.kind() {
            io::ErrorKind::StorageFull => Self::DISK_FULL,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::NOT_WRITABLE,
            _ => Self::from_output(&error.to_string()),
        }
    }
}

struct Fetched {
    file: PathBuf,
    /// What to call it, without extension.
    name: String,
}

/// Saves one video as an MP4 or M4A in `folder` and returns the finished file, or a plain reason why not.
/// Audio ignores `quality`. Continues from the partial file if the app quit or was offline during an earlier run.
pub fn download(
    yt_dlp: &YtDlp,
    video_id: &str,
    folder: &Path,
    format: Format,
    quality: Quality,
    cancel: &Cancel,
    mut on_event: impl FnMut(Event),
) -> Result<PathBuf, String> {
    let partial = partials(folder).join(partial_name(video_id, format));

    let result = with_retries(&RETRY_DELAYS, cancel, || {
        on_event(Event::Started);
        create_partial(&partial)?;
        let fetched = fetch(yt_dlp, video_id, &partial, format, quality, cancel, &mut on_event)?;
        Ok(publish(&fetched, folder)?)
    });

    if !keeps_partial(&result) {
        remove_partial(folder, video_id, format);
    }
    result.map_err(|failure| failure.reason.to_owned())
}

/// Other failures could come from the partial file itself, so those start over.
fn keeps_partial<T>(result: &Result<T, Failure>) -> bool {
    matches!(result, Err(failure) if *failure == Failure::OFFLINE)
}

/// Inside the folder, so that a finished file can be renamed into place.
fn partials(folder: &Path) -> PathBuf {
    folder.join(".partial")
}

/// Both formats of a video can be downloading at once, so each has its own partial file.
pub fn partial_name(video_id: &str, format: Format) -> String {
    match format {
        Format::Video => video_id.to_owned(),
        // a video id never has a dot
        Format::Audio => format!("{video_id}.m4a"),
    }
}

pub fn has_partial(folder: &Path, video_id: &str, format: Format) -> bool {
    partials(folder).join(partial_name(video_id, format)).exists()
}

fn create_partial(partial: &Path) -> io::Result<()> {
    let _changing = CHANGING_PARTIALS.lock().unwrap();
    fs::create_dir_all(partial)
}

pub fn remove_partial(folder: &Path, video_id: &str, format: Format) {
    remove_partial_named(folder, &partial_name(video_id, format));
}

fn remove_partial_named(folder: &Path, name: &str) {
    let partials = partials(folder);
    let _ = storage::retried(|| fs::remove_dir_all(partials.join(name)));
    let _changing = CHANGING_PARTIALS.lock().unwrap();
    // fails while other Downloads have partial files
    let _ = fs::remove_dir(partials);
}

/// `keep` is asked with each `partial_name`.
pub fn remove_partials_except(folder: &Path, keep: impl Fn(&str) -> bool) {
    let Ok(entries) = fs::read_dir(partials(folder)) else {
        return;
    };
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str()
            && !keep(name)
        {
            remove_partial_named(folder, name);
        }
    }
}

fn with_retries<T>(
    delays: &[Duration],
    cancel: &Cancel,
    mut attempt: impl FnMut() -> Result<T, Failure>,
) -> Result<T, Failure> {
    let mut delays = delays.iter();
    loop {
        if cancel.is_cancelled() {
            return Err(Failure::CANCELLED);
        }
        match attempt() {
            Err(failure) if failure.temporary => match delays.next() {
                Some(delay) => cancel.sleep(*delay),
                None => return Err(failure),
            },
            result => return result,
        }
    }
}

/// How much of the title fits in the name of a file in this folder.
fn title_bytes(partial: &Path) -> usize {
    if cfg!(windows) {
        // most programs only open paths of up to 259 characters; yt-dlp adds at most some 40, for
        // example ".f137.mp4.part-Frag123.part"
        let folder = partial.as_os_str().to_string_lossy().encode_utf16().count();
        219usize.saturating_sub(folder).clamp(20, 200)
    } else {
        // leaves room for the resolution and number within the 255 bytes a file name may have
        200
    }
}

/// Whether Windows takes a file with this name for a device, whatever comes after the first dot.
fn is_device(name: &str) -> bool {
    let name = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    if let Some(port) = name.strip_prefix("COM").or_else(|| name.strip_prefix("LPT")) {
        let mut number = port.chars();
        return matches!((number.next(), number.next()), (Some('0'..='9' | '¹' | '²' | '³'), None));
    }
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&name.as_str())
}

fn fetch(
    yt_dlp: &YtDlp,
    video_id: &str,
    partial: &Path,
    format: Format,
    quality: Quality,
    cancel: &Cancel,
    on_event: impl FnMut(Event),
) -> Result<Fetched, Failure> {
    if format == Format::Audio {
        remove_half_converted(partial)?;
    }
    // held until it ends, so that an update does not remove it
    let program = yt_dlp.current();
    let mut command = Command::new(&*program);
    command
        .current_dir(partial)
        // yt-dlp looks for Deno there
        .env("PATH", yt_dlp::search_path())
        .args(["--ignore-config", "--no-playlist"])
        // a livestream would hold up every later Download until it ends
        // YouTube hands out some age-restricted videos without signing in, but only in low quality
        .args(["--match-filters", &format!("!is_live & age_limit <? {ADULT_AGE}")])
        // a filtered video is not an error to yt-dlp, so this tells why there is no file
        .args(["--print", "pre_process:access %(live_status)s %(age_limit|0)s"])
        .args(["--output", &format!("{NAME_PREFIX}%(title).{}B.%(ext)s", title_bytes(partial))])
        // or on Windows it would leave out what the user's language does not have
        .args(["--encoding", "utf-8"])
        .arg("--write-thumbnail")
        .args(["--progress", "--newline"])
        .args(["--progress-template", "download:progress %(progress.status)s %(progress.downloaded_bytes|0)s"])
        .args(["--print", "before_dl:title %(title)s"])
        .args(["--print", "before_dl:size %(filesize,filesize_approx|0)s"])
        .args(["--print", "after_move:resolution %(width)s %(height)s"])
        .args(["--print", "after_move:file %(filepath)s"]);
    match format {
        Format::Video => command
            .args(["--format", &quality.selector(), "--format-sort", quality.preference()])
            .args(["--merge-output-format", "mp4", "--remux-video", "mp4"]),
        Format::Audio => command
            .args(["--format", "ba/b", "--format-sort", "lang,acodec:aac"])
            // converts only what is not AAC already
            .args(["--extract-audio", "--audio-format", "m4a"])
            .args(["--embed-metadata", "--embed-thumbnail"])
            // when these are missing, yt-dlp would fill in the channel or series; an empty value stops that
            .args(["--parse-metadata", "%(artists|)l:(?P<meta_artist>.*)"])
            .args(["--parse-metadata", "%(album|)s:(?P<meta_album>.*)"]),
    };
    command
        .arg(format!("https://www.youtube.com/watch?v={video_id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let (mut child, group) = cancel.spawn(&mut command)?;

    // read on the side, or yt-dlp would block once the pipe is full
    let stderr = child.stderr.take();
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).trim().to_owned()
    });
    let mut output = YtDlpOutput::new(partial, on_event);
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            output.read(String::from_utf8_lossy(&line).trim_end_matches('\r'));
        }
    }

    cancel.forget(&group);
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if cancel.is_cancelled() {
        return Err(Failure::CANCELLED);
    }
    if status.success() {
        if let Some(refused) = output.refused.take() {
            return Err(refused);
        }
        // yt-dlp only warns when it cannot get the cover
        if format == Format::Audio && find_thumbnail(partial).is_none() {
            return Err(Failure::temporary("The cover art could not be downloaded"));
        }
        if let Some(fetched) = output.fetched(format) {
            return Ok(fetched);
        }
    }
    eprintln!("{video_id}: yt-dlp ended with {status}: {errors}");
    Err(Failure::from_output(&errors))
}

/// Quitting can cut off a conversion or a thumbnail, and yt-dlp would take what is left for finished.
/// What was downloaded before converting stays.
fn remove_half_converted(partial: &Path) -> io::Result<()> {
    for entry in fs::read_dir(partial)? {
        let file = entry?.path();
        if is_thumbnail(&file) || file.extension().is_some_and(|e| e == "m4a") {
            fs::remove_file(file)?;
        }
    }
    Ok(())
}

fn is_thumbnail(file: &Path) -> bool {
    file.extension().is_some_and(|e| e == "webp" || e == "jpg" || e == "png")
}

fn find_thumbnail(partial: &Path) -> Option<PathBuf> {
    fs::read_dir(partial).ok()?.flatten().map(|entry| entry.path()).find(|file| is_thumbnail(file))
}

/// Follows what yt-dlp prints while it runs.
struct YtDlpOutput<'a, F> {
    partial: &'a Path,
    on_event: F,
    size: f64,
    // the video and audio of an MP4 are fetched one after the other
    earlier_files: f64,
    percent: Option<u8>,
    resolution: Option<u32>,
    file: Option<PathBuf>,
    refused: Option<Failure>,
}

impl<'a, F: FnMut(Event)> YtDlpOutput<'a, F> {
    fn new(partial: &'a Path, on_event: F) -> Self {
        Self {
            partial,
            on_event,
            size: 0.0,
            earlier_files: 0.0,
            percent: None,
            resolution: None,
            file: None,
            refused: None,
        }
    }

    fn read(&mut self, line: &str) {
        let Some((kind, value)) = line.split_once(' ') else {
            return;
        };
        match kind {
            "access" => self.refused = refusal(value),
            "title" => (self.on_event)(Event::Title(value.to_owned())),
            "size" => self.size = value.parse().unwrap_or(0.0),
            "progress" => {
                if let Some((status, bytes)) = value.split_once(' ') {
                    self.progress(status, bytes.parse().unwrap_or(0.0));
                }
            }
            "resolution" => self.resolution = parse_resolution(value),
            "file" => self.file = Some(self.partial.join(value)),
            _ => {}
        }
    }

    fn progress(&mut self, status: &str, bytes: f64) {
        // the thumbnail is ready before the first byte of video
        if self.percent.is_none()
            && let Some(png) = read_thumbnail(self.partial)
        {
            (self.on_event)(Event::Thumbnail(png));
        }
        let done = self.earlier_files + bytes;
        if status == "finished" {
            self.earlier_files = done;
        }
        // the size can be an estimate, or missing
        let percent = if self.size > 0.0 { (done / self.size * 100.0).min(100.0) as u8 } else { 0 };
        if self.percent.is_none_or(|before| before < percent) {
            self.percent = Some(percent);
            (self.on_event)(Event::Progress(percent));
        }
    }

    fn fetched(self, format: Format) -> Option<Fetched> {
        let file = self.file?;
        let title = file.file_stem()?.to_string_lossy();
        let title = title.strip_prefix(NAME_PREFIX).unwrap_or(&title);
        let name = match format {
            Format::Video => format!("{title} [{}p]", self.resolution?),
            Format::Audio => title.to_owned(),
        };
        let name = if cfg!(windows) && is_device(&name) { format!("{NAME_PREFIX}{name}") } else { name };
        Some(Fetched { file, name })
    }
}

/// Why the match filters skip a video, from its live status and age limit.
fn refusal(printed: &str) -> Option<Failure> {
    let (live_status, age_limit) = printed.split_once(' ')?;
    if live_status == "is_live" {
        Some(Failure::LIVE)
    } else if age_limit.parse().is_ok_and(|age: u32| age >= ADULT_AGE) {
        Some(Failure::AGE_RESTRICTED)
    } else {
        None
    }
}

/// Shrinks the thumbnail yt-dlp saved. Done here because yt-dlp fails the whole video if this fails.
fn read_thumbnail(partial: &Path) -> Option<Vec<u8>> {
    let mut command = Command::new("ffmpeg");
    command
        .args(["-v", "error", "-i"])
        .arg(find_thumbnail(partial)?)
        // twice the size shown in the window, for high-resolution screens
        .args(["-vf", "scale=240:-2", "-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "-"])
        .stdin(Stdio::null());
    let output = process::output(&mut command).ok()?;
    output.status.success().then_some(output.stdout)
}

fn parse_resolution(printed: &str) -> Option<u32> {
    let (width, height) = printed.split_once(' ')?;
    Some(resolution(width.parse().ok()?, height.parse().ok()?))
}

/// The resolution as YouTube names it: 1920x800 and 1080x1920 are both 1080p.
fn resolution(width: u32, height: u32) -> u32 {
    let (short, long) = (width.min(height), width.max(height));
    short.max((long * 9 + 8) / 16)
}

/// Moves the file into `folder` without ever overwriting another one.
fn publish(fetched: &Fetched, folder: &Path) -> io::Result<PathBuf> {
    let name = &fetched.name;
    let extension = fetched.file.extension().unwrap_or_default().to_string_lossy();
    let mut number = 1;
    loop {
        let target = folder.join(match number {
            1 => format!("{name}.{extension}"),
            n => format!("{name} ({n}).{extension}"),
        });
        // creating the file first claims the name; the rename then only replaces our own empty file
        // closed right away, because Windows does not replace an open file
        match File::create_new(&target).map(drop) {
            Ok(()) => {
                storage::retried(|| fs::rename(&fetched.file, &target)).inspect_err(|_| {
                    let _ = fs::remove_file(&target);
                })?;
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT_ONCE: [Duration; 3] = [Duration::ZERO; 3];
    const OFFLINE: Failure = Failure::OFFLINE;

    #[test]
    fn a_temporary_failure_is_retried() {
        let mut attempts = 0;
        let result = with_retries(&AT_ONCE, &Cancel::default(), || {
            attempts += 1;
            if attempts < 3 { Err(OFFLINE) } else { Ok("file") }
        });
        assert_eq!(result, Ok("file"));
        assert_eq!(attempts, 3);
    }

    #[test]
    fn retrying_ends_after_a_few_times() {
        let mut attempts = 0;
        let result: Result<(), _> = with_retries(&AT_ONCE, &Cancel::default(), || {
            attempts += 1;
            Err(OFFLINE)
        });
        assert_eq!(result, Err(OFFLINE));
        assert_eq!(attempts, 4);
    }

    #[test]
    fn a_private_video_is_not_retried() {
        let mut attempts = 0;
        let result: Result<(), _> = with_retries(&AT_ONCE, &Cancel::default(), || {
            attempts += 1;
            Err(Failure::permanent("This video is private"))
        });
        assert_eq!(result, Err(Failure::permanent("This video is private")));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn cancelling_ends_the_wait_for_a_retry() {
        let cancel = Cancel::default();
        let canceller = cancel.clone();
        let started = std::time::Instant::now();
        let result: Result<(), _> = with_retries(&[Duration::from_secs(60)], &cancel, || {
            let canceller = canceller.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(50));
                canceller.cancel();
            });
            Err(OFFLINE)
        });
        assert_eq!(result, Err(Failure::CANCELLED));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn only_being_offline_keeps_the_partial_file() {
        assert!(keeps_partial::<()>(&Err(OFFLINE)));
        assert!(!keeps_partial::<()>(&Err(Failure::temporary("Something went wrong"))));
        assert!(!keeps_partial::<()>(&Err(Failure::CANCELLED)));
        assert!(!keeps_partial(&Ok(())));
    }

    #[test]
    fn a_download_can_start_while_another_ends() {
        let folder = std::env::temp_dir().join(format!("yt-downloader-partials-{}", std::process::id()));
        thread::scope(|scope| {
            for video_id in ["AAAAAAAAAAA", "BBBBBBBBBBB"] {
                let folder = &folder;
                scope.spawn(move || {
                    for _ in 0..2000 {
                        create_partial(&partials(folder).join(video_id)).unwrap();
                        remove_partial(folder, video_id, Format::Video);
                    }
                });
            }
        });
        fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn a_title_that_starts_with_the_name_of_a_device_is_saved() {
        let folder = std::env::temp_dir().join(format!("yt-downloader-device-{}", std::process::id()));
        let partial = folder.join(".partial");
        fs::create_dir_all(&partial).unwrap();
        for (format, line, saved) in [
            (Format::Video, "file _Aux. cable test.mp4", "Aux. cable test [1080p].mp4"),
            (Format::Audio, "file _NUL.m4a", "NUL.m4a"),
        ] {
            let mut output = YtDlpOutput::new(&partial, |_| {});
            output.read("resolution 1920 1080");
            output.read(line);
            let fetched = output.fetched(format).unwrap();
            fs::write(&fetched.file, "video").unwrap();
            let file = publish(&fetched, &folder).unwrap();
            let prefix = if cfg!(windows) { NAME_PREFIX } else { "" };
            assert_eq!(file, folder.join(format!("{prefix}{saved}")));
            assert_eq!(fs::read_to_string(file).unwrap(), "video");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_that_windows_takes_for_devices_are_recognised() {
        for name in ["NUL", "con", "Aux.", "COM1", "lpt³", "nul .live", "CONIN$"] {
            assert!(is_device(name), "{name}");
        }
        for name in ["NULL", "Con Air", "COM", "COM10", "communication", "", "日本語"] {
            assert!(!is_device(name), "{name}");
        }
    }

    // the outputs are shortened copies of what yt-dlp 2026.12.12 printed
    #[test]
    fn being_offline_is_recognised() {
        let output = "WARNING: [youtube] Giving up after 3 retries\n\
            ERROR: [youtube] jNQXAC9IVRw: Unable to download API page: HTTPSConnection(host='www.youtube.com', \
            port=443): Failed to resolve 'www.youtube.com' ([Errno -3] Temporary failure in name resolution)";
        assert_eq!(Failure::from_output(output), OFFLINE);
    }

    #[test]
    fn a_warning_is_not_taken_for_the_reason() {
        let output = "WARNING: [youtube] x: This video is age-restricted; some formats may be missing\n\
            ERROR: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(Failure::from_output(output), Failure::temporary("Something went wrong"));
    }
}
