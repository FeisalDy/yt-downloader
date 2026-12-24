use std::collections::HashMap;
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
use iced::{Center, Element, Fill, Size, Task, clipboard, window};

use crate::autostart::Autostart;
use crate::downloads::{Download, Downloads, Id, State};
use crate::engine::{Cancel, Event, Format, Quality};
use crate::folder_dialog;
use crate::link;
use crate::notifications::{About, Notification};
use crate::settings::{DOWNLOADS_AT_ONCE, Settings};
use crate::watching::Watching;

// a longer sleep would end late, because it does not count the time the computer is suspended
const LONGEST_SLEEP: Duration = Duration::from_secs(5);
const CLIPBOARD_TRIES: u32 = 10;
const CLIPBOARD_RETRY_DELAY: Duration = Duration::from_millis(100);

/// A Download handed to the engine.
#[derive(Debug)]
pub struct StartedDownload {
    pub id: Id,
    pub video_id: String,
    pub folder: PathBuf,
    pub format: Format,
    pub quality: Quality,
    pub cancel: Cancel,
}

/// What the window shows below the Watching switch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    Downloads,
    Settings,
}

#[derive(Debug, Clone)]
pub enum Message {
    ShowWindow,
    WindowClosed(window::Id),
    WindowFocused(window::Id),
    /// What was in the clipboard when the window was opened.
    ClipboardChecked(Option<String>),
    ShowSection(Section),
    SystemTheme(theme::Mode),
    VideoLink { video_id: String, copied: Instant },
    /// The user wants a Duplicate at the quality set now.
    DownloadAgain { video_id: String, format: Format },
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
    ChooseFolder,
    /// The folder dialog was answered, or closed without choosing.
    FolderChosen(Result<Option<PathBuf>, String>),
    SetFormat(Format),
    SetQuality(Quality),
    SetDownloadsAtOnce(usize),
    SetQuitOnClose(bool),
    SetNotifyFinished(bool),
    SetStartWithComputer(bool),
}

pub struct App {
    downloads: Downloads,
    settings: Settings,
    autostart: Autostart,
    watching: Watching,
    engine: Sender<StartedDownload>,
    // what the engine has yet to finish, also if cancelled, with the video and format of each
    running: HashMap<Id, (String, Format)>,
    notifier: Sender<Notification>,
    window: Option<window::Id>,
    // if not, the clipboard is checked when the window is opened
    sees_copies: bool,
    // the window that was opened but has not had the focus yet, which reading the clipboard needs
    unchecked_window: Option<window::Id>,
    // the video whose link was found at the last check
    checked_video: Option<String>,
    section: Section,
    folder_error: Option<String>,
    system_theme: theme::Mode,
}

impl App {
    /// Starts with the history and settings found in the `data` folder. Downloads are sent to `engine`
    /// when it is their turn, unfinished ones from the last run first. `tray` is told whether Watching is Paused, and `notifier` what to tell the user.
    /// `sees_copies` is whether Video Links are reported as they are copied.
    pub fn load(
        data: PathBuf,
        default_folder: PathBuf,
        autostart: Autostart,
        sees_copies: bool,
        engine: Sender<StartedDownload>,
        tray: Sender<bool>,
        notifier: Sender<Notification>,
    ) -> Self {
        let watching = Watching::load(&data, tray);
        let settings = Settings::load(&data, default_folder);
        let downloads = Downloads::load(data, settings.folder(), settings.default_folder());
        let mut app = Self {
            downloads,
            settings,
            autostart,
            watching,
            engine,
            running: HashMap::new(),
            notifier,
            window: None,
            sees_copies,
            unchecked_window: None,
            checked_video: None,
            section: Section::Downloads,
            folder_error: None,
            system_theme: theme::Mode::None,
        };
        app.start_queued();
        app
    }

