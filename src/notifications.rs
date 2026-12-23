use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use std::{mem, thread};

use zbus::blocking::{Connection, MessageIterator};
use zbus::names::OwnedUniqueName;
use zbus::zvariant::Value;
use zbus::{MatchRule, message};

use crate::app::Message;
use crate::downloads::Id;

/// What a notification tells about. There is at most one at a time for each.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    Download(Id),
    /// A video whose link was copied again. Separate, so that it does not take the place of the
    /// Download's own notification or the other way around.
    Link(String),
}

/// What the desktop is asked to show.
#[derive(Debug)]
pub enum Notification {
    /// Takes the place of the earlier notification about the same.
    Show {
        about: About,
        title: String,
        text: String,
        /// Labels, and the message each button sends.
        buttons: Vec<(&'static str, Message)>,
    },
    Close(About),
}

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const QUIT_TIMEOUT: Duration = Duration::from_secs(1);

static SHOWN: Mutex<BTreeMap<About, Shown>> = Mutex::new(BTreeMap::new());

/// A notification as the desktop knows it.
struct Shown {
    connection: Connection,
    // numbers start over when the desktop's notification service restarts
    service: OwnedUniqueName,
    number: u32,
    buttons: Vec<Message>,
}

/// Shows `notifications` for as long as the app runs. `send` gets the message of a pressed button.
pub fn run(
    send: impl Fn(Message) + Send + 'static,
    notifications: &Receiver<Notification>,
) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let pressed = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(SERVICE)?
        .member("ActionInvoked")?
        .build();
    let pressed = MessageIterator::for_match_rule(pressed, &connection, None)?;

    thread::spawn(move || {
        for signal in pressed.flatten() {
            // every app hears about every pressed button
            if let Some(message) = pressed_button(&signal, &SHOWN.lock().unwrap()) {
                send(message);
            }
        }
    });

    for notification in notifications {
        let mut shown = SHOWN.lock().unwrap();
        match notification {
            Notification::Show { about, title, text, buttons } => {
                close(shown.remove(&about));
                match show(&connection, &title, &text, buttons) {
                    Ok(new) => {
                        shown.insert(about, new);
                    }
                    Err(e) => eprintln!("cannot show a notification: {e}"),
                }
            }
            Notification::Close(about) => close(shown.remove(&about)),
        }
    }
    Ok(())
}

/// Closes every notification because the app is quitting, after which their buttons do nothing.
pub fn close_for_quit() {
    let (done, closed) = mpsc::channel();
    thread::spawn(move || {
        let mut shown = SHOWN.lock().unwrap();
        while let Some((_, notification)) = shown.pop_first() {
            close(Some(notification));
        }
        // never unlocked, so that no new one appears
        mem::forget(shown);
        let _ = done.send(());
    });
    // a desktop that does not answer must not keep the app from quitting
    let _ = closed.recv_timeout(QUIT_TIMEOUT);
}

fn show(
    connection: &Connection,
    title: &str,
    text: &str,
    buttons: Vec<(&'static str, Message)>,
) -> zbus::Result<Shown> {
    // a button is known by its position
    let actions: Vec<_> =
        buttons.iter().enumerate().flat_map(|(i, (label, _))| [i.to_string(), (*label).into()]).collect();
    let hints = HashMap::<&str, Value>::new();
    let reply = connection.call_method(
        Some(SERVICE),
        PATH,
        Some(SERVICE),
        "Notify",
        &("YT Downloader", 0u32, "folder-download", title, text, actions, hints, -1i32),
    )?;
    let service = reply.header().sender().ok_or(zbus::Error::MissingField)?.to_owned().into();
    let buttons = buttons.into_iter().map(|(_, message)| message).collect();
    Ok(Shown { connection: connection.clone(), service, number: reply.body().deserialize()?, buttons })
}

fn close(shown: Option<Shown>) {
    if let Some(shown) = shown
        && let Err(e) = request_close(&shown)
    {
        eprintln!("cannot close a notification: {e}");
    }
}

/// Does not wait for an answer, which is an error if the user or the desktop closed it already.
fn request_close(shown: &Shown) -> zbus::Result<()> {
    let request = zbus::Message::method_call(PATH, "CloseNotification")?
        .destination(&shown.service)?
        .interface(SERVICE)?
        .with_flags(message::Flags::NoReplyExpected)?
        .build(&shown.number)?;
    shown.connection.send(&request)
}

fn pressed_button(signal: &zbus::Message, shown: &BTreeMap<About, Shown>) -> Option<Message> {
    let header = signal.header();
    let service = header.sender()?;
    let (number, button): (u32, String) = signal.body().deserialize().ok()?;
    let shown = shown.values().find(|s| s.number == number && s.service == *service)?;
    shown.buttons.get(button.parse::<usize>().ok()?).cloned()
}
