use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;

use iced::widget::{
    button, center, column, container, image, progress_bar, row, scrollable, space, text,
};
use iced::{Center, Element, Fill, Size, Task, window};

use crate::downloads::{Download, Downloads, Id, State};
use crate::engine::Event;

/// A Download handed to the engine.
#[derive(Debug)]
pub struct Job {
    pub id: Id,
    pub video_id: String,
}

#[derive(Debug, Clone)]
pub enum Message {
    ShowWindow,
    VideoLink(String),
    Engine(Id, Event),
    Finished(Id, Result<PathBuf, String>),
    OpenFile(Id),
    OpenFolder(Id),
    Remove(Id),
}

pub struct App {
    downloads: Downloads,
    queue: Sender<Job>,
    window: Option<window::Id>,
}

impl App {
    /// Starts with the history found in the `data` folder. New Downloads are sent to `queue`.
    pub fn load(data: PathBuf, queue: Sender<Job>) -> Self {
        Self { downloads: Downloads::load(data), queue, window: None }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ShowWindow => return self.show_window(),
            Message::VideoLink(video_id) => {
                let id = self.downloads.add(video_id.clone());
                if self.queue.send(Job { id, video_id }).is_err() {
                    self.fail(id, "the engine has stopped");
                }
            }
            Message::Engine(id, Event::Thumbnail(png)) => self.downloads.set_thumbnail(id, &png),
            Message::Engine(id, event) => {
                if let Some(download) = self.downloads.get_mut(id) {
                    match event {
                        Event::Started => download.state = State::Active { percent: 0 },
                        Event::Title(title) => download.title = Some(title),
                        Event::Progress(percent) => download.state = State::Active { percent },
                        Event::Thumbnail(_) => {}
                    }
                }
            }
            Message::Finished(id, Ok(file)) => self.downloads.complete(id, file),
            Message::Finished(id, Err(e)) => self.fail(id, &e),
            Message::OpenFile(id) => {
                if let Some(file) = self.file(id) {
                    open(file);
                }
            }
            Message::OpenFolder(id) => {
                if let Some(folder) = self.file(id).and_then(Path::parent) {
                    open(folder);
                }
            }
            Message::Remove(id) => self.downloads.remove(id),
        }
        Task::none()
    }

    /// Wayland does not let an app raise its own window, but a new window does appear on top.
    fn show_window(&mut self) -> Task<Message> {
        let (id, opened) = window::open(window::Settings {
            size: Size::new(800.0, 600.0),
            min_size: Some(Size::new(560.0, 300.0)),
            platform_specific: window::settings::PlatformSpecific {
                application_id: "yt-downloader".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        // closing a window the user has already closed does nothing
        let previous = self.window.replace(id).map_or(Task::none(), window::close);
        Task::batch([opened.discard(), previous])
    }

    fn fail(&mut self, id: Id, reason: &str) {
        if let Some(download) = self.downloads.get_mut(id) {
            eprintln!("{}: {reason}", download.video_id);
            download.state = State::Failed;
        }
    }

    fn file(&self, id: Id) -> Option<&Path> {
        match &self.downloads.get(id)?.state {
            State::Completed { file } => Some(file),
            _ => None,
        }
    }

    pub fn view(&self, _window: window::Id) -> Element<'_, Message> {
        let mut rows = self.downloads.in_display_order().map(view_download).peekable();
        let list: Element<_> = if rows.peek().is_none() {
            center(text("Copy a link to a YouTube video to download it.")).into()
        } else {
            scrollable(column(rows).spacing(16).padding([0, 20])).width(Fill).height(Fill).into()
        };
        column![container(text("Downloads").size(24)).padding([0, 20]), list]
            .spacing(16)
            .padding([20, 0])
            .into()
    }
}

fn view_download(download: &Download) -> Element<'_, Message> {
    let id = download.id;
    let thumbnail: Element<_> = match &download.thumbnail {
        Some(handle) => image(handle).width(120).height(68).into(),
        None => space().width(120).height(68).into(),
    };
    let title = match &download.title {
        Some(title) => title.clone(),
        None => format!("youtu.be/{}", download.video_id),
    };
    let action = |label, message| button(text(label).size(14)).style(button::secondary).on_press(message);
    let remove = action("Remove from list", Message::Remove(id));
    let details: Element<_> = match &download.state {
        State::Queued => text("Queued").size(14).into(),
        State::Active { percent } => row![
            progress_bar(0.0..=100.0, f32::from(*percent)).girth(8),
            text!("{percent}%").size(14),
        ]
        .spacing(12)
        .align_y(Center)
        .into(),
        State::Completed { .. } => row![
            action("Open file", Message::OpenFile(id)),
            action("Open folder", Message::OpenFolder(id)),
            remove,
        ]
        .spacing(8)
        .into(),
        State::Failed => row![text("Failed").size(14).style(text::danger), remove]
            .spacing(12)
            .align_y(Center)
            .into(),
    };
    let title = container(text(title).wrapping(text::Wrapping::None)).width(Fill).clip(true);
    row![thumbnail, column![title, details].spacing(8).width(Fill)]
        .spacing(16)
        .align_y(Center)
        .into()
}

/// Opens a file or folder in the user's default app.
fn open(path: &Path) {
    let spawned = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        // quitting stops our process group, which must not close the user's video player
        .process_group(0)
        .spawn();
    match spawned {
        Ok(mut child) => {
            thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("cannot open {}: {e}", path.display()),
    }
}
