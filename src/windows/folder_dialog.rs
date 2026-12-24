use std::path::{Path, PathBuf};
use std::process;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{HSTRING, Result, w};

/// Lets the user choose a folder in the dialog of Windows, and waits until they do. Returns nothing
/// if they close it. Needs a thread of its own.
pub fn choose(current: &Path) -> Result<Option<PathBuf>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(w!("Choose the download folder"))?;
        // the folder may not exist yet
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(current), None) {
            let _ = dialog.SetFolder(&folder);
        }
        match dialog.Show(own_window()) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let folder = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(Some(folder))
    }
}

/// The window the user clicked in, which the dialog then stays in front of.
fn own_window() -> Option<HWND> {
    let mut owner = 0;
    unsafe {
        let window = GetForegroundWindow();
        GetWindowThreadProcessId(window, Some(&mut owner));
        (owner == process::id()).then_some(window)
    }
}
