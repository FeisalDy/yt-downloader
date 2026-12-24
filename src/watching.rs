use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Instant, SystemTime};
use std::{fs, io};

/// What Watching gets to see.
pub struct CopiedText {
    pub text: String,
    /// Reading the text can take a while, so this is earlier than when it is reported.
    pub copied: Instant,
}

#[derive(PartialEq)]
enum State {
    On,
    PausedUntil(SystemTime),
    PausedUntilResumed,
}

/// Whether the app reacts to Video Links or is Paused.
pub struct Watching {
    state: State,
    resumed: Option<Instant>,
    // exists while Paused until resumed, so that this survives a restart
    marker: PathBuf,
    tray: Sender<bool>,
}

impl Watching {
    /// Continues a pause until resumed found in the `data` folder. `tray` is told whether Watching is
    /// Paused, now and after every change.
    pub fn load(data: &Path, tray: Sender<bool>) -> Self {
        let marker = data.join("paused");
        let state = if marker.exists() { State::PausedUntilResumed } else { State::On };
        let watching = Self { state, resumed: None, marker, tray };
        watching.tell_tray();
        watching
    }

    pub fn is_paused(&self) -> bool {
        self.state != State::On
    }

    /// A link copied while Paused may only arrive after resuming, so the time of copying counts.
    pub fn reacts_to(&self, copied: Instant) -> bool {
        !self.is_paused() && self.resumed.is_none_or(|resumed| copied >= resumed)
    }

    /// The caller has to call `end_pause` at that time.
    pub fn pause_until(&mut self, end: SystemTime) {
        self.set(State::PausedUntil(end));
    }

    pub fn pause_until_resumed(&mut self) {
        self.set(State::PausedUntilResumed);
    }

    pub fn resume(&mut self) {
        // resuming again must not drop links copied since
        if self.is_paused() {
            self.resumed = Some(Instant::now());
            self.set(State::On);
        }
    }

    /// Resumes, unless the pause that was to end then has been replaced.
    pub fn end_pause(&mut self, end: SystemTime) {
        if self.state == State::PausedUntil(end) {
            self.resume();
        }
    }

    fn set(&mut self, state: State) {
        self.state = state;
        if let Err(e) = self.save() {
            eprintln!("cannot save whether Watching is Paused: {e}");
        }
        self.tell_tray();
    }

    fn save(&self) -> io::Result<()> {
        if self.state == State::PausedUntilResumed {
            if let Some(data) = self.marker.parent() {
                fs::create_dir_all(data)?;
            }
            return fs::write(&self.marker, "");
        }
        match fs::remove_file(&self.marker) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn tell_tray(&self) {
        // fails only while quitting
        let _ = self.tray.send(self.is_paused());
    }
}
