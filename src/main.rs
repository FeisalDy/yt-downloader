use std::error::Error;
use std::sync::mpsc;
use std::{process, thread};

use rustix::process::{Signal, kill_current_process_group, setpgid};
use yt_downloader::clipboard::Clipboard;
use yt_downloader::{engine, link, tray};

fn main() {
    // our own process group, so that quitting also stops yt-dlp and whatever it started
    // fails only if we already lead a session, and then the group is ours anyway
    let _ = setpgid(None, None);

    if let Err(e) = run() {
        eprintln!("{e}");
    }
    quit();
}

fn run() -> Result<(), Box<dyn Error>> {
    let folder = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .ok_or("cannot find the home folder")?
        .join("YT Downloader");
    let mut clipboard = Clipboard::connect()?;
    let (downloads, queue) = mpsc::channel::<String>();

    thread::spawn(|| tray::run(quit));
    thread::spawn(move || {
        for video_id in queue {
            if let Err(e) = engine::download(&video_id, &folder) {
                eprintln!("{video_id}: {e}");
            }
        }
    });

    while let Some(text) = clipboard.next_text()? {
        if let Some(video_id) = link::video_id(&text) {
            downloads.send(video_id)?;
        }
    }
    Ok(())
}

fn quit() {
    let _ = kill_current_process_group(Signal::TERM);
    process::exit(0);
}
