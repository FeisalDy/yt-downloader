use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

// bounding both sides also keeps out 1440p ultrawide videos, which are under 1080 pixels high
const FORMAT: &str = "bv*[width<=?1920][height<=?1920]+ba/b[width<=?1920][height<=?1920]";
const PREFERENCE: &str = "lang,res:1080,vcodec:h264,acodec:aac";

struct Fetched {
    file: PathBuf,
    resolution: u32,
}

/// Saves one video as an MP4 in `folder` and returns the finished file.
pub fn download(video_id: &str, folder: &Path) -> io::Result<PathBuf> {
    // inside the folder, so that the finished file can be renamed into place
    let partials = folder.join(".partial");
    let partial = partials.join(video_id);
    fs::create_dir_all(&partial)?;

    let result = fetch(video_id, &partial).and_then(|fetched| publish(&fetched, folder));

    let _ = fs::remove_dir_all(&partial);
    let _ = fs::remove_dir(&partials);
    result
}

fn fetch(video_id: &str, partial: &Path) -> io::Result<Fetched> {
    let output = Command::new("yt-dlp")
        .current_dir(partial)
        .args(["--ignore-config", "--no-playlist"])
        // a livestream would hold up every later Download until it ends
        .args(["--match-filters", "!is_live"])
        .args(["--format", FORMAT, "--format-sort", PREFERENCE])
        .args(["--merge-output-format", "mp4", "--remux-video", "mp4"])
        // leaves room for the resolution and number within the 255 bytes a file name may have
        .args(["--output", "%(title).200B.%(ext)s"])
        .args(["--print", "after_move:%(width)s %(height)s"])
        .args(["--print", "after_move:filepath"])
        .arg(format!("https://www.youtube.com/watch?v={video_id}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run yt-dlp: {e}")))?;

    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(errors.trim().to_owned()));
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    parse(&printed, partial)
        .ok_or_else(|| io::Error::other(format!("unexpected yt-dlp output: {printed:?}")))
}

fn parse(printed: &str, partial: &Path) -> Option<Fetched> {
    let mut lines = printed.lines();
    let (width, height) = lines.next()?.split_once(' ')?;
    Some(Fetched {
        resolution: resolution(width.parse().ok()?, height.parse().ok()?),
        file: partial.join(lines.next()?),
    })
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
