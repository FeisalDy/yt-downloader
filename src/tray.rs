use std::thread;
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;

struct Tray<F> {
    show_window: F,
    quit: fn(),
}

impl<F: Fn() + Send + 'static> ksni::Tray for Tray<F> {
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
        (self.show_window)();
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Open".into(),
                activate: Box::new(|tray: &mut Self| (tray.show_window)()),
                ..Default::default()
            }
            .into(),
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
pub fn run(show_window: impl Fn() + Clone + Send + 'static, quit: fn()) {
    // kde claims the tray service name before the service answers, so a start at login has to retry
    loop {
        let tray = Tray { show_window: show_window.clone(), quit };
        match tray.assume_sni_available(true).spawn() {
            Ok(_handle) => loop {
                thread::park();
            },
            Err(e) => eprintln!("tray not ready: {e}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
}
