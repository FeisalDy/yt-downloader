use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use iced::widget::{
    button, center, column, container, image, progress_bar, row, scrollable, space, text,
    toggler,
};
use iced::futures::channel::oneshot;
use iced::theme::{self, Theme};
use iced::{Center, Element, Fill, Size, Task, window};

use crate::downloads::{Download, Downloads, Id, State};
use crate::engine::{Cancel, Event};
use crate::notifications::Notification;
use crate::watching::Watching;

// a longer sleep would end late, because it does not count the time the computer is suspended
const LONGEST_SLEEP: Duration = Duration::from_secs(5);

/// A Download handed to the engine.
#[derive(Debug)]
pub struct QueuedDownload {
    pub id: Id,
    pub video_id: String,
    pub cancel: Cancel,
}

#[derive(Debug, Clone)]
pub enum Message {
    ShowWindow,
    SystemTheme(theme::Mode),
    VideoLink { video_id: String, copied: Instant },
    PauseFor(Duration),
    PauseUntilResumed,
    /// The time set for a pause has come.
    PauseEnded(SystemTime),
    Resume,
    Engine(Id, Event),
    Finished(Id, Result<PathBuf, String>),
    Cancel(Id),
    Retry(Id),
    OpenFile(Id),
    OpenFolder(Id),
    Remove(Id),
}

pub struct App {
    downloads: Downloads,
    watching: Watching,
    queue: Sender<QueuedDownload>,
    notifier: Sender<Notification>,
    window: Option<window::Id>,
    system_theme: theme::Mode,
}

impl App {
    /// Starts with the history found in the `data` folder. Downloads are sent to `queue`, unfinished
    /// ones from the last run first. `tray` is told whether Watching is Paused, and `notifier` what to tell the user.
    pub fn load(
        data: PathBuf,
        folder: &Path,
        queue: Sender<QueuedDownload>,
        tray: Sender<bool>,
        notifier: Sender<Notification>,
    ) -> Self {
        let watching = Watching::load(&data, tray);
        let downloads = Downloads::load(data, folder.to_owned());
        let mut app = Self {
            downloads,
            watching,
            queue,
            notifier,
            window: None,
            system_theme: theme::Mode::None,
        };
        let unfinished: Vec<_> = app
            .downloads
            .in_display_order()
            .filter(|d| matches!(d.state, State::Queued))
            .map(|d| d.id)
            .collect();
        for id in unfinished {
            app.enqueue(id);
        }
        app
    }

    fn enqueue(&mut self, id: Id) {
        let Some(download) = self.downloads.get(id) else {
            return;
        };
        let queued = QueuedDownload {
            id,
            video_id: download.video_id.clone(),
            cancel: download.cancel.clone(),
        };
        if self.queue.send(queued).is_err() {
            self.fail(id, "The engine has stopped".into());
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ShowWindow => return self.show_window(),
            // iced also reports "none" whenever a window opens on Wayland, whatever the system uses
            Message::SystemTheme(theme::Mode::None) => {}
            Message::SystemTheme(mode) => self.system_theme = mode,
            Message::VideoLink { video_id, copied } => {
                if self.watching.reacts_to(copied) {
                    let id = self.downloads.add(video_id);
                    self.enqueue(id);
                }
            }
            Message::PauseFor(duration) => {
                let end = SystemTime::now() + duration;
                self.watching.pause_until(end);
                return wait_until(end).map(move |()| Message::PauseEnded(end));
            }
            Message::PauseUntilResumed => self.watching.pause_until_resumed(),
            Message::PauseEnded(end) => self.watching.end_pause(end),
            Message::Resume => self.watching.resume(),
            Message::Engine(id, event) => {
                let has_title = matches!(event, Event::Title(_));
                self.downloads.update(id, event);
                if has_title && self.downloads.announce(id) {
                    let pause = Message::PauseFor(Duration::from_secs(60 * 60));
                    let buttons = vec![("Cancel", Message::Cancel(id)), ("Pause 1 hour", pause)];
                    self.notify(id, "Download started", buttons);
                }
            }
            Message::Finished(id, Ok(file)) => {
                self.downloads.complete(id, file);
                self.notify(id, "Download finished", vec![("Open folder", Message::OpenFolder(id))]);
            }
            Message::Finished(id, Err(reason)) => self.fail(id, reason),
            Message::Cancel(id) => {
                self.downloads.cancel(id);
                // it may have ended just before, and then its notification still counts
                if self.downloads.get(id).is_none() {
                    self.close_notification(id);
                }
            }
            Message::Retry(id) => {
                self.downloads.retry(id);
                self.close_notification(id);
                self.enqueue(id);
            }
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
            Message::Remove(id) => {
                self.downloads.remove(id);
                self.close_notification(id);
            }
        }
        Task::none()
    }