    /// Starts queued Downloads up to the limit, with the folder and quality set at this moment.
    fn start_queued(&mut self) {
        while self.running.len() < self.settings.downloads_at_once() {
            // two Downloads of one video in one format would write to the same partial file
            let next = self.downloads.in_display_order().find(|d| {
                matches!(d.state, State::Queued)
                    && self.running.values().all(|(video_id, format)| (video_id, *format) != (&d.video_id, d.format))
            });
            let Some(id) = next.map(|d| d.id) else {
                return;
            };
            let quality = self.settings.quality();
            // the quality can have changed, or another Download finished, while this one was waiting
            if let Some(download) = self.downloads.get(id)
                && let Some(repeated) =
                    self.downloads.duplicate(&download.video_id, download.format, quality, Some(id))
                && repeated.same_quality
                && !repeated.unfinished
            {
                self.show(About::Link(download.video_id.clone()), repeated.name, "Already downloaded", Vec::new());
                self.downloads.remove(id);
                continue;
            }
            self.downloads.start(id, self.settings.folder(), quality);
            let Some(download) = self.downloads.get(id) else {
                return;
            };
            let started = StartedDownload {
                id,
                video_id: download.video_id.clone(),
                folder: download.folder.clone(),
                format: download.format,
                quality,
                cancel: download.cancel.clone(),
            };
            self.running.insert(id, (started.video_id.clone(), started.format));
            if self.engine.send(started).is_err() {
                self.running.remove(&id);
                self.fail(id, "The engine has stopped".into());
            }
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ShowWindow => return self.show_window(),
            // showing the window again closes the previous one, which is not the user closing it
            Message::WindowClosed(id) => {
                if self.window == Some(id) {
                    self.window = None;
                    if self.settings.quit_on_close() {
                        return iced::exit();
                    }
                }
            }
            Message::WindowFocused(id) => {
                if self.unchecked_window.take_if(|unchecked| *unchecked == id).is_some() {
                    return read_clipboard(CLIPBOARD_TRIES).map(Message::ClipboardChecked);
                }
            }
            Message::ClipboardChecked(text) => {
                let video = text.and_then(|text| link::video_id(&text));
                // the same link still being there does not mean that it was copied again
                if video != self.checked_video {
                    self.checked_video.clone_from(&video);
                    if let Some(video_id) = video
                        && !self.watching.is_paused()
                    {
                        self.add_unless_duplicate(video_id, self.settings.format(), false);
                    }
                }
            }
            Message::ShowSection(section) => self.section = section,
            // iced also reports "none" whenever a window opens on Wayland, whatever the system uses
            Message::SystemTheme(theme::Mode::None) => {}
            Message::SystemTheme(mode) => self.system_theme = mode,
            Message::VideoLink { video_id, copied } => {
                if self.watching.reacts_to(copied) {
                    self.add_unless_duplicate(video_id, self.settings.format(), false);
                }
            }
            Message::DownloadAgain { video_id, format } => {
                self.close(About::Link(video_id.clone()));
                self.add_unless_duplicate(video_id, format, true);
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
            Message::Finished(id, result) => {
                self.running.remove(&id);
                match result {
                    Ok(file) => self.complete(id, file),
                    Err(reason) => self.fail(id, reason),
                }
                self.start_queued();
            }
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
                self.start_queued();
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
            Message::ChooseFolder => {
                self.folder_error = None;
                let current = self.settings.folder().to_owned();
                return on_thread(move || folder_dialog::choose(&current))
                    .map(|chosen| Message::FolderChosen(chosen.map_err(|e| e.to_string())));
            }
            Message::FolderChosen(Ok(None)) => {}
            Message::FolderChosen(Ok(Some(folder))) => {
                let name = folder.display().to_string();
                self.folder_error = self.settings.set_folder(folder).err().map(|e| {
                    eprintln!("cannot write to {name}: {e}");
                    format!("Files cannot be saved in {name}. Choose another folder.")
                });
            }
            Message::FolderChosen(Err(e)) => {
                eprintln!("cannot show the folder dialog: {e}");
                self.folder_error = Some("The folder dialog cannot be opened.".into());
            }
            Message::SetFormat(format) => self.settings.set_format(format),
            Message::SetQuality(quality) => self.settings.set_quality(quality),
            Message::SetDownloadsAtOnce(limit) => {
                self.settings.set_downloads_at_once(limit);
                self.start_queued();
            }
            Message::SetQuitOnClose(quit) => self.settings.set_quit_on_close(quit),
            Message::SetNotifyFinished(notify) => self.settings.set_notify_finished(notify),
            Message::SetStartWithComputer(on) => self.autostart.set(on),
        }
        Task::none()
    }

    /// Skips a Duplicate, but offers it if the quality differs. `accepted` is whether the user took that offer.
    fn add_unless_duplicate(&mut self, video_id: String, format: Format, accepted: bool) {
        if let Some(repeated) = self.downloads.duplicate(&video_id, format, self.settings.quality(), None)
            && (repeated.same_quality || !accepted)
        {
            let mut text = if repeated.unfinished { "Already in the list" } else { "Already downloaded" }.to_owned();
            let mut buttons = Vec::new();
            if !repeated.same_quality {
                text += ". Download again at the quality set now?";
                buttons.push(("Download again", Message::DownloadAgain { video_id: video_id.clone(), format }));
            }
            self.show(About::Link(video_id), repeated.name, &text, buttons);
            return;
        }
        self.downloads.add(video_id, format, self.settings.folder().to_owned());
        self.start_queued();
    }

    fn complete(&mut self, id: Id, file: PathBuf) {
        self.downloads.complete(id, file);
        if self.settings.notify_finished() {
            self.notify(id, "Download finished", vec![("Open folder", Message::OpenFolder(id))]);
        } else {
            // or it would keep saying that the Download started
            self.close_notification(id);
        }
    }

    fn fail(&mut self, id: Id, reason: String) {
        let text = format!("Download failed: {reason}");
        self.downloads.fail(id, reason);
        self.notify(id, &text, Vec::new());
    }

    fn close_notification(&self, id: Id) {
        self.close(About::Download(id));
    }

    fn close(&self, about: About) {
        // fails only if notifications cannot be shown at all
        let _ = self.notifier.send(Notification::Close(about));
    }

    fn show(&self, about: About, title: String, text: &str, buttons: Vec<(&'static str, Message)>) {
        // fails only if notifications cannot be shown at all
        let _ = self.notifier.send(Notification::Show { about, title, text: text.into(), buttons });
    }

    fn notify(&self, id: Id, text: &str, buttons: Vec<(&'static str, Message)>) {
        if let Some(download) = self.downloads.get(id) {
            self.show(About::Download(id), download.name(), text, buttons);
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
        if !self.sees_copies {
            self.unchecked_window = Some(id);
        }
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
        let watching = toggler(!self.watching.is_paused())
            .label("Watching")
            .on_toggle(|on| if on { Message::Resume } else { Message::PauseUntilResumed });
        let sections = row![
            choice("Downloads", Section::Downloads, self.section, Message::ShowSection),
            choice("Settings", Section::Settings, self.section, Message::ShowSection),
        ]
        .spacing(8);
        let limitation = (!self.sees_copies).then(|| {
            text("This desktop does not let apps see what you copy in the background. After copying a link, open this window again to download it.")
                .size(14)
        });
        let top = column![container(watching).id("watching"), limitation, sections].spacing(16);
        let section = match self.section {
            Section::Downloads => self.view_downloads(),
            Section::Settings => self.view_settings(),
        };
        column![container(top).padding([0, 20]), section]
            .spacing(16)
            .padding([20, 0])
            .into()
    }

    fn view_downloads(&self) -> Element<'_, Message> {
        let mut rows = self.downloads.in_display_order().map(view_download).peekable();
        if rows.peek().is_none() {
            center(text("Copy a link to a YouTube video to download it.")).into()
        } else {
            scrollable(column(rows).spacing(16).padding([0, 20])).width(Fill).height(Fill).into()
        }
    }

    fn view_settings(&self) -> Element<'_, Message> {
        let settings = &self.settings;
        let folder = text(settings.folder().display().to_string()).wrapping(text::Wrapping::WordOrGlyph);
        let change = button(text("Change").size(14)).style(button::secondary).on_press(Message::ChooseFolder);
        let error = self.folder_error.as_ref().map(|error| text(error).size(14).style(text::danger));
        let format = [("Video (MP4)", Format::Video), ("Audio only (M4A)", Format::Audio)]
            .map(|(label, value)| choice(label, value, settings.format(), Message::SetFormat));
        let quality = [("720p", Quality::P720), ("1080p", Quality::P1080), ("Best", Quality::Best)]
            .map(|(label, value)| choice(label, value, settings.quality(), Message::SetQuality));
        let at_once = DOWNLOADS_AT_ONCE
            .map(|limit| choice(limit.to_string(), limit, settings.downloads_at_once(), Message::SetDownloadsAtOnce));
        let close = [("Keep running", false), ("Quit", true)]
            .map(|(label, value)| choice(label, value, settings.quit_on_close(), Message::SetQuitOnClose));
        let autostart = toggler(self.autostart.is_on()).on_toggle(Message::SetStartWithComputer);
        let notify = toggler(settings.notify_finished()).on_toggle(Message::SetNotifyFinished);
        let rows = column![
            setting("Download folder", column![folder, change, error].spacing(8)),
            setting("Format", row(format).spacing(8)),
            setting("Maximum quality", row(quality).spacing(8)),
            setting("Downloads at once", row(at_once).spacing(8)),
            setting("Close button", row(close).spacing(8)),
            setting("Start with computer", container(autostart).id("start-with-computer")),
            setting("Notify when finished", container(notify).id("notify-finished")),
        ];
        scrollable(rows.spacing(20).padding([0, 20])).width(Fill).height(Fill).into()
    }
}

/// Reads the clipboard for a window that just got the focus. Tries again if there is nothing, because
/// iced can learn about the focus before its clipboard does.
fn read_clipboard(tries: u32) -> Task<Option<String>> {
    clipboard::read().then(move |text| {
        if text.is_some() || tries <= 1 {
            return Task::done(text);
        }
        on_thread(|| thread::sleep(CLIPBOARD_RETRY_DELAY)).then(move |()| read_clipboard(tries - 1))
    })
}

/// Does something that takes long without holding up the window.
fn on_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    let (done, ended) = oneshot::channel();
    thread::spawn(move || done.send(work()));
    // without a result only if the work panicked
    Task::future(ended).then(|result| result.map_or_else(|_| Task::none(), Task::done))
}

fn wait_until(end: SystemTime) -> Task<()> {
    on_thread(move || {
        while let Ok(left) = end.duration_since(SystemTime::now())
            && !left.is_zero()
        {
            thread::sleep(left.min(LONGEST_SLEEP));
        }
    })
}

/// One of several buttons, of which the current one stands out.
fn choice<'a, T: Copy + PartialEq>(
    label: impl text::IntoFragment<'a>,
    value: T,
    current: T,
    message: impl Fn(T) -> Message,
) -> Element<'a, Message> {
    let style = if value == current { button::primary } else { button::secondary };
    button(text(label).size(14)).style(style).on_press(message(value)).into()
}

fn setting<'a>(label: &'a str, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    row![text(label).width(180), control.into()].spacing(16).into()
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
