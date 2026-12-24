//! Clicks through the window without a display. Run by tests/run.sh, which puts a stand-in xdg-open on PATH.
use std::ffi::OsString;
use std::fs;
#[cfg(unix)]
use std::os::unix::{ffi::OsStringExt, fs::PermissionsExt};
#[cfg(windows)]
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, executor::block_on};
use iced::theme::{Mode, Theme};
use iced::{Task, window};
use iced_test::runtime::{Action, task};
use iced_test::{selector, simulator};
use yt_downloader::app::{App, Message, StartedDownload};
use yt_downloader::platform::autostart::Autostart;
use yt_downloader::engine::{Event, Format, Quality};
use yt_downloader::notifications::{About, Notification};

struct Running {
    app: App,
    started: Receiver<StartedDownload>,
    paused: Receiver<bool>,
    notifications: Receiver<Notification>,
}

fn start(data: &Path) -> Running {
    start_on_desktop(data, true)
}

/// Starts on a desktop like GNOME on Wayland, where only the focused app can read the clipboard.
fn start_without_seeing_copies(data: &Path) -> Running {
    start_on_desktop(data, false)
}

fn start_on_desktop(data: &Path, sees_copies: bool) -> Running {
    let (engine, started) = mpsc::channel();
    let (tray, paused) = mpsc::channel();
    let (notifier, notifications) = mpsc::channel();
    let autostart = Autostart::new(&data.join("config"));
    let app = App::load(data.to_owned(), data.join("videos"), autostart, sees_copies, engine, tray, notifier);
    Running { app, started, paused, notifications }
}

impl Running {
    fn send(&mut self, message: Message) {
        let _ = self.app.update(message);
    }

    fn send_link(&mut self, video_id: &str, copied: Instant) {
        self.send(Message::VideoLink { video_id: video_id.into(), copied });
    }

    fn copy(&mut self, video_id: &str) -> StartedDownload {
        self.send_link(video_id, Instant::now());
        self.started.try_recv().unwrap()
    }

    /// Lets every Download start as soon as it is copied.
    fn allow_five_at_once(&mut self) {
        self.send(Message::SetDownloadsAtOnce(5));
    }

    fn started_ids(&self) -> Vec<String> {
        self.started.try_iter().map(|download| download.video_id).collect()
    }

    fn ignores(&mut self, video_id: &str) -> bool {
        self.send_link(video_id, Instant::now());
        self.started.try_recv().is_err()
    }

    /// What the tray was last told.
    fn tray_is_paused(&self) -> bool {
        self.paused.try_iter().last().unwrap()
    }

    /// The title, text and button labels of the only new notification.
    fn notified(&self) -> (String, String, Vec<&'static str>) {
        let mut new = self.notifications.try_iter();
        let (Some(Notification::Show { title, text, buttons, .. }), None) = (new.next(), new.next()) else {
            panic!("expected one new notification");
        };
        (title, text, buttons.into_iter().map(|(label, _)| label).collect())
    }

    /// Presses a button of the last notification.
    fn press(&mut self, button: &str) {
        let Some(Notification::Show { buttons, .. }) = self.notifications.try_iter().last() else {
            panic!("no notification is shown");
        };
        let (_, message) = buttons.into_iter().find(|(label, _)| *label == button).unwrap();
        self.send(message);
    }

    fn open_window(&mut self) -> window::Id {
        let mut actions = task::into_stream(self.app.update(Message::ShowWindow)).unwrap();
        while let Some(action) = block_on(actions.next()) {
            if let Action::Window(iced_test::runtime::window::Action::Open(id, ..)) = action {
                return id;
            }
        }
        panic!("no window was opened");
    }

    /// Opens the window and gives it the focus. `clipboard` has what each attempt to read it gets.
    /// Returns how many attempts were made.
    fn open_window_with(&mut self, clipboard: &[Option<&str>]) -> usize {
        let id = self.open_window();
        self.focus(id, clipboard)
    }

    fn focus(&mut self, id: window::Id, clipboard: &[Option<&str>]) -> usize {
        let Some(mut actions) = task::into_stream(self.app.update(Message::WindowFocused(id))) else {
            return 0;
        };
        let mut reads = 0;
        while let Some(action) = block_on(actions.next()) {
            match action {
                Action::Clipboard(iced_test::runtime::clipboard::Action::Read { channel, .. }) => {
                    channel.send(clipboard[reads].map(Into::into)).unwrap();
                    reads += 1;
                }
                Action::Output(message) => self.send(message),
                _ => {}
            }
        }
        reads
    }

    fn click_watching_switch(&mut self) {
        self.click_switch("watching");
    }

    fn click_switch(&mut self, id: &'static str) {
        let mut ui = simulator(self.app.view(window::Id::unique()));
        ui.click(selector::id(id)).unwrap();
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            self.send(message);
        }
    }

    fn complete(&mut self, video_id: &str, title: &str, file: &Path) {
        let download = self.copy(video_id);
        self.send(Message::Engine(download.id, Event::Title(title.into())));
        self.send(Message::Finished(download.id, Ok(file.to_owned())));
    }

    fn shows(&self, text: &str) -> bool {
        simulator(self.app.view(window::Id::unique())).find(text).is_ok()
    }

    fn top_of(&self, text: &str) -> f32 {
        let found = simulator(self.app.view(window::Id::unique())).find(text).unwrap();
        found.bounds().y
    }

    fn click(&mut self, label: &str) {
        let mut ui = simulator(self.app.view(window::Id::unique()));
        ui.click(label).unwrap();
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            self.send(message);
        }
    }
}

