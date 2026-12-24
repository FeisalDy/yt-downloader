use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON, HMENU, LR_DEFAULTCOLOR, MF_POPUP,
    MF_STRING, MSG, PostMessageW, RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_CLOSE,
    WM_CONTEXTMENU, WM_NULL, WM_USER, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::icon_png;
use crate::app::{Message, PAUSES};

/// The installer finds the running app by this name, to close it before an upgrade.
const WINDOW: PCWSTR = w!("yt-downloader-tray");
const TOOLTIP: &str = "YT Downloader";
const ICON_NUMBER: u32 = 1;
/// How the taskbar reports clicks.
const CLICK: u32 = WM_APP;
/// A click, or the taskbar being new, passed on to the loop in `run`.
const PASSED_ON: u32 = WM_APP + 1;
/// The icon was chosen with the keyboard.
const NIN_KEYSELECT: u32 = WM_USER + 1;
const QUIT: usize = 1000;

static TRAY_WINDOW: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());
static ON_QUIT: OnceLock<fn()> = OnceLock::new();
/// Sent to every window when the taskbar starts, also after it crashed.
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Shows the tray icon and keeps it for as long as the app runs.
/// `paused` reports whether Watching is Paused.
pub fn run(send: impl Fn(Message) + Clone + Send + 'static, paused: &Receiver<bool>, quit: fn()) {
    if let Err(e) = try_run(send, paused, quit) {
        eprintln!("cannot show the tray icon: {e}");
    }
}

fn try_run(send: impl Fn(Message), paused: &Receiver<bool>, quit: fn()) -> Result<()> {
    let _ = ON_QUIT.set(quit);
    let taskbar_created = *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    let window = create_window()?;
    TRAY_WINDOW.store(window.0, Ordering::Release);
    let icon = load_icon()?;
    add(window, icon);

    let mut is_paused = false;
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message != PASSED_ON {
            unsafe { DispatchMessageW(&message) };
        } else if message.wParam.0 == taskbar_created as usize {
            add(window, icon);
        } else {
            // the low half is what happened, the high half is the number of the icon
            match message.lParam.0 as u32 & 0xffff {
                NIN_SELECT | NIN_KEYSELECT => send(Message::ShowWindow),
                WM_CONTEXTMENU => {
                    is_paused = paused.try_iter().last().unwrap_or(is_paused);
                    match show_menu(window, is_paused) {
                        Ok(Some(Chosen::Message(message))) => send(message),
                        Ok(Some(Chosen::Quit)) => quit(),
                        Ok(None) => {}
                        Err(e) => eprintln!("cannot show the tray menu: {e}"),
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Removes the icon because the app is quitting, or it would stay until the mouse moves over it.
pub fn remove() {
    let window = HWND(TRAY_WINDOW.load(Ordering::Acquire));
    if !window.is_invalid() {
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(window)) };
    }
}

/// Never shown, but not one that only gets messages, because those are not told about the taskbar.
fn create_window() -> Result<HWND> {
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), lpszClassName: WINDOW, ..Default::default() };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CreateWindowExW(WINDOW_EX_STYLE::default(), WINDOW, WINDOW, WS_POPUP, 0, 0, 0, 0, None, None, None, None)
    }
}

extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_CLOSE => {
            if let Some(quit) = ON_QUIT.get() {
                quit();
            }
            LRESULT(0)
        }
        _ if message == CLICK || Some(&message) == TASKBAR_CREATED.get() => {
            let _ = unsafe { PostMessageW(Some(window), PASSED_ON, WPARAM(message as usize), lparam) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn load_icon() -> Result<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        // the version is the only one there has ever been
        CreateIconFromResourceEx(icon_png(size as usize), true, 0x0003_0000, size, size, LR_DEFAULTCOLOR)
    }
}

/// At login the taskbar may not be there yet. It tells every window once it is.
fn add(window: HWND, icon: HICON) {
    let mut data = icon_data(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = CLICK;
    data.hIcon = icon;
    for (to, from) in data.szTip.iter_mut().zip(TOOLTIP.encode_utf16()) {
        *to = from;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() || !Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool() {
            eprintln!("the taskbar is not ready for the tray icon");
        }
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_NUMBER,
        ..Default::default()
    }
}

enum Chosen {
    Message(Message),
    Quit,
}

/// Waits until the user chooses something or closes the menu.
fn show_menu(window: HWND, paused: bool) -> Result<Option<Chosen>> {
    let mut messages = Vec::new();
    // 0 means that nothing was chosen, so the first item is 1
    let mut add = |menu: HMENU, label: &str, message: Message| {
        messages.push(message);
        unsafe { AppendMenuW(menu, MF_STRING, messages.len(), &HSTRING::from(label)) }
    };
    unsafe {
        let menu = CreatePopupMenu()?;
        add(menu, "Open", Message::ShowWindow)?;
        if paused {
            add(menu, "Resume", Message::Resume)?;
        } else {
            let pause = CreatePopupMenu()?;
            for (label, message) in PAUSES {
                add(pause, label, message)?;
            }
            AppendMenuW(menu, MF_POPUP, pause.0 as usize, w!("Pause"))?;
        }
        AppendMenuW(menu, MF_STRING, QUIT, w!("Quit"))?;

        let mut mouse = POINT::default();
        GetCursorPos(&mut mouse)?;
        // without these two the menu stays open when the user clicks elsewhere
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, mouse.x, mouse.y, None, window, None).0 as usize;
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        // also removes the menu inside it
        DestroyMenu(menu)?;
        Ok(match chosen {
            0 => None,
            QUIT => Some(Chosen::Quit),
            number => messages.into_iter().nth(number - 1).map(Chosen::Message),
        })
    }
}
