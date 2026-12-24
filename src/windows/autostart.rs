use std::mem::size_of_val;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegDeleteKeyValueW, RegGetValueW};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, PCWSTR, w};

// the installer has the same path, to remove it with the app
const SHORTCUT: &str = "Microsoft/Windows/Start Menu/Programs/Startup/YT Downloader.lnk";
const SHORTCUT_NAME: PCWSTR = w!("YT Downloader.lnk");
/// Where Windows remembers which shortcuts the user turned off in Task Manager or Settings.
const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder");

/// Whether Windows starts the app at login. Kept only as a shortcut in the user's Startup folder,
/// because the user can also change that in Windows itself.
pub struct Autostart {
    file: PathBuf,
}

impl Autostart {
    /// `config` is the user's folder for the settings of all apps.
    pub fn new(config: &Path) -> Self {
        Self { file: config.join(SHORTCUT) }
    }

    pub fn is_on(&self) -> bool {
        self.file.exists() && !is_turned_off()
    }

    pub fn set(&self, on: bool) {
        let changed = if on { self.turn_on() } else { fs::remove_file(&self.file) };
        if let Err(e) = changed
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("cannot change {}: {e}", self.file.display());
        }
    }

    fn turn_on(&self) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let app = env::current_exe()?;
        unsafe {
            // fails if the thread already has the other kind, which works as well
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&HSTRING::from(app.as_path()))?;
            // absolute, or Windows would not know where to save it
            let file = std::path::absolute(&self.file)?;
            shortcut.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_path()), true)?;
            // fails if the user never turned it off
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, SHORTCUT_NAME);
        }
        Ok(())
    }
}

fn is_turned_off() -> bool {
    let mut value = [0u8; 12];
    let mut size = size_of_val(&value) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED,
            SHORTCUT_NAME,
            RRF_RT_REG_BINARY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    // the first byte is even when it is on, and odd when it is off
    read.is_ok() && value[0] % 2 == 1
}