fn empty_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("window").join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// Waits for the message a task ends with.
fn finish(task: Task<Message>) -> Message {
    match block_on(task::into_stream(task).unwrap().next()) {
        Some(Action::Output(message)) => message,
        _ => panic!("the task ended without a message"),
    }
}

fn appears(file: &Path) -> bool {
    (0..200).any(|_| {
        thread::sleep(Duration::from_millis(10));
        file.exists()
    })
}

#[test]
fn an_active_download_shows_its_title_and_progress() {
    let mut running = start(&empty_folder("active"));
    let download = running.copy("AAAAAAAAAAA");
    assert_eq!(download.video_id, "AAAAAAAAAAA");
    assert!(running.shows("Queued"));

    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    running.send(Message::Engine(download.id, Event::Progress(42)));

    assert!(running.shows("Me at the zoo"));
    assert!(running.shows("42%"));
}

#[test]
fn active_downloads_are_above_the_history_with_the_newest_first() {
    let data = empty_folder("order");
    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Older", &data.join("older.mp4"));
    running.complete("BBBBBBBBBBB", "Newer", &data.join("newer.mp4"));
    let download = running.copy("CCCCCCCCCCC");
    running.send(Message::Engine(download.id, Event::Title("Active".into())));

    assert!(running.top_of("Active") < running.top_of("Newer"));
    assert!(running.top_of("Newer") < running.top_of("Older"));
}

#[test]
fn the_history_survives_a_restart_until_a_row_is_removed() {
    let data = empty_folder("history");
    let file = data.join("video.mp4");
    fs::write(&file, "video").unwrap();
    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Tab\t\"quotes\" 日本語", &file);

    let mut running = start(&data);
    assert!(running.shows("Tab\t\"quotes\" 日本語"));

    running.click("Remove from list");
    assert!(!running.shows("Tab\t\"quotes\" 日本語"));
    assert!(!start(&data).shows("Tab\t\"quotes\" 日本語"));
    assert_eq!(fs::read_to_string(&file).unwrap(), "video");
}

#[test]
#[cfg_attr(windows, ignore = "would open a video player")]
fn a_completed_download_opens_its_file_and_folder() {
    let data = empty_folder("open");
    let folder = data.join("videos");
    fs::create_dir_all(&folder).unwrap();
    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Video", &folder.join("video.mp4"));

    running.click("Open file");
    assert!(appears(&folder.join("video.mp4.opened")));
    running.click("Open folder");
    assert!(appears(&data.join("videos.opened")));
}

#[test]
fn a_failed_download_shows_its_reason_until_removed() {
    let mut running = start(&empty_folder("failed"));
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Err("No internet connection".into())));

    assert!(running.shows("No internet connection"));
    assert!(!running.shows("Open file"));
    running.click("Remove from list");
    assert!(!running.shows("No internet connection"));
}

#[test]
fn a_failed_download_keeps_its_reason_after_a_restart_and_can_be_retried() {
    let data = empty_folder("retry");
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Err("No internet connection".into())));

    let mut running = start(&data);
    assert!(running.started.try_recv().is_err());
    assert!(running.shows("No internet connection"));

    running.click("Retry");
    assert!(running.shows("Queued"));
    assert!(!running.shows("No internet connection"));
    assert_eq!(running.started.try_recv().unwrap().video_id, "AAAAAAAAAAA");
}

#[test]
fn a_retried_download_goes_to_the_end_of_the_queue() {
    let mut running = start(&empty_folder("retry-order"));
    running.allow_five_at_once();
    let first = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(first.id, Event::Title("First".into())));
    running.send(Message::Finished(first.id, Err("No internet connection".into())));
    let second = running.copy("BBBBBBBBBBB");
    running.send(Message::Engine(second.id, Event::Title("Second".into())));

    running.click("Retry");
    assert!(running.top_of("Second") < running.top_of("First"));
}

#[test]
fn cancelling_a_queued_or_active_download_takes_it_off_the_list() {
    let data = empty_folder("cancel");
    let mut running = start(&data);
    running.allow_five_at_once();
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(active.id, Event::Progress(42)));
    let queued = running.copy("BBBBBBBBBBB");

    // the active one is on top
    running.click("Cancel");
    assert!(active.cancel.is_cancelled());
    assert!(!queued.cancel.is_cancelled());
    assert!(!running.shows("42%"));
    // what the engine still reports about it changes nothing
    running.send(Message::Engine(active.id, Event::Progress(43)));
    running.send(Message::Finished(active.id, Err("Cancelled".into())));
    assert!(!running.shows("43%"));
    assert!(!running.shows("Cancelled"));

    running.click("Cancel");
    assert!(queued.cancel.is_cancelled());
    assert!(start(&data).started.try_recv().is_err());
}

#[test]
fn unfinished_downloads_continue_in_order_after_a_restart() {
    let data = empty_folder("resume");
    let mut running = start(&data);
    running.allow_five_at_once();
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(active.id, Event::Started));
    running.send(Message::Engine(active.id, Event::Title("Me at the zoo".into())));
    running.copy("BBBBBBBBBBB");
    running.complete("CCCCCCCCCCC", "Done", &data.join("done.mp4"));

    let running = start(&data);
    assert!(running.shows("Me at the zoo"));
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA", "BBBBBBBBBBB"]);
}

fn leave_partial(data: &Path, video_id: &str) -> PathBuf {
    let partial = data.join("videos/.partial").join(video_id);
    fs::create_dir_all(&partial).unwrap();
    fs::write(partial.join("video.mp4.part"), "half").unwrap();
    partial
}

