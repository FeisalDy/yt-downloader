use std::thread;
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;

struct Tray {
    quit: fn(),
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "yt-downloader".into()
    }
    fn title(&self) -> String {
        "YT Downloader".into()
    }
    fn icon_name(&self) -> String {
        "folder-download".into()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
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
pub fn run(quit: fn()) {
    // kde claims the tray service name before the service answers, so a start at login has to retry
    loop {
        match (Tray { quit }).assume_sni_available(true).spawn() {
            Ok(_handle) => loop {
                thread::park();
            },
            Err(e) => eprintln!("tray not ready: {e}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
}
