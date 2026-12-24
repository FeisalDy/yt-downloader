//! What the app needs from a Linux desktop. `src/windows` has the same for Windows.
use std::path::Path;
use std::process::{Command, Stdio};
use std::os::unix::process::CommandExt;
use std::thread;

use iced::window;

pub mod autostart;
pub mod clipboard;
pub mod folder_dialog;
pub mod instance;
pub mod notifications;
pub mod process;
pub mod tray;

/// Opens a file or folder in the user's default app.
pub fn open(path: &Path) {
    let spawned = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        // quitting stops our process group, which must not close the user's video player
        .process_group(0)
        .spawn();
    match spawned {
        Ok(mut child) => {
            thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("cannot open {}: {e}", path.display()),
    }
}

pub fn window_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific { application_id: "yt-downloader".into(), ..Default::default() }
}

/// The desktop finds the icon through the application id.
pub fn window_icon() -> Option<window::Icon> {
    None
}
