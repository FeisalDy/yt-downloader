use std::error::Error;
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLIPBOARDUPDATE,
};
use windows::core::{PCWSTR, w};

use crate::watching::CopiedText;

const MAX_LINK_CHARS: usize = 4096;
// only one app at a time can have the clipboard open
const OPEN_TRIES: u32 = 20;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(50);

/// Reports text copied after `connect`, whichever app has focus.
pub struct Clipboard(Receiver<CopiedText>);

impl Clipboard {
    /// Never returns `None`, because Windows lets every app read the clipboard.
    pub fn connect() -> Result<Option<Self>, Box<dyn Error>> {
        let (copies, copied) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        // Windows reports to the thread that made the window
        thread::spawn(move || match listen() {
            Ok(window) => {
                let _ = ready.send(Ok(()));
                watch(window, &copies);
            }
            Err(e) => {
                let _ = ready.send(Err(e));
            }
        });
        started.recv()??;
        Ok(Some(Self(copied)))
    }

    /// Waits for the next copied text. Returns `None` when Windows stops reporting it.
    pub fn next_text(&mut self) -> Result<Option<CopiedText>, Box<dyn Error>> {
        Ok(self.0.recv().ok())
    }
}

/// Makes a window that is never shown, because Windows reports copies only to windows.
fn listen() -> windows::core::Result<HWND> {
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("Static"),
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )?;
        AddClipboardFormatListener(window)?;
        Ok(window)
    }
}

fn watch(window: HWND, copies: &Sender<CopiedText>) {
    let mut message = MSG::default();
    let mut last = 0;
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message != WM_CLIPBOARDUPDATE {
            unsafe { DispatchMessageW(&message) };
            continue;
        }
        let copied = Instant::now();
        // one copy can be reported more than once, also because of reading it
        if unsafe { GetClipboardSequenceNumber() } == last {
            continue;
        }
        let text = read(window, &mut last);
        if let Some(text) = text
            && copies.send(CopiedText { text, copied }).is_err()
        {
            return;
        }
    }
}

/// Sets `last` to the number of the copy that was read.
fn read(window: HWND, last: &mut u32) -> Option<String> {
    let format = u32::from(CF_UNICODETEXT.0);
    unsafe { IsClipboardFormatAvailable(format) }.ok()?;
    let mut tries = 1;
    while let Err(e) = unsafe { OpenClipboard(Some(window)) } {
        if tries == OPEN_TRIES {
            eprintln!("cannot read the clipboard: {e}");
            return None;
        }
        tries += 1;
        thread::sleep(OPEN_RETRY_DELAY);
    }
    let text = unsafe { GetClipboardData(format) }.ok().and_then(|data| copy_text(HGLOBAL(data.0)));
    // before closing it, or a copy made right after would be taken for this one
    *last = unsafe { GetClipboardSequenceNumber() };
    let _ = unsafe { CloseClipboard() };
    text
}

fn copy_text(data: HGLOBAL) -> Option<String> {
    unsafe {
        let start = GlobalLock(data).cast::<u16>();
        if start.is_null() {
            return None;
        }
        let length = (GlobalSize(data) / size_of::<u16>()).min(MAX_LINK_CHARS);
        let chars = std::slice::from_raw_parts(start, length);
        let end = chars.iter().position(|c| *c == 0).unwrap_or(length);
        let text = String::from_utf16(&chars[..end]).ok();
        // reports an error if nothing else has it locked, which is normal
        let _ = GlobalUnlock(data);
        text
    }
}
