use std::collections::BTreeMap;
use std::mem;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::core::{HSTRING, IInspectable, Interface, Result};

use super::APP_ID;
use crate::app::Message;
use crate::notifications::{About, Notification};

const GROUP: &str = "yt-downloader";
const QUIT_TIMEOUT: Duration = Duration::from_secs(1);

/// Windows only reports pressed buttons for as long as these exist.
static SHOWN: Mutex<BTreeMap<About, ToastNotification>> = Mutex::new(BTreeMap::new());

/// Shows `notifications` for as long as the app runs. `send` gets the message of a pressed button.
pub fn run(send: impl Fn(Message) + Send + Sync + 'static, notifications: &Receiver<Notification>) -> Result<()> {
    let send = Arc::new(send);
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&app_id())?;
    // left by a crash, so their buttons do nothing
    let _ = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&app_id()));

    for notification in notifications {
        let mut shown = SHOWN.lock().unwrap();
        match notification {
            Notification::Show { about, title, text, buttons } => {
                match show(&notifier, &about, &title, &text, buttons, send.clone()) {
                    Ok(new) => {
                        shown.insert(about, new);
                    }
                    Err(e) => eprintln!("cannot show a notification: {e}"),
                }
            }
            Notification::Close(about) => {
                if shown.remove(&about).is_some() {
                    // fails if the user closed it already
                    let _ = close(&about);
                }
            }
        }
    }
    Ok(())
}

/// Closes every notification because the app is quitting, after which their buttons do nothing.
pub fn close_for_quit() {
    let (done, closed) = mpsc::channel();
    thread::spawn(move || {
        let shown = SHOWN.lock().unwrap();
        let _ = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&app_id()));
        // never unlocked, so that no new one appears
        mem::forget(shown);
        let _ = done.send(());
    });
    // Windows not answering must not keep the app from quitting
    let _ = closed.recv_timeout(QUIT_TIMEOUT);
}

fn show(
    notifier: &ToastNotifier,
    about: &About,
    title: &str,
    text: &str,
    buttons: Vec<(&'static str, Message)>,
    send: Arc<impl Fn(Message) + Send + Sync + 'static>,
) -> Result<ToastNotification> {
    let labels: Vec<_> = buttons.iter().map(|(label, _)| *label).collect();
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(xml(title, text, &labels)))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    // one with the same tag takes the place of the earlier one
    toast.SetTag(&tag(about))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    toast.Activated(&TypedEventHandler::new(move |_, event: windows::core::Ref<IInspectable>| {
        let pressed = event.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?.to_string();
        // empty if the user clicked next to the buttons
        if let Some((_, message)) = pressed.parse().ok().and_then(|button: usize| buttons.get(button)) {
            send(message.clone());
        }
        Ok(())
    }))?;
    notifier.Show(&toast)?;
    Ok(toast)
}

fn close(about: &About) -> Result<()> {
    ToastNotificationManager::History()?.RemoveGroupedTagWithId(&tag(about), &HSTRING::from(GROUP), &app_id())
}

fn app_id() -> HSTRING {
    HSTRING::from_wide(unsafe { APP_ID.as_wide() })
}

fn tag(about: &About) -> HSTRING {
    HSTRING::from(match about {
        About::Download(id) => format!("download {id}"),
        About::Link(video_id) => format!("link {video_id}"),
    })
}

/// A button is known by its position.
fn xml(title: &str, text: &str, buttons: &[&str]) -> String {
    let actions: String = buttons
        .iter()
        .enumerate()
        .map(|(i, label)| format!("<action content=\"{}\" arguments=\"{i}\"/>", escape(label)))
        .collect();
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>\
         <actions>{actions}</actions></toast>",
        escape(title),
        escape(text),
    )
}

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            // needed after "]]"
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            // XML cannot hold these at all
            '\u{fffe}' | '\u{ffff}' => {}
            c if c.is_control() => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_with_special_characters_is_shown_as_it_is() {
        let title = "Q&A: <b>\"x\"</b> ]]> 日本語 🎵 \u{1}\u{ffff}";
        let content = XmlDocument::new().unwrap();
        content.LoadXml(&HSTRING::from(xml(title, "Download started", &["Cancel"]))).unwrap();
        let shown = content.SelectSingleNode(&HSTRING::from("//text")).unwrap().InnerText().unwrap();
        assert_eq!(shown.to_string(), "Q&A: <b>\"x\"</b> ]]> 日本語 🎵  ");
    }
}