#[test]
fn removing_a_failed_download_removes_its_partial_file() {
    let data = empty_folder("remove-partial");
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    let partial = leave_partial(&data, "AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Err("No internet connection".into())));
    assert!(partial.exists());

    running.click("Remove from list");
    assert!(!partial.exists());
}

#[test]
fn starting_removes_only_partial_files_that_nothing_will_continue() {
    let data = empty_folder("sweep");
    let mut running = start(&data);
    running.allow_five_at_once();
    let failed = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(failed.id, Err("No internet connection".into())));
    running.copy("BBBBBBBBBBB");
    let kept = [leave_partial(&data, "AAAAAAAAAAA"), leave_partial(&data, "BBBBBBBBBBB")];
    let orphan = leave_partial(&data, "CCCCCCCCCCC");

    start(&data);
    assert!(kept.iter().all(|partial| partial.exists()));
    assert!(!orphan.exists());
}

#[test]
fn a_history_from_before_the_queue_is_still_read() {
    let data = empty_folder("old-history");
    let old = r#"[{"video_id": "AAAAAAAAAAA", "title": "Old", "file": "/videos/old.mp4"}]"#;
    fs::write(data.join("history.json"), old).unwrap();

    let running = start(&data);
    assert!(running.shows("Old"));
    assert!(running.shows("Open file"));
    assert!(running.started.try_recv().is_err());
}

#[test]
fn a_damaged_history_is_kept_aside() {
    let data = empty_folder("damaged");
    fs::write(data.join("history.json"), "[{\"video").unwrap();

    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Video", &data.join("video.mp4"));

    assert!(start(&data).shows("Video"));
    assert_eq!(fs::read_to_string(data.join("history.json.damaged")).unwrap(), "[{\"video");
}

#[test]
fn opening_a_window_keeps_the_system_theme() {
    let mut running = start(&empty_folder("theme"));
    let theme = |running: &Running| running.app.theme(window::Id::unique());

    running.send(Message::SystemTheme(Mode::Dark));
    assert_eq!(theme(&running), Theme::Dark);
    // what iced reports when a window opens on Wayland
    running.send(Message::SystemTheme(Mode::None));
    assert_eq!(theme(&running), Theme::Dark);
    running.send(Message::SystemTheme(Mode::Light));
    assert_eq!(theme(&running), Theme::Light);
}

#[test]
fn links_copied_while_paused_are_ignored_even_after_resuming() {
    let mut running = start(&empty_folder("paused"));
    assert!(!running.tray_is_paused());

    running.send(Message::PauseUntilResumed);
    assert!(running.tray_is_paused());
    assert!(running.ignores("AAAAAAAAAAA"));

    running.send(Message::Resume);
    assert!(!running.tray_is_paused());
    assert!(running.started.try_recv().is_err());
    assert!(!running.shows("youtu.be/AAAAAAAAAAA"));
    assert!(!running.ignores("BBBBBBBBBBB"));
}

#[test]
fn a_link_copied_while_paused_but_read_after_resuming_is_ignored() {
    let mut running = start(&empty_folder("late-link"));
    running.send(Message::PauseUntilResumed);
    let copied = Instant::now();
    running.send(Message::Resume);

    running.send_link("AAAAAAAAAAA", copied);
    assert!(running.started.try_recv().is_err());
}

#[test]
fn the_window_switch_and_the_tray_agree() {
    let mut running = start(&empty_folder("switch"));

    running.click_watching_switch();
    assert!(running.tray_is_paused());
    assert!(running.ignores("AAAAAAAAAAA"));
    running.click_watching_switch();
    assert!(!running.tray_is_paused());
    assert!(!running.ignores("AAAAAAAAAAA"));

    // the switch turns on again after the tray paused, and off after the tray resumed
    running.send(Message::PauseFor(Duration::from_secs(3600)));
    running.click_watching_switch();
    assert!(!running.tray_is_paused());
    running.send(Message::PauseUntilResumed);
    running.send(Message::Resume);
    running.click_watching_switch();
    assert!(running.tray_is_paused());
}

#[test]
fn a_timed_pause_ends_by_itself() {
    let mut running = start(&empty_folder("timed"));
    let pause = running.app.update(Message::PauseFor(Duration::from_millis(50)));
    assert!(running.tray_is_paused());
    assert!(running.ignores("AAAAAAAAAAA"));

    running.send(finish(pause));
    assert!(!running.tray_is_paused());
    assert!(!running.ignores("BBBBBBBBBBB"));
}

#[test]
fn a_pause_does_not_end_when_an_earlier_one_would_have() {
    for later in [Message::PauseFor(Duration::from_secs(3600)), Message::PauseUntilResumed] {
        let mut running = start(&empty_folder("earlier-pause"));
        let earlier = running.app.update(Message::PauseFor(Duration::from_millis(50)));
        running.send(Message::Resume);
        running.send(later);

        running.send(finish(earlier));
        assert!(running.tray_is_paused());
        assert!(running.ignores("AAAAAAAAAAA"));
    }
}

#[test]
fn only_a_pause_until_resumed_survives_a_restart() {
    let data = empty_folder("paused-restart");
    start(&data).send(Message::PauseUntilResumed);
    let mut running = start(&data);
    assert!(running.tray_is_paused());
    assert!(running.ignores("AAAAAAAAAAA"));

    running.send(Message::Resume);
    let mut running = start(&data);
    assert!(!running.tray_is_paused());

    running.send(Message::PauseFor(Duration::from_secs(3600)));
    assert!(!start(&data).tray_is_paused());
}