    fn fail(&mut self, id: Id, reason: String) {
        let text = format!("Download failed: {reason}");
        self.downloads.fail(id, reason);
        self.notify(id, &text, Vec::new());
    }

    fn close_notification(&self, id: Id) {
        // fails only if notifications cannot be shown at all
        let _ = self.notifier.send(Notification::Close(id));
    }

    fn notify(&self, id: Id, text: &str, buttons: Vec<(&'static str, Message)>) {
        if let Some(download) = self.downloads.get(id) {
            let title = download.name();
            // fails only if notifications cannot be shown at all
            let _ = self.notifier.send(Notification::Show { id, title, text: text.into(), buttons });
        }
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

    fn file(&self, id: Id) -> Option<&Path> {
        match &self.downloads.get(id)?.state {
            State::Completed { file } => Some(file),
            _ => None,
        }
    }

    pub fn theme(&self, _window: window::Id) -> Theme {
        match self.system_theme {
            theme::Mode::Dark => Theme::Dark,
            theme::Mode::Light | theme::Mode::None => Theme::Light,
        }
    }

    pub fn view(&self, _window: window::Id) -> Element<'_, Message> {
        let mut rows = self.downloads.in_display_order().map(view_download).peekable();
        let list: Element<_> = if rows.peek().is_none() {
            center(text("Copy a link to a YouTube video to download it.")).into()
        } else {
            scrollable(column(rows).spacing(16).padding([0, 20])).width(Fill).height(Fill).into()
        };
        let watching = toggler(!self.watching.is_paused())
            .label("Watching")
            .on_toggle(|on| if on { Message::Resume } else { Message::PauseUntilResumed });
        let top = column![container(watching).id("watching"), text("Downloads").size(24)].spacing(16);
        column![container(top).padding([0, 20]), list]
            .spacing(16)
            .padding([20, 0])
            .into()
    }
}

fn wait_until(end: SystemTime) -> Task<()> {
    let (done, ended) = oneshot::channel();
    thread::spawn(move || {
        while let Ok(left) = end.duration_since(SystemTime::now())
            && !left.is_zero()
        {
            thread::sleep(left.min(LONGEST_SLEEP));
        }
        let _ = done.send(());
    });
    Task::perform(ended, |_| ())
}

fn view_download(download: &Download) -> Element<'_, Message> {
    let id = download.id;
    let thumbnail: Element<_> = match &download.thumbnail {
        Some(handle) => image(handle).width(120).height(68).into(),
        None => space().width(120).height(68).into(),
    };
    let action = |label, message| button(text(label).size(14)).style(button::secondary).on_press(message);
    let remove = action("Remove from list", Message::Remove(id));
    let cancel = action("Cancel", Message::Cancel(id));
    let details: Element<_> = match &download.state {
        State::Queued => row![text("Queued").size(14), cancel].spacing(12).align_y(Center).into(),
        State::Active { percent } => row![
            progress_bar(0.0..=100.0, f32::from(*percent)).girth(8),
            text!("{percent}%").size(14),
            cancel,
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
        State::Failed { reason } => row![
            text(reason).size(14).style(text::danger),
            action("Retry", Message::Retry(id)),
            remove,
        ]
        .spacing(12)
        .align_y(Center)
        .into(),
    };
    let title = container(text(download.name()).wrapping(text::Wrapping::None)).width(Fill).clip(true);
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
