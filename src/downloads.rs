use std::path::{Path, PathBuf};
use std::{fs, io, mem};

use iced::widget::image;
use serde::{Deserialize, Serialize};

use crate::engine::{self, Cancel, Event};

pub type Id = u64;

pub enum State {
    Queued,
    Active { percent: u8 },
    Completed { file: PathBuf },
    Failed { reason: String },
}

pub struct Download {
    pub id: Id,
    pub video_id: String,
    pub title: Option<String>,
    pub thumbnail: Option<image::Handle>,
    pub state: State,
    pub cancel: Cancel,
    /// Whether the user was told that it started.
    pub announced: bool,
}

impl Download {
    /// The title, or the link until that is known.
    pub fn name(&self) -> String {
        match &self.title {
            Some(title) => title.clone(),
            None => format!("youtu.be/{}", self.video_id),
        }
    }
}

/// A Download as it is stored on disk. Without a file or reason it is unfinished.
#[derive(Serialize, Deserialize)]
struct Record {
    video_id: String,
    title: Option<String>,
    file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// Every Download in the list, kept on disk until removed or cancelled.
pub struct Downloads {
    data: PathBuf,
    folder: PathBuf,
    // oldest first
    list: Vec<Download>,
    next_id: Id,
}

impl Downloads {
    /// Reads the list from `data`. `folder` is where videos are saved.
    pub fn load(data: PathBuf, folder: PathBuf) -> Self {
        let records = read_history(&data.join("history.json")).unwrap_or_else(|e| {
            eprintln!("cannot read the history: {e}");
            Vec::new()
        });
        let mut downloads = Self { data, folder, list: Vec::new(), next_id: 0 };
        for record in records {
            let id = downloads.push(record.video_id);
            let thumbnail = downloads.stored_thumbnail(id);
            if let Some(download) = downloads.get_mut(id) {
                download.title = record.title;
                download.thumbnail = thumbnail;
                download.state = match (record.file, record.reason) {
                    (Some(file), _) => State::Completed { file },
                    (None, Some(reason)) => State::Failed { reason },
                    (None, None) => State::Queued,
                };
            }
        }
        // left behind if the app quit while cancelling
        engine::remove_partials_except(&downloads.folder, |video_id| {
            downloads.list.iter().any(|d| {
                d.video_id == video_id && !matches!(d.state, State::Completed { .. })
            })
        });
        downloads
    }

    /// Adds a queued Download.
    pub fn add(&mut self, video_id: String) -> Id {
        let id = self.push(video_id);
        self.save();
        id
    }

    fn push(&mut self, video_id: String) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        self.list.push(Download {
            id,
            video_id,
            title: None,
            thumbnail: None,
            state: State::Queued,
            cancel: Cancel::default(),
            announced: false,
        });
        id
    }

    /// Returns whether this is the first time the user is told that the Download started.
    pub fn announce(&mut self, id: Id) -> bool {
        self.get_mut(id).is_some_and(|d| !mem::replace(&mut d.announced, true))
    }

    /// Puts a failed Download at the end of the queue.
    pub fn retry(&mut self, id: Id) {
        if let Some(index) = self.list.iter().position(|d| d.id == id) {
            let mut download = self.list.remove(index);
            download.state = State::Queued;
            download.announced = false;
            self.list.push(download);
            self.save();
        }
    }

    /// Stops an unfinished Download and takes it off the list.
    pub fn cancel(&mut self, id: Id) {
        // a notification can still offer to cancel when the Download has just ended
        if let Some(download) = self.get(id)
            && matches!(download.state, State::Queued | State::Active { .. })
        {
            download.cancel.cancel();
            self.remove(id);
        }
    }

    pub fn get(&self, id: Id) -> Option<&Download> {
        self.list.iter().find(|d| d.id == id)
    }

    fn get_mut(&mut self, id: Id) -> Option<&mut Download> {
        self.list.iter_mut().find(|d| d.id == id)
    }

