use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::{StandardItem, SubMenu};

use crate::app::Message;

struct Tray<F> {
    send: F,
    paused: bool,
    quit: fn(),
}

impl<F: Fn(Message) + Send + 'static> Tray<F> {
    fn item(label: &str, message: Message) -> ksni::MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |tray: &mut Self| (tray.send)(message.clone())),
            ..Default::default()
        }
        .into()
    }
}

impl<F: Fn(Message) + Send + 'static> ksni::Tray for Tray<F> {
    fn id(&self) -> String {
        "yt-downloader".into()
    }
    fn title(&self) -> String {
        "YT Downloader".into()
    }
    fn icon_name(&self) -> String {
        "folder-download".into()
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        (self.send)(Message::ShowWindow);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let pause_or_resume = if self.paused {
            Self::item("Resume", Message::Resume)
        } else {
            SubMenu {
                label: "Pause".into(),
                submenu: vec![
                    Self::item("15 minutes", Message::PauseFor(Duration::from_secs(15 * 60))),
                    Self::item("1 hour", Message::PauseFor(Duration::from_secs(60 * 60))),
                    Self::item("Until resumed", Message::PauseUntilResumed),
                ],
                ..Default::default()
            }
            .into()
        };
        vec![
            Self::item("Open", Message::ShowWindow),
            pause_or_resume,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|tray: &mut Self| (tray.quit)()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Shows the tray icon and keeps it for as long as the app runs.
/// `paused` reports whether Watching is Paused.
pub fn run(send: impl Fn(Message) + Clone + Send + 'static, paused: &Receiver<bool>, quit: fn()) {
    // kde claims the tray service name before the service answers, so a start at login has to retry
    loop {
        let tray = Tray { send: send.clone(), paused: false, quit };
        match tray.assume_sni_available(true).spawn() {
            Ok(handle) => {
                for paused in paused {
                    handle.update(|tray| tray.paused = paused);
                }
                return;
            }
            Err(e) => eprintln!("tray not ready: {e}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
}