#[test]
fn pausing_leaves_active_and_queued_downloads_alone() {
    let data = empty_folder("paused-downloads");
    let mut running = start(&data);
    running.allow_five_at_once();
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(active.id, Event::Progress(42)));
    let queued = running.copy("BBBBBBBBBBB");

    running.send(Message::PauseUntilResumed);
    assert!(!active.cancel.is_cancelled());
    assert!(!queued.cancel.is_cancelled());
    running.send(Message::Engine(active.id, Event::Progress(43)));
    assert!(running.shows("43%"));
    assert!(running.shows("Queued"));

    // also when the app restarts while Paused
    assert_eq!(start(&data).started_ids(), ["AAAAAAAAAAA", "BBBBBBBBBBB"]);
}

#[test]
fn a_started_download_is_announced_once_with_its_title() {
    let mut running = start(&empty_folder("notify-started"));
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Started));
    assert!(running.notifications.try_recv().is_err());

    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    let buttons = vec!["Cancel", "Pause 1 hour"];
    assert_eq!(running.notified(), ("Me at the zoo".into(), "Download started".into(), buttons));

    // the engine tries again by itself
    running.send(Message::Engine(download.id, Event::Started));
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    assert!(running.notifications.try_recv().is_err());
}

#[test]
fn cancel_in_the_notification_cancels_the_download() {
    let data = empty_folder("notify-cancel");
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    let partial = leave_partial(&data, "AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));

    running.press("Cancel");
    assert!(download.cancel.is_cancelled());
    assert!(!partial.exists());
    assert!(!running.shows("Me at the zoo"));
    assert!(matches!(running.notifications.try_recv(), Ok(Notification::Close(About::Download(id))) if id == download.id));

    // the engine stopping is no failure to tell about
    running.send(Message::Finished(download.id, Err("Cancelled".into())));
    assert!(running.notifications.try_recv().is_err());
}

#[test]
fn cancel_pressed_too_late_changes_nothing() {
    let data = empty_folder("notify-late-cancel");
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Ok(data.join("video.mp4"))));

    running.send(Message::Cancel(download.id));
    assert!(running.shows("Open file"));
}

#[test]
fn pause_in_the_notification_lets_the_download_finish() {
    let data = empty_folder("notify-pause");
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));

    running.press("Pause 1 hour");
    assert!(running.tray_is_paused());
    assert!(running.ignores("BBBBBBBBBBB"));
    assert!(!download.cancel.is_cancelled());
    running.send(Message::Finished(download.id, Ok(data.join("video.mp4"))));
    assert!(running.shows("Open file"));
}

#[test]
fn a_finished_download_opens_its_folder_from_the_notification() {
    let data = empty_folder("notify-finished");
    let folder = data.join("videos");
    fs::create_dir_all(&folder).unwrap();
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    running.notified();

    running.send(Message::Finished(download.id, Ok(folder.join("video.mp4"))));
    let Ok(Notification::Show { title, text, mut buttons, .. }) = running.notifications.try_recv() else {
        panic!("finishing was not announced");
    };
    assert_eq!((title.as_str(), text.as_str()), ("Me at the zoo", "Download finished"));
    assert_eq!(buttons.len(), 1);
    let (label, message) = buttons.remove(0);
    assert_eq!(label, "Open folder");
    // would open Explorer
    if cfg!(unix) {
        running.send(message);
        assert!(appears(&data.join("videos.opened")));
    }
}

#[test]
fn a_failed_download_tells_the_reason_and_a_retry_is_announced_again() {
    let mut running = start(&empty_folder("notify-failed"));
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    running.notified();
    running.send(Message::Finished(download.id, Err("No internet connection".into())));
    let reason = "Download failed: No internet connection";
    assert_eq!(running.notified(), ("Me at the zoo".into(), reason.into(), vec![]));

    running.click("Retry");
    assert!(matches!(running.notifications.try_recv(), Ok(Notification::Close(About::Download(id))) if id == download.id));
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    assert_eq!(running.notified().1, "Download started");
}

#[test]
fn a_download_that_fails_before_its_title_is_known_is_named_by_its_link() {
    let mut running = start(&empty_folder("notify-private"));
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Err("This video is private".into())));
    assert_eq!(running.notified().0, "youtu.be/AAAAAAAAAAA");
}

/// Whether the task ends the app.
fn quits(task: Task<Message>) -> bool {
    task::into_stream(task).is_some_and(|mut actions| matches!(block_on(actions.next()), Some(Action::Exit)))
}

#[test]
fn downloads_beyond_the_limit_wait_until_another_ends() {
    let mut running = start(&empty_folder("limit"));
    let first = running.copy("AAAAAAAAAAA");
    running.send_link("BBBBBBBBBBB", Instant::now());
    running.send_link("CCCCCCCCCCC", Instant::now());
    assert!(running.started_ids().is_empty());

    running.send(Message::Finished(first.id, Err("This video is private".into())));
    assert_eq!(running.started_ids(), ["BBBBBBBBBBB"]);
}

#[test]
fn a_higher_limit_starts_waiting_downloads_at_once_and_survives_a_restart() {
    let data = empty_folder("limit-raised");
    let mut running = start(&data);
    for video_id in ["AAAAAAAAAAA", "BBBBBBBBBBB", "CCCCCCCCCCC", "DDDDDDDDDDD"] {
        running.send_link(video_id, Instant::now());
    }
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA"]);

    running.click("Settings");
    running.click("3");
    assert_eq!(running.started_ids(), ["BBBBBBBBBBB", "CCCCCCCCCCC"]);
    assert_eq!(start(&data).started_ids(), ["AAAAAAAAAAA", "BBBBBBBBBBB", "CCCCCCCCCCC"]);
}

