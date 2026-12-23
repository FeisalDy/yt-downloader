use std::error::Error;
use std::io::Read;
use std::thread;
use std::time::Duration;

use kde_clipboard_spike::video_id;
use ksni::blocking::TrayMethods;
use wl_clipboard_rs::paste::{self, Seat, get_mime_types};
use wl_clipboard_rs::watch::{ClipboardEvent, ClipboardType, Watcher};

const TEXT_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];
const MAX_LINK_BYTES: u64 = 4096;

struct Tray;

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "yt-downloader-spike".into()
    }
    fn title(&self) -> String {
        "YT Downloader".into()
    }
    fn icon_name(&self) -> String {
        "folder-download".into()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            ksni::menu::StandardItem {
                label: "Quit".into(),
                activate: Box::new(|_| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

// kde claims the tray service name before the service answers, so a start at login has to retry
fn show_tray() {
    loop {
        match Tray.assume_sni_available(true).spawn() {
            Ok(_handle) => loop {
                thread::park();
            },
            Err(e) => eprintln!("tray not ready: {e}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    thread::spawn(show_tray);
    let mut watcher = Watcher::new(ClipboardType::Regular, Seat::Unspecified)?;

    // the first event is whatever was copied before we started; kwin sends none if that is nothing
    match get_mime_types(paste::ClipboardType::Regular, Seat::Unspecified) {
        Err(paste::Error::ClipboardEmpty) => {}
        Err(e) => return Err(e.into()),
        Ok(_) => {
            watcher.next_event()?;
        }
    }
    println!("READY");

    while let Some(event) = watcher.next_event()? {
        let ClipboardEvent::Changed { mime_types, mut offer, .. } = event else {
            continue;
        };
        let Some(mime) = TEXT_TYPES
            .into_iter()
            .find(|t| mime_types.iter().any(|m| m == t))
        else {
            continue;
        };
        let mut bytes = Vec::new();
        offer.receive(mime)?.take(MAX_LINK_BYTES).read_to_end(&mut bytes)?;
        if let Some(id) = std::str::from_utf8(&bytes).ok().and_then(video_id) {
            println!("VIDEO {id}");
        }
    }
    Ok(())
}
