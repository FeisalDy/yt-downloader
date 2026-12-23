use std::io;
use std::path::{Path, PathBuf};
use std::fs;

use iced::widget::image;
use serde::{Deserialize, Serialize};

use crate::engine::Event;

pub type Id = u64;

pub enum State {
    Queued,
    Active { percent: u8 },
    Completed { file: PathBuf },
    Failed,
}

pub struct Download {
    pub id: Id,
    pub video_id: String,
    pub title: Option<String>,
    pub thumbnail: Option<image::Handle>,
    pub state: State,
}

/// A completed Download as it is stored on disk.
#[derive(Serialize, Deserialize)]
struct Record {
    video_id: String,
    title: Option<String>,
    file: PathBuf,
}

/// Every Download in the list. Completed ones are kept on disk until removed.
pub struct Downloads {
    data: PathBuf,
    // oldest first
    list: Vec<Download>,
    next_id: Id,
}

impl Downloads {
    pub fn load(data: PathBuf) -> Self {
        let records = read_history(&data.join("history.json")).unwrap_or_else(|e| {
            eprintln!("cannot read the history: {e}");
            Vec::new()
        });
        let mut downloads = Self { data, list: Vec::new(), next_id: 0 };
        for record in records {
            let id = downloads.add(record.video_id);
            let thumbnail = downloads.stored_thumbnail(id);
            if let Some(download) = downloads.get_mut(id) {
                download.title = record.title;
                download.thumbnail = thumbnail;
                download.state = State::Completed { file: record.file };
            }
        }
        downloads
    }

    /// Adds a queued Download.
    pub fn add(&mut self, video_id: String) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        self.list.push(Download { id, video_id, title: None, thumbnail: None, state: State::Queued });
        id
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
            Event::Title(title) => download.title = Some(title),
            Event::Thumbnail(png) => self.set_thumbnail(id, &png),
            Event::Progress(percent) => download.state = State::Active { percent },
        }
    }

    pub fn fail(&mut self, id: Id, reason: &str) {
        if let Some(download) = self.get_mut(id) {
            eprintln!("{}: {reason}", download.video_id);
            download.state = State::Failed;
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

    /// Takes a Download off the list. The downloaded file stays.
    pub fn remove(&mut self, id: Id) {
        let Some(index) = self.list.iter().position(|d| d.id == id) else {
            return;
        };
        let removed = self.list.remove(index);
        if self.list.iter().all(|d| d.video_id != removed.video_id) {
            let _ = fs::remove_file(self.thumbnail_path(&removed.video_id));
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
            .filter_map(|d| match &d.state {
                State::Completed { file } => Some(Record {
                    video_id: d.video_id.clone(),
                    title: d.title.clone(),
                    file: file.clone(),
                }),
                _ => None,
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
