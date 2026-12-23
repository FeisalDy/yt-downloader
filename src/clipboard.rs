use std::env;
use std::error::Error;
use std::io::{self, Read};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use wl_clipboard_rs::paste::{self, Seat, get_mime_types};
use wl_clipboard_rs::watch::{ClipboardEvent, ClipboardType, Watcher};

mod x11;

const TEXT_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];
const MAX_LINK_BYTES: u64 = 4096;
const READ_TIMEOUT: Duration = Duration::from_secs(2);
// klipper marks old text this way when it puts it back after the app that owned it closed
const PUT_BACK_BY_KLIPPER: &str = "application/x-kde-onlyReplaceEmpty";

pub struct CopiedText {
    pub text: String,
    /// Reading the text can take a while, so this is earlier than when it is reported.
    pub copied: Instant,
}

/// Reports text copied after `connect`, whichever app has focus.
pub enum Clipboard {
    Wayland(Watcher),
    X11(x11::Watcher),
}

impl Clipboard {
    /// Returns `None` on a desktop that only lets the focused app read the clipboard, like GNOME on Wayland.
    pub fn connect() -> Result<Option<Self>, Box<dyn Error>> {
        // the same choice as the window makes
        let is_set = |name| env::var_os(name).is_some_and(|value| !value.is_empty());
        if !is_set("WAYLAND_DISPLAY") && !is_set("WAYLAND_SOCKET") {
            return Ok(Some(Self::X11(x11::Watcher::connect()?)));
        }
        let mut watcher = match Watcher::new(ClipboardType::Regular, Seat::Unspecified) {
            Err(paste::Error::MissingProtocol { .. }) => return Ok(None),
            watcher => watcher?,
        };

        // the first event is whatever was copied before we started; kwin sends none if that is nothing
        match get_mime_types(paste::ClipboardType::Regular, Seat::Unspecified) {
            Err(paste::Error::ClipboardEmpty) => {}
            Err(e) => return Err(e.into()),
            Ok(_) => {
                watcher.next_event()?;
            }
        }
        Ok(Some(Self::Wayland(watcher)))
    }

    /// Waits for the next copied text. Returns `None` when the desktop session ends.
    pub fn next_text(&mut self) -> Result<Option<CopiedText>, Box<dyn Error>> {
        let watcher = match self {
            Self::Wayland(watcher) => watcher,
            Self::X11(watcher) => return watcher.next_text().map(Some),
        };
        while let Some(event) = watcher.next_event()? {
            let copied = Instant::now();
            let ClipboardEvent::Changed { mime_types, mut offer, .. } = event else {
                continue;
            };
            if mime_types.iter().any(|m| m == PUT_BACK_BY_KLIPPER) {
                continue;
            }
            let Some(mime) = TEXT_TYPES
                .into_iter()
                .find(|t| mime_types.iter().any(|m| m == t))
            else {
                continue;
            };
            // the app that owns the text may fail or freeze; that must not end Watching
            let bytes = offer.receive(mime).map_err(io::Error::other).and_then(read);
            match bytes.map(String::from_utf8) {
                Ok(Ok(text)) => return Ok(Some(CopiedText { text, copied })),
                Ok(Err(_)) => {}
                Err(e) => eprintln!("cannot read the clipboard: {e}"),
            }
        }
        Ok(None)
    }
}

fn read(pipe: impl Read + Send + 'static) -> io::Result<Vec<u8>> {
    let (done, result) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = pipe.take(MAX_LINK_BYTES).read_to_end(&mut bytes);
        let _ = done.send(read.map(|_| bytes));
    });
    result
        .recv_timeout(READ_TIMEOUT)
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}
