use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

// bounding both sides also keeps out 1440p ultrawide videos, which are under 1080 pixels high
const FORMAT: &str = "bv*[width<=?1920][height<=?1920]+ba/b[width<=?1920][height<=?1920]";
const PREFERENCE: &str = "lang,res:1080,vcodec:h264,acodec:aac";

/// What becomes known about a Download while it is active.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Started,
    Title(String),
    /// A small PNG.
    Thumbnail(Vec<u8>),
    /// Percentage of the whole Download, video and audio together.
    Progress(u8),
}

struct Fetched {
    file: PathBuf,
    resolution: u32,
}

/// Saves one video as an MP4 in `folder` and returns the finished file.
pub fn download(
    video_id: &str,
    folder: &Path,
    mut on_event: impl FnMut(Event),
) -> io::Result<PathBuf> {
    on_event(Event::Started);
    // inside the folder, so that the finished file can be renamed into place
    let partials = folder.join(".partial");
    let partial = partials.join(video_id);
    fs::create_dir_all(&partial)?;

    let result = fetch(video_id, &partial, on_event).and_then(|fetched| publish(&fetched, folder));

    let _ = fs::remove_dir_all(&partial);
    let _ = fs::remove_dir(&partials);
    result
}

fn fetch(video_id: &str, partial: &Path, on_event: impl FnMut(Event)) -> io::Result<Fetched> {
    let mut child = Command::new("yt-dlp")
        .current_dir(partial)
        .args(["--ignore-config", "--no-playlist"])
        // a livestream would hold up every later Download until it ends
        .args(["--match-filters", "!is_live"])
        .args(["--format", FORMAT, "--format-sort", PREFERENCE])
        .args(["--merge-output-format", "mp4", "--remux-video", "mp4"])
        // leaves room for the resolution and number within the 255 bytes a file name may have
        .args(["--output", "%(title).200B.%(ext)s"])
        .arg("--write-thumbnail")
        .args(["--progress", "--newline"])
        .args(["--progress-template", "download:progress %(progress.status)s %(progress.downloaded_bytes|0)s"])
        .args(["--print", "before_dl:title %(title)s"])
        .args(["--print", "before_dl:size %(filesize,filesize_approx|0)s"])
        .args(["--print", "after_move:resolution %(width)s %(height)s"])
        .args(["--print", "after_move:file %(filepath)s"])
        .arg(format!("https://www.youtube.com/watch?v={video_id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run yt-dlp: {e}")))?;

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
        for line in BufReader::new(stdout).split(b'\n') {
            output.read(&String::from_utf8_lossy(&line?));
        }
    }

    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        return Err(io::Error::other(errors));
    }
    output
        .fetched()
        .ok_or_else(|| io::Error::other(format!("yt-dlp did not report a file: {errors}")))
}

/// Follows what yt-dlp prints while it runs.
struct YtDlpOutput<'a, F> {
    partial: &'a Path,
    on_event: F,
    size: f64,
    // video and audio are fetched one after the other
    earlier_files: f64,
    percent: Option<u8>,
    resolution: Option<u32>,
    file: Option<PathBuf>,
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
        }
    }

    fn read(&mut self, line: &str) {
        let Some((kind, value)) = line.split_once(' ') else {
            return;
        };
        match kind {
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

    fn fetched(self) -> Option<Fetched> {
        Some(Fetched { file: self.file?, resolution: self.resolution? })
    }
}

/// Shrinks the thumbnail yt-dlp saved. Done here because yt-dlp fails the whole video if this fails.
fn read_thumbnail(partial: &Path) -> Option<Vec<u8>> {
    let mut files = fs::read_dir(partial).ok()?.flatten().map(|entry| entry.path());
    let original = files.find(|file| {
        file.extension().is_some_and(|e| e == "webp" || e == "jpg" || e == "png")
    })?;
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(original)
        // twice the size shown in the window, for high-resolution screens
        .args(["-vf", "scale=240:-2", "-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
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
    let title = fetched.file.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("{title} [{}p]", fetched.resolution);
    let mut number = 1;
    loop {
        let target = folder.join(match number {
            1 => format!("{name}.mp4"),
            n => format!("{name} ({n}).mp4"),
        });
        // creating the file first claims the name; the rename then only replaces our own empty file
        match File::create_new(&target) {
            Ok(_) => {
                fs::rename(&fetched.file, &target).inspect_err(|_| {
                    let _ = fs::remove_file(&target);
                })?;
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(e),
        }
    }
}
