use std::error::Error;
use std::time::Instant;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{Atom, ConnectionExt as _, CreateWindowAux, SelectionNotifyEvent, Timestamp, Window, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, NONE};

use super::{CopiedText, MAX_LINK_BYTES};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        UTF8_STRING,
        YT_DOWNLOADER_COPIED,
    }
}

/// A copy whose text was asked for.
struct Copy {
    owner: Window,
    time: Timestamp,
    copied: Instant,
}

pub struct Watcher {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
    pending: Option<Copy>,
    // the last copy made by the user, and the window of the app they copied it from
    last: Option<(Window, String)>,
}

impl Watcher {
    pub fn connect() -> Result<Self, Box<dyn Error>> {
        let (connection, screen) = x11rb::connect(None)?;
        let atoms = Atoms::new(&connection)?.reply()?;
        // never shown, only there to receive the text
        let window = connection.generate_id()?;
        connection
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                connection.setup().roots[screen].root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                COPY_FROM_PARENT,
                &CreateWindowAux::new(),
            )?
            .check()?;
        // the server refuses other xfixes requests before this one
        connection.xfixes_query_version(5, 0)?.reply()?;
        connection
            .xfixes_select_selection_input(window, atoms.CLIPBOARD, SelectionEventMask::SET_SELECTION_OWNER)?
            .check()?;
        Ok(Self { connection, window, atoms, pending: None, last: None })
    }

    /// Waits for the next copied text. An app that never hands over its text only loses that copy.
    pub fn next_text(&mut self) -> Result<CopiedText, Box<dyn Error>> {
        loop {
            match self.connection.wait_for_event()? {
                Event::XfixesSelectionNotify(event) if event.owner != NONE => {
                    self.pending =
                        Some(Copy { owner: event.owner, time: event.selection_timestamp, copied: Instant::now() });
                    self.connection.convert_selection(
                        self.window,
                        self.atoms.CLIPBOARD,
                        self.atoms.UTF8_STRING,
                        self.atoms.YT_DOWNLOADER_COPIED,
                        event.selection_timestamp,
                    )?;
                    self.connection.flush()?;
                }
                Event::SelectionNotify(event) => {
                    if let Some(copied) = self.receive(&event)? {
                        return Ok(copied);
                    }
                }
                _ => {}
            }
        }
    }

    fn receive(&mut self, event: &SelectionNotifyEvent) -> Result<Option<CopiedText>, Box<dyn Error>> {
        // an answer about an earlier copy can come late
        let Some(Copy { owner, copied, .. }) = self.pending.take_if(|copy| copy.time == event.time) else {
            return Ok(None);
        };
        if event.property == Atom::from(NONE) {
            return Ok(None);
        }
        // long text is sent in parts and has another type, which leaves this empty
        let words = u32::try_from(MAX_LINK_BYTES / 4)?;
        let property = self
            .connection
            .get_property(true, self.window, event.property, self.atoms.UTF8_STRING, 0, words)?
            .reply()?;
        let Ok(text) = String::from_utf8(property.value) else {
            return Ok(None);
        };
        // clipboard managers put the text back as their own, for example when the app it came from closes
        if self.last.as_ref().is_some_and(|(last_owner, last)| *last == text && *last_owner != owner) {
            return Ok(None);
        }
        self.last = Some((owner, text.clone()));
        Ok(Some(CopiedText { text, copied }))
    }
}
