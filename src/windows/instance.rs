use std::io;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{Owned, w};

use super::process;

/// Proof that this is the only running copy of the app for this user.
pub struct Instance {
    started_again: Owned<HANDLE>,
}

// an event can be used from any thread
unsafe impl Send for Instance {}

impl Instance {
    /// Returns `None` if the app is already running, after asking that copy to show its window.
    pub fn claim() -> io::Result<Option<Self>> {
        unsafe {
            // disappears with the process, so a crash leaves nothing to clean up
            let event = CreateEventW(None, false, false, w!("Local\\yt-downloader-started-again"))?;
            let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
            let started_again = Owned::new(event);
            if !already_running {
                process::remove_leftovers();
                return Ok(Some(Self { started_again }));
            }
            // or Windows would open the window of the running copy behind the others
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(*started_again)?;
            Ok(None)
        }
    }

    /// Calls `on_start` whenever the user starts the app again.
    pub fn watch(self, on_start: impl Fn()) {
        while unsafe { WaitForSingleObject(*self.started_again, INFINITE) } == WAIT_OBJECT_0 {
            on_start();
        }
        eprintln!("cannot answer a second start: {}", io::Error::last_os_error());
    }
}