    /// Unfinished Downloads in the order they run, then finished ones with the newest first.
    pub fn in_display_order(&self) -> impl Iterator<Item = &Download> {
        let unfinished = |d: &&Download| matches!(d.state, State::Queued | State::Active { .. });
        self.list
            .iter()
            .filter(unfinished)
            .chain(self.list.iter().rev().filter(move |d| !unfinished(d)))
    }

    /// Follows what the engine reports about an active Download.
    pub fn update(&mut self, id: Id, event: Event) {
        let Some(download) = self.get_mut(id) else {
            return;
        };
        match event {
            Event::Started => download.state = State::Active { percent: 0 },
            Event::Title(title) => {
                download.title = Some(title);
                self.save();
            }
            Event::Thumbnail(png) => self.set_thumbnail(id, &png),
            Event::Progress(percent) => download.state = State::Active { percent },
        }
    }

    pub fn fail(&mut self, id: Id, reason: String) {
        if let Some(download) = self.get_mut(id) {
            download.state = State::Failed { reason };
            self.save();
        }
    }

    fn set_thumbnail(&mut self, id: Id, png: &[u8]) {
        let Some(path) = self.get(id).map(|d| self.thumbnail_path(&d.video_id)) else {
            return;
        };
        if let Err(e) = write(&path, png) {
            eprintln!("cannot save the thumbnail: {e}");
        }
        let thumbnail = self.stored_thumbnail(id);
        if let Some(download) = self.get_mut(id) {
            download.thumbnail = thumbnail;
        }
    }

    pub fn complete(&mut self, id: Id, file: PathBuf) {
        // the end of the list is the newest, so finishing moves the Download there
        if let Some(index) = self.list.iter().position(|d| d.id == id) {
            let mut download = self.list.remove(index);
            download.state = State::Completed { file };
            self.list.push(download);
            self.save();
        }
    }

    /// Takes a Download off the list, with its partial file. A finished file stays.
    pub fn remove(&mut self, id: Id) {
        let Some(index) = self.list.iter().position(|d| d.id == id) else {
            return;
        };
        let removed = self.list.remove(index);
        if self.list.iter().all(|d| d.video_id != removed.video_id) {
            let _ = fs::remove_file(self.thumbnail_path(&removed.video_id));
            engine::remove_partial(&self.folder, &removed.video_id);
        }
        self.save();
    }

    fn thumbnail_path(&self, video_id: &str) -> PathBuf {
        self.data.join("thumbnails").join(format!("{video_id}.png"))
    }

    fn stored_thumbnail(&self, id: Id) -> Option<image::Handle> {
        let path = self.thumbnail_path(&self.get(id)?.video_id);
        path.exists().then(|| image::Handle::from_path(path))
    }

    fn save(&self) {
        let records: Vec<_> = self
            .list
            .iter()
            .map(|d| {
                let (file, reason) = match &d.state {
                    State::Completed { file } => (Some(file.clone()), None),
                    State::Failed { reason } => (None, Some(reason.clone())),
                    State::Queued | State::Active { .. } => (None, None),
                };
                Record { video_id: d.video_id.clone(), title: d.title.clone(), file, reason }
            })
            .collect();
        let saved = serde_json::to_vec_pretty(&records)
            .map_err(io::Error::from)
            .and_then(|json| write(&self.data.join("history.json"), &json));
        if let Err(e) = saved {
            eprintln!("cannot save the history: {e}");
        }
    }
}

fn read_history(file: &Path) -> io::Result<Vec<Record>> {
    let json = match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        json => json?,
    };
    serde_json::from_slice(&json).map_err(|e| {
        // the next save would replace it
        let _ = fs::rename(file, file.with_extension("json.damaged"));
        e.into()
    })
}

/// Replaces the file in one step, so that quitting halfway leaves the old one intact.
fn write(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    fs::write(&new, bytes)?;
    fs::rename(&new, file)
}