#[test]
fn a_lower_limit_lets_active_downloads_finish() {
    let mut running = start(&empty_folder("limit-lowered"));
    running.allow_five_at_once();
    let first = running.copy("AAAAAAAAAAA");
    let second = running.copy("BBBBBBBBBBB");
    running.send(Message::SetDownloadsAtOnce(1));
    assert!(!second.cancel.is_cancelled());

    running.send_link("CCCCCCCCCCC", Instant::now());
    running.send(Message::Finished(first.id, Err("This video is private".into())));
    assert!(running.started_ids().is_empty());
    running.send(Message::Finished(second.id, Err("This video is private".into())));
    assert_eq!(running.started_ids(), ["CCCCCCCCCCC"]);
}

#[test]
fn the_same_video_never_downloads_twice_at_once() {
    let mut running = start(&empty_folder("same-video"));
    running.allow_five_at_once();
    let first = running.copy("AAAAAAAAAAA");
    // cancelled, but the engine has yet to stop and remove the partial file
    running.send(Message::Cancel(first.id));
    running.send_link("AAAAAAAAAAA", Instant::now());
    running.send_link("BBBBBBBBBBB", Instant::now());
    assert_eq!(running.started_ids(), ["BBBBBBBBBBB"]);

    running.send(Message::Finished(first.id, Err("Cancelled".into())));
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA"]);
}

#[test]
fn quality_applies_to_the_next_download_and_survives_a_restart() {
    let data = empty_folder("quality");
    let mut running = start(&data);
    let first = running.copy("AAAAAAAAAAA");
    assert_eq!(first.quality, Quality::P1080);
    running.send_link("BBBBBBBBBBB", Instant::now());

    running.click("Settings");
    running.click("720p");
    running.send(Message::Finished(first.id, Ok(data.join("video.mp4"))));
    assert_eq!(running.started.try_recv().unwrap().quality, Quality::P720);

    running.click("Best");
    assert_eq!(start(&data).started.try_recv().unwrap().quality, Quality::Best);
}

#[test]
fn a_download_keeps_the_format_that_was_set_when_its_link_was_copied() {
    let data = empty_folder("format");
    let mut running = start(&data);
    let first = running.copy("AAAAAAAAAAA");
    assert_eq!(first.format, Format::Video);
    running.send_link("BBBBBBBBBBB", Instant::now());

    running.click("Settings");
    running.click("Audio only (M4A)");
    running.send_link("CCCCCCCCCCC", Instant::now());
    running.send(Message::Finished(first.id, Ok(data.join("video.mp4"))));
    assert_eq!(running.started.try_recv().unwrap().format, Format::Video);

    let mut running = start(&data);
    let second = running.started.try_recv().unwrap();
    assert_eq!((second.video_id.as_str(), second.format), ("BBBBBBBBBBB", Format::Video));
    running.send(Message::Finished(second.id, Ok(data.join("video.mp4"))));
    let third = running.started.try_recv().unwrap();
    assert_eq!((third.video_id.as_str(), third.format), ("CCCCCCCCCCC", Format::Audio));

    running.send(Message::Finished(third.id, Ok(data.join("audio.m4a"))));
    assert_eq!(running.copy("DDDDDDDDDDD").format, Format::Audio);
}

#[test]
fn both_formats_of_a_video_download_side_by_side_with_their_own_partial_files() {
    let data = empty_folder("both-formats");
    let mut running = start(&data);
    running.allow_five_at_once();
    let video = running.copy("AAAAAAAAAAA");
    running.send(Message::SetFormat(Format::Audio));
    let audio = running.copy("AAAAAAAAAAA");
    assert_eq!((video.format, audio.format), (Format::Video, Format::Audio));

    let partials = [leave_partial(&data, "AAAAAAAAAAA"), leave_partial(&data, "AAAAAAAAAAA.m4a")];
    let running_again = start(&data);
    assert_eq!(running_again.started_ids().len(), 2);
    assert!(partials.iter().all(|partial| partial.exists()));

    running.send(Message::Cancel(audio.id));
    assert!(partials[0].exists());
    assert!(!partials[1].exists());
}

#[test]
fn a_chosen_folder_is_used_from_then_on_and_existing_files_stay() {
    let data = empty_folder("folder");
    let (old, new) = (data.join("videos"), data.join("elsewhere"));
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(&new).unwrap();
    fs::write(old.join("video.mp4"), "video").unwrap();
    let mut running = start(&data);
    running.click("Settings");
    assert!(running.shows(old.to_str().unwrap()));

    running.send(Message::FolderChosen(Ok(Some(new.clone()))));
    assert!(running.shows(new.to_str().unwrap()));
    assert_eq!(running.copy("AAAAAAAAAAA").folder, new);
    assert_eq!(fs::read_to_string(old.join("video.mp4")).unwrap(), "video");
    assert_eq!(fs::read_dir(&new).unwrap().count(), 0);
    assert_eq!(start(&data).started.try_recv().unwrap().folder, new);
}

#[test]
fn closing_the_folder_dialog_changes_nothing() {
    let data = empty_folder("folder-cancelled");
    let mut running = start(&data);
    running.send(Message::FolderChosen(Ok(None)));
    assert_eq!(running.copy("AAAAAAAAAAA").folder, data.join("videos"));
}

#[test]
fn a_folder_that_cannot_be_written_to_is_refused_with_a_message() {
    let data = empty_folder("folder-refused");
    let locked = data.join("locked");
    // on Windows a missing folder has to do, because folders there cannot be made read-only like this
    #[cfg(unix)]
    {
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    }
    let mut running = start(&data);
    running.click("Settings");

    running.send(Message::FolderChosen(Ok(Some(locked.clone()))));
    let message = format!("Files cannot be saved in {}. Choose another folder.", locked.display());
    assert!(running.shows(&message));
    assert_eq!(running.copy("AAAAAAAAAAA").folder, data.join("videos"));

    running.send(Message::FolderChosen(Ok(Some(data.clone()))));
    assert!(!running.shows(&message));
}

