use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{fs, mem};

use iced::widget::image;
use serde::{Deserialize, Serialize};

use crate::engine::{self, Cancel, Event, Format, Quality};
use crate::storage;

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
    pub format: Format,
    /// Where it is saved, with its partial file.
    pub folder: PathBuf,
    pub title: Option<String>,
    pub thumbnail: Option<image::Handle>,
    /// The setting it started with. None before that, and for files from before this was stored.
    quality: Option<Quality>,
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

    fn is_unfinished(&self) -> bool {
        matches!(self.state, State::Queued | State::Active { .. })
    }
}

/// The Download that a Duplicate would repeat.
pub struct Repeated {
    pub name: String,
    pub unfinished: bool,
    pub same_quality: bool,
}

/// A Download as it is stored on disk. Without a file or reason it is unfinished.
#[derive(Serialize, Deserialize)]
struct Record {
    video_id: String,
    #[serde(default)]
    format: Format,
    title: Option<String>,
    file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default)]
    folder: Option<PathBuf>,
    /// Only for completed Downloads, because others start with the quality set by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quality: Option<Quality>,
}

/// Every Download in the list, kept on disk until removed or cancelled.
pub struct Downloads {
    data: PathBuf,
    // oldest first
    list: Vec<Download>,
    next_id: Id,
}

impl Downloads {
    /// Reads the list from `data`. `folder` is where videos are saved now, and
    /// `default_folder` where they were before the user could choose.
    pub fn load(data: PathBuf, folder: &Path, default_folder: &Path) -> Self {
        let records: Vec<Record> = storage::read(&data.join("history.json"));
        let mut downloads = Self { data, list: Vec::new(), next_id: 0 };
        for record in records {
            let id = downloads.push(
                record.video_id,
                record.format,
                record.folder.unwrap_or_else(|| default_folder.to_owned()),
            );
            let thumbnail = downloads.stored_thumbnail(id);
            if let Some(download) = downloads.get_mut(id) {
                download.title = record.title;
                download.thumbnail = thumbnail;
                download.quality = record.quality;
                download.state = match (record.file, record.reason) {
                    (Some(file), _) => State::Completed { file },
                    (None, Some(reason)) => State::Failed { reason },
                    (None, None) => State::Queued,
                };
            }
        }
        // left behind if the app quit while cancelling
        let folders: BTreeSet<_> = downloads.list.iter().map(|d| d.folder.as_path()).chain([folder]).collect();
        for folder in folders {
            engine::remove_partials_except(folder, |name| {
                downloads.list.iter().any(|d| {
                    engine::partial_name(&d.video_id, d.format) == name
                        && d.folder == folder
                        && !matches!(d.state, State::Completed { .. })
                })
            });
        }
        downloads
    }

    /// Adds a queued Download.
    pub fn add(&mut self, video_id: String, format: Format, folder: PathBuf) {
        self.push(video_id, format, folder);
        self.save();
    }

    fn push(&mut self, video_id: String, format: Format, folder: PathBuf) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        self.list.push(Download {
            id,
            video_id,
            format,
            folder,
            title: None,
            thumbnail: None,
            quality: None,
            state: State::Queued,
            cancel: Cancel::default(),
            announced: false,
        });
        id
    }

    /// Finds what downloading a video would repeat, preferably a file at the same quality. Deleted files
    /// do not count, and neither does the Download `except`.
    pub fn duplicate(
        &self,
        video_id: &str,
        format: Format,
        quality: Quality,
        except: Option<Id>,
    ) -> Option<Repeated> {
        self.list
            .iter()
            .filter(|d| d.video_id == video_id && d.format == format && Some(d.id) != except)
            .filter(|d| match &d.state {
                State::Queued | State::Active { .. } => true,
                State::Completed { file } => file.exists(),
                State::Failed { .. } => false,
            })
            .map(|d| {
                let unfinished = d.is_unfinished();
                let same_quality = match d.quality {
                    // audio ignores the setting
                    _ if format == Format::Audio => true,
                    Some(started_with) => started_with == quality,
                    // one that has yet to start will use the current setting
                    None => unfinished,
                };
                Repeated { name: d.name(), unfinished, same_quality }
            })
            .max_by_key(|d| (d.same_quality, !d.unfinished))
    }

    /// Has to be called when a Download starts, with the quality setting it uses. It goes to
    /// `folder`, unless it continues from a partial file in the folder it had before.
    pub fn start(&mut self, id: Id, folder: &Path, quality: Quality) {
        let Some(download) = self.get_mut(id) else {
            return;
        };
        download.quality = Some(quality);
        if download.folder != folder
            && !engine::has_partial(&download.folder, &download.video_id, download.format)
        {
            download.folder = folder.to_owned();
            self.save();
        }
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
            download.quality = None;
            download.announced = false;
            self.list.push(download);
            self.save();
        }
    }

    /// Stops an unfinished Download and takes it off the list.
    pub fn cancel(&mut self, id: Id) {
        // a notification can still offer to cancel when the Download has just ended
        if let Some(download) = self.get(id)
            && download.is_unfinished()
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
        self.list
            .iter()
            .filter(|d| d.is_unfinished())
            .chain(self.list.iter().rev().filter(|d| !d.is_unfinished()))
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
        if let Err(e) = storage::write(&path, png) {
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
        }
        let partial = (&removed.video_id, removed.format, &removed.folder);
        if self.list.iter().all(|d| (&d.video_id, d.format, &d.folder) != partial) {
            engine::remove_partial(&removed.folder, &removed.video_id, removed.format);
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
                Record {
                    video_id: d.video_id.clone(),
                    format: d.format,
                    title: d.title.clone(),
                    file,
                    reason,
                    folder: Some(d.folder.clone()),
                    quality: d.quality.filter(|_| matches!(d.state, State::Completed { .. })),
                }
            })
            .collect();
        storage::save(&self.data.join("history.json"), &records);
    }
}
