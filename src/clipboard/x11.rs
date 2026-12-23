use std::error::Error;
use std::time::Instant;

use x11rb::connection::Connection;
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{Atom, ConnectionExt as _, CreateWindowAux, SelectionNotifyEvent, Timestamp, Window, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

use super::{CopiedText, MAX_LINK_BYTES};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        UTF8_STRING,
        YT_DOWNLOADER_COPIED,
    }
}

/// A copy whose text was asked for.
struct PendingCopy {
    owner: Window,
    timestamp: Timestamp,
    // none if that was before we started
    copied: Option<Instant>,
}

pub struct Watcher {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
    pending: Option<PendingCopy>,
    // the text last seen, and the window of the app that had it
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
        let mut watcher = Self { connection, window, atoms, pending: None, last: None };
        // not a new copy, but a clipboard manager may put it back later
        let owner = watcher.connection.get_selection_owner(atoms.CLIPBOARD)?.reply()?.owner;
        if owner != NONE {
            watcher.ask_for_text(PendingCopy { owner, timestamp: CURRENT_TIME, copied: None })?;
        }
        Ok(watcher)
    }

    /// Waits for the next copied text. An app that never hands over its text only loses that copy.
    pub fn next_text(&mut self) -> Result<CopiedText, Box<dyn Error>> {
        loop {
            match self.connection.wait_for_event()? {
                Event::XfixesSelectionNotify(event) if event.owner != NONE => {
                    self.ask_for_text(PendingCopy {
                        owner: event.owner,
                        timestamp: event.selection_timestamp,
                        copied: Some(Instant::now()),
                    })?;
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

    fn ask_for_text(&mut self, copy: PendingCopy) -> Result<(), Box<dyn Error>> {
        self.connection.convert_selection(
            self.window,
            self.atoms.CLIPBOARD,
            self.atoms.UTF8_STRING,
            self.atoms.YT_DOWNLOADER_COPIED,
            copy.timestamp,
        )?;
        self.connection.flush()?;
        self.pending = Some(copy);
        Ok(())
    }

    fn receive(&mut self, event: &SelectionNotifyEvent) -> Result<Option<CopiedText>, Box<dyn Error>> {
        // an answer about an earlier copy can come late
        let Some(PendingCopy { owner, copied, .. }) = self.pending.take_if(|copy| copy.timestamp == event.time) else {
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
        let last = self.last.replace((owner, text.clone()));
        if let Some((last_owner, last_text)) = last
            && last_text == text
            && last_owner != owner
            && (self.is_gone(last_owner)? || self.is_clipboard_manager(owner)?)
        {
            return Ok(None);
        }
        Ok(copied.map(|copied| CopiedText { text, copied }))
    }

    /// Clipboard managers put text back as their own once the app it came from has closed.
    fn is_gone(&self, window: Window) -> Result<bool, Box<dyn Error>> {
        match self.connection.get_window_attributes(window)?.reply() {
            Ok(_) => Ok(false),
            Err(ReplyError::X11Error(_)) => Ok(true),
            Err(e) => Err(e.into()),
        }
    }

    /// An app that is closing can hand its text to the clipboard manager while its window still exists.
    fn is_clipboard_manager(&self, window: Window) -> Result<bool, Box<dyn Error>> {
        let manager = self.connection.get_selection_owner(self.atoms.CLIPBOARD_MANAGER)?.reply()?.owner;
        // the rest of a window's number tells which app it belongs to
        let app = |window| window & !self.connection.setup().resource_id_mask;
        Ok(app(window) == app(manager))
    }
}