#[test]
fn a_download_with_a_partial_file_continues_in_its_old_folder() {
    let data = empty_folder("folder-partial");
    let new = data.join("elsewhere");
    fs::create_dir_all(&new).unwrap();
    let mut running = start(&data);
    running.allow_five_at_once();
    running.copy("AAAAAAAAAAA");
    let failed = running.copy("BBBBBBBBBBB");
    let partials = [leave_partial(&data, "AAAAAAAAAAA"), leave_partial(&data, "BBBBBBBBBBB")];
    running.send(Message::Finished(failed.id, Err("No internet connection".into())));
    running.send(Message::FolderChosen(Ok(Some(new.clone()))));

    let mut running = start(&data);
    assert_eq!(running.started.try_recv().unwrap().folder, data.join("videos"));
    running.click("Retry");
    assert_eq!(running.started.try_recv().unwrap().folder, data.join("videos"));
    assert!(partials.iter().all(|partial| partial.exists()));
}

#[test]
fn a_retry_without_a_partial_file_uses_the_new_folder() {
    let data = empty_folder("folder-retry");
    let new = data.join("elsewhere");
    fs::create_dir_all(&new).unwrap();
    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(download.id, Err("The disk is full".into())));
    running.send(Message::FolderChosen(Ok(Some(new.clone()))));

    running.click("Retry");
    assert_eq!(running.started.try_recv().unwrap().folder, new);
}

#[cfg(unix)]
fn not_unicode() -> OsString {
    OsString::from_vec(b"caf\xe9".to_vec())
}

#[cfg(windows)]
fn not_unicode() -> OsString {
    OsString::from_wide(&[0xd800])
}

#[test]
fn a_folder_whose_name_cannot_be_stored_is_refused() {
    let data = empty_folder("folder-name");
    let folder = data.join(not_unicode());
    fs::create_dir_all(&folder).unwrap();
    let mut running = start(&data);
    running.send(Message::FolderChosen(Ok(Some(folder))));
    assert_eq!(running.copy("AAAAAAAAAAA").folder, data.join("videos"));
}

