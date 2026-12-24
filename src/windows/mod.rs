//! What the app needs from Windows. `src/linux` has the same for a Linux desktop.
use std::io::Cursor;
use std::path::Path;

use iced::window;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

pub mod autostart;
pub mod clipboard;
pub mod folder_dialog;
pub mod instance;
pub mod notifications;
pub mod process;
pub mod tray;

/// The same as in packaging/windows/installer.iss, because Windows only shows notifications of apps
/// that have a shortcut with their id.
const APP_ID: PCWSTR = w!("FeisalDy.YTDownloader");

const ICON: &[u8] = include_bytes!("../../packaging/windows/yt-downloader.ico");

/// Opens a file or folder in the user's default app.
pub fn open(path: &Path) {
    let result = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    // values up to 32 are errors
    if result.0 as usize <= 32 {
        eprintln!("cannot open {}: error {}", path.display(), result.0 as usize);
    }
}

pub fn window_settings() -> window::settings::PlatformSpecific {
    window::settings::PlatformSpecific::default()
}

pub fn window_icon() -> Option<window::Icon> {
    let image = image::ImageReader::with_format(Cursor::new(icon_png(48)), image::ImageFormat::Png);
    let image = image.decode().ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height).ok()
}

/// The smallest picture in the icon file that is at least `size` pixels wide, or else the largest.
/// They go from small to large, and all are PNGs.
fn icon_png(size: usize) -> &'static [u8] {
    let number = |at: usize| u32::from_le_bytes([ICON[at], ICON[at + 1], ICON[at + 2], ICON[at + 3]]) as usize;
    let entries = (6..).step_by(16).take(usize::from(ICON[4]));
    let mut picture: &[u8] = &[];
    for entry in entries {
        picture = &ICON[number(entry + 12)..][..number(entry + 8)];
        // a width of 256 is stored as 0
        if ICON[entry] == 0 || usize::from(ICON[entry]) >= size {
            break;
        }
    }
    picture
}
