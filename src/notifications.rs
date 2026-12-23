use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread;

use zbus::blocking::{Connection, MessageIterator};
use zbus::names::OwnedUniqueName;
use zbus::zvariant::Value;
use zbus::{MatchRule, message};

use crate::app::Message;
use crate::downloads::Id;

/// What the desktop is asked to show. Each Download has at most one notification.
#[derive(Debug)]
pub enum Notification {
    /// Takes the place of the Download's earlier notification.
    Show {
        id: Id,
        title: String,
        text: String,
        /// Labels, and the message each button sends.
        buttons: Vec<(&'static str, Message)>,
    },
    Close(Id),
}

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// A notification as the desktop knows it.
struct Shown {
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
    let shown = Arc::new(Mutex::new(HashMap::<Id, Shown>::new()));

    thread::spawn({
        let shown = shown.clone();
        move || {
            for signal in pressed.flatten() {
                // every app hears about every pressed button
                if let Some(message) = pressed_button(&signal, &shown.lock().unwrap()) {
                    send(message);
                }
            }
        }
    });

    for notification in notifications {
        let mut shown = shown.lock().unwrap();
        match notification {
            Notification::Show { id, title, text, buttons } => {
                close(&connection, shown.remove(&id));
                match show(&connection, &title, &text, buttons) {
                    Ok(new) => {
                        shown.insert(id, new);
                    }
                    Err(e) => eprintln!("cannot show a notification: {e}"),
                }
            }
            Notification::Close(id) => close(&connection, shown.remove(&id)),
        }
    }
    Ok(())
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
    Ok(Shown { service, number: reply.body().deserialize()?, buttons })
}

fn close(connection: &Connection, shown: Option<Shown>) {
    if let Some(Shown { service, number, .. }) = shown {
        // fails if the user or the desktop closed it already
        let _ = connection.call_method(Some(service), PATH, Some(SERVICE), "CloseNotification", &number);
    }
}

fn pressed_button(signal: &zbus::Message, shown: &HashMap<Id, Shown>) -> Option<Message> {
    let header = signal.header();
    let service = header.sender()?;
    let (number, button): (u32, String) = signal.body().deserialize().ok()?;
    let shown = shown.values().find(|s| s.number == number && s.service == *service)?;
    shown.buttons.get(button.parse::<usize>().ok()?).cloned()
}