#[test]
fn a_history_from_before_the_settings_belongs_to_the_default_folder() {
    let data = empty_folder("folder-old-history");
    let old = r#"[{"video_id": "AAAAAAAAAAA", "title": "Old", "file": null, "reason": "No internet connection"}]"#;
    fs::write(data.join("history.json"), old).unwrap();
    fs::write(data.join("settings.json"), format!(r#"{{"folder": {data:?}}}"#)).unwrap();
    let partial = leave_partial(&data, "AAAAAAAAAAA");

    start(&data).click("Remove from list");
    assert!(!partial.exists());
}

#[test]
fn a_history_from_before_audio_downloads_is_video() {
    let data = empty_folder("format-old-history");
    let old = r#"[{"video_id": "AAAAAAAAAAA", "title": "Old", "file": null}]"#;
    fs::write(data.join("history.json"), old).unwrap();
    fs::write(data.join("settings.json"), r#"{"format": "audio"}"#).unwrap();
    assert_eq!(start(&data).started.try_recv().unwrap().format, Format::Video);
}

#[test]
fn closing_the_window_quits_only_when_set_to() {
    let data = empty_folder("close-button");
    let mut running = start(&data);
    let window = running.open_window();
    assert!(!quits(running.app.update(Message::WindowClosed(window))));

    running.click("Settings");
    running.click("Quit");
    let mut running = start(&data);
    let first = running.open_window();
    // showing the window again replaces it, which is not the user closing it
    let second = running.open_window();
    assert!(!quits(running.app.update(Message::WindowClosed(first))));
    assert!(quits(running.app.update(Message::WindowClosed(second))));

    running.click("Settings");
    running.click("Keep running");
    let window = running.open_window();
    assert!(!quits(running.app.update(Message::WindowClosed(window))));
}

#[test]
fn only_the_finished_notification_can_be_silenced() {
    let data = empty_folder("silenced");
    let mut running = start(&data);
    running.click("Settings");
    running.click_switch("notify-finished");

    let mut running = start(&data);
    let download = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(download.id, Event::Title("Me at the zoo".into())));
    assert_eq!(running.notified().1, "Download started");
    running.send(Message::Finished(download.id, Ok(data.join("video.mp4"))));
    // otherwise it would still say that the Download started
    assert!(matches!(running.notifications.try_recv(), Ok(Notification::Close(About::Download(id))) if id == download.id));
    assert!(running.notifications.try_recv().is_err());

    let download = running.copy("BBBBBBBBBBB");
    running.send(Message::Finished(download.id, Err("This video is private".into())));
    assert_eq!(running.notified().1, "Download failed: This video is private");
}

#[cfg(windows)]
#[test]
fn the_app_starts_with_the_computer_only_when_set_to() {
    let data = empty_folder("autostart");
    let shortcut = data.join("config/Microsoft/Windows/Start Menu/Programs/Startup/YT Downloader.lnk");
    let mut running = start(&data);
    running.click("Settings");
    assert!(!shortcut.exists());

    running.click_switch("start-with-computer");
    assert!(shortcut.exists());

    let mut running = start(&data);
    running.click("Settings");
    running.click_switch("start-with-computer");
    assert!(!shortcut.exists());
}

#[cfg(unix)]
#[test]
fn the_app_starts_with_the_computer_only_when_set_to() {
    let data = empty_folder("autostart");
    let entry = data.join("config/autostart/yt-downloader.desktop");
    let mut running = start(&data);
    running.click("Settings");
    assert!(running.shows("Start with computer"));
    assert!(!entry.exists());

    running.click_switch("start-with-computer");
    let written = fs::read_to_string(&entry).unwrap();
    assert!(written.lines().any(|line| line == "Exec=/usr/bin/yt-downloader"));
    // makes the desktop skip the entry once the app is uninstalled
    assert!(written.lines().any(|line| line == "TryExec=/usr/bin/yt-downloader"));

    let mut running = start(&data);
    running.click("Settings");
    running.click_switch("start-with-computer");
    assert!(!entry.exists());
}

#[cfg(unix)]
#[test]
fn start_with_computer_can_be_turned_on_again_after_the_desktop_turned_it_off() {
    for off in ["Hidden=true", "X-GNOME-Autostart-enabled=false"] {
        let data = empty_folder("autostart-turned-off");
        let entry = data.join("config/autostart/yt-downloader.desktop");
        let mut running = start(&data);
        running.click("Settings");
        running.click_switch("start-with-computer");
        let written = fs::read_to_string(&entry).unwrap();
        fs::write(&entry, format!("{written}{off}\n")).unwrap();

        running.click_switch("start-with-computer");
        assert_eq!(fs::read_to_string(&entry).unwrap(), written, "{off}");
    }
}

#[test]
fn damaged_settings_fall_back_to_the_defaults() {
    for (damaged, kept_aside) in [("{\"quality", true), ("[]x", true), (r#"{"downloads_at_once": 0}"#, false)] {
        let data = empty_folder("damaged-settings");
        fs::write(data.join("settings.json"), damaged).unwrap();
        let mut running = start(&data);
        let download = running.copy("AAAAAAAAAAA");
        assert_eq!((download.quality, download.folder), (Quality::P1080, data.join("videos")));
        assert_eq!(data.join("settings.json.damaged").exists(), kept_aside);
    }
}

#[test]
fn copying_an_unfinished_download_again_is_skipped_with_a_notification() {
    let mut running = start(&empty_folder("duplicate-unfinished"));
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(active.id, Event::Title("Me at the zoo".into())));
    running.notified();
    running.send_link("BBBBBBBBBBB", Instant::now());

    running.send_link("AAAAAAAAAAA", Instant::now());
    assert_eq!(running.notified(), ("Me at the zoo".into(), "Already in the list".into(), vec![]));
    // a queued Download gets the quality set when it starts, so that is no difference
    running.send(Message::SetQuality(Quality::Best));
    running.send_link("BBBBBBBBBBB", Instant::now());
    assert_eq!(running.notified(), ("youtu.be/BBBBBBBBBBB".into(), "Already in the list".into(), vec![]));

    running.send(Message::Finished(active.id, Err("This video is private".into())));
    assert_eq!(running.started_ids(), ["BBBBBBBBBBB"]);
    // a failed Download is no reason to skip
    running.allow_five_at_once();
    running.copy("AAAAAAAAAAA");
}

#[test]
fn copying_a_completed_download_again_is_skipped_while_its_file_exists() {
    let data = empty_folder("duplicate-completed");
    let file = data.join("video.mp4");
    fs::write(&file, "video").unwrap();
    start(&data).complete("AAAAAAAAAAA", "Me at the zoo", &file);

    let mut running = start(&data);
    assert!(running.ignores("AAAAAAAAAAA"));
    assert_eq!(running.notified(), ("Me at the zoo".into(), "Already downloaded".into(), vec![]));

    fs::remove_file(&file).unwrap();
    running.copy("AAAAAAAAAAA");
    assert!(running.notifications.try_recv().is_err());
}

#[test]
fn another_quality_is_downloaded_again_only_when_asked_to() {
    let data = empty_folder("duplicate-quality");
    let (old, new) = (data.join("video [1080p].mp4"), data.join("video [720p].mp4"));
    fs::write(&old, "old").unwrap();
    start(&data).complete("AAAAAAAAAAA", "Me at the zoo", &old);

    let mut running = start(&data);
    running.send(Message::SetQuality(Quality::P720));
    assert!(running.ignores("AAAAAAAAAAA"));
    let question = "Already downloaded. Download again at the quality set now?";
    assert_eq!(running.notified(), ("Me at the zoo".into(), question.into(), vec!["Download again"]));

    running.send_link("AAAAAAAAAAA", Instant::now());
    running.press("Download again");
    let again = running.started.try_recv().unwrap();
    assert_eq!((again.video_id.as_str(), again.quality), ("AAAAAAAAAAA", Quality::P720));
    let closed = running.notifications.try_recv();
    assert!(matches!(closed, Ok(Notification::Close(About::Link(video_id))) if video_id == "AAAAAAAAAAA"));
    fs::write(&new, "new").unwrap();
    running.send(Message::Finished(again.id, Ok(new)));
    running.notified();
    assert_eq!(fs::read_to_string(&old).unwrap(), "old");

    // both qualities are there now
    for quality in [Quality::P720, Quality::P1080] {
        running.send(Message::SetQuality(quality));
        assert!(running.ignores("AAAAAAAAAAA"));
        assert_eq!(running.notified().1, "Already downloaded");
    }
}

#[test]
fn an_active_download_at_another_quality_is_asked_about() {
    let data = empty_folder("duplicate-active-quality");
    let mut running = start(&data);
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::SetQuality(Quality::Best));
    running.send_link("AAAAAAAAAAA", Instant::now());
    // pausing is about newly copied links only
    running.send(Message::PauseUntilResumed);
    running.press("Download again");

    running.send(Message::Finished(active.id, Ok(data.join("video.mp4"))));
    assert_eq!(running.started.try_recv().unwrap().quality, Quality::Best);
}

#[test]
fn download_again_is_skipped_when_the_quality_was_set_back() {
    let data = empty_folder("duplicate-set-back");
    let file = data.join("video.mp4");
    fs::write(&file, "video").unwrap();
    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Me at the zoo", &file);
    running.send(Message::SetQuality(Quality::Best));
    running.send_link("AAAAAAAAAAA", Instant::now());
    running.send(Message::SetQuality(Quality::P1080));

    running.press("Download again");
    assert!(running.started.try_recv().is_err());
}

#[test]
fn quality_makes_no_difference_to_audio() {
    let data = empty_folder("duplicate-audio");
    let file = data.join("audio.m4a");
    fs::write(&file, "audio").unwrap();
    let mut running = start(&data);
    running.send(Message::SetFormat(Format::Audio));
    running.complete("AAAAAAAAAAA", "Me at the zoo", &file);
    running.notifications.try_iter().count();

    running.send(Message::SetQuality(Quality::Best));
    assert!(running.ignores("AAAAAAAAAAA"));
    assert_eq!(running.notified().1, "Already downloaded");
    running.send(Message::SetFormat(Format::Video));
    running.copy("AAAAAAAAAAA");
}

#[test]
fn a_completed_download_from_before_its_quality_was_stored_is_asked_about() {
    let data = empty_folder("duplicate-old-history");
    let file = data.join("video.mp4");
    fs::write(&file, "video").unwrap();
    let old = format!(r#"[{{"video_id": "AAAAAAAAAAA", "title": "Old", "file": {file:?}}}]"#);
    fs::write(data.join("history.json"), old).unwrap();

    let mut running = start(&data);
    assert!(running.ignores("AAAAAAAAAAA"));
    assert_eq!(running.notified().2, ["Download again"]);
}

#[test]
fn a_queued_download_that_became_a_duplicate_is_skipped_at_its_turn() {
    let data = empty_folder("duplicate-at-start");
    let file = data.join("video.mp4");
    fs::write(&file, "video").unwrap();
    let mut running = start(&data);
    running.copy("AAAAAAAAAAA");
    running.send(Message::SetQuality(Quality::P720));
    running.send_link("AAAAAAAAAAA", Instant::now());
    running.press("Download again");
    running.send_link("BBBBBBBBBBB", Instant::now());

    // the first one continues at the quality set now, which is what the second one was for
    let mut running = start(&data);
    let first = running.started.try_recv().unwrap();
    assert_eq!((first.video_id.as_str(), first.quality), ("AAAAAAAAAAA", Quality::P720));
    running.send(Message::SetNotifyFinished(false));
    running.send(Message::Finished(first.id, Ok(file)));
    let next = running.started.try_recv().unwrap();
    assert_eq!(next.video_id, "BBBBBBBBBBB");
    running.send(Message::Engine(next.id, Event::Started));
    let last = running.notifications.try_iter().last();
    assert!(matches!(last, Some(Notification::Show { text, .. }) if text == "Already downloaded"));
    assert!(!running.shows("Queued"));
}

#[test]
fn opening_the_window_downloads_the_link_in_the_clipboard_where_copies_are_not_seen() {
    let mut running = start_without_seeing_copies(&empty_folder("check"));
    let id = running.open_window();
    assert_eq!(running.focus(id, &[Some("https://youtu.be/AAAAAAAAAAA")]), 1);
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA"]);

    // only opening counts, not every time the window gets the focus
    assert_eq!(running.focus(id, &[]), 0);
}

#[test]
fn the_clipboard_is_read_again_when_it_is_not_ready_at_first() {
    let mut running = start_without_seeing_copies(&empty_folder("check-late"));
    assert_eq!(running.open_window_with(&[None, None, Some("https://youtu.be/AAAAAAAAAAA")]), 3);
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA"]);

    assert_eq!(running.open_window_with(&[None; 10]), 10);
}

#[test]
fn a_link_still_in_the_clipboard_is_not_a_new_copy() {
    let mut running = start_without_seeing_copies(&empty_folder("check-again"));
    let link = Some("https://youtu.be/AAAAAAAAAAA");
    running.open_window_with(&[link]);
    assert_eq!(running.started_ids(), ["AAAAAAAAAAA"]);
    running.click("Cancel");

    running.open_window_with(&[link]);
    assert!(running.notifications.try_iter().all(|n| matches!(n, Notification::Close(_))));
    assert!(!running.shows("Queued"));

    for other in [&[Some("other text")][..], &[None; 10]] {
        running.open_window_with(other);
        running.open_window_with(&[link]);
        assert!(running.shows("Queued"));
        running.click("Cancel");
    }
}

#[test]
fn a_link_in_the_clipboard_while_paused_is_ignored_even_after_resuming() {
    let mut running = start_without_seeing_copies(&empty_folder("check-paused"));
    running.click_watching_switch();
    running.open_window_with(&[Some("https://youtu.be/AAAAAAAAAAA")]);
    running.click_watching_switch();
    running.open_window_with(&[Some("https://youtu.be/AAAAAAAAAAA")]);
    assert!(running.started_ids().is_empty());

    running.open_window_with(&[Some("https://youtu.be/BBBBBBBBBBB")]);
    assert_eq!(running.started_ids(), ["BBBBBBBBBBB"]);
}

#[test]
fn the_window_explains_the_limitation_only_where_copies_are_not_seen() {
    let explanation = "This desktop does not let apps see what you copy in the background. After copying a link, open this window again to download it.";
    assert!(start_without_seeing_copies(&empty_folder("limited")).shows(explanation));

    let mut running = start(&empty_folder("unlimited"));
    assert!(!running.shows(explanation));
    assert_eq!(running.open_window_with(&[]), 0);
}
