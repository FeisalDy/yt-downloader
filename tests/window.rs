//! Clicks through the window without a display. Run by tests/run.sh, which puts a stand-in xdg-open on PATH.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, executor::block_on};
use iced::theme::{Mode, Theme};
use iced::{Task, window};
use iced_test::runtime::{Action, task};
use iced_test::{selector, simulator};
use yt_downloader::app::{App, Message, QueuedDownload};
use yt_downloader::engine::Event;
use yt_downloader::notifications::Notification;

struct Running {
    app: App,
    queued: Receiver<QueuedDownload>,
    paused: Receiver<bool>,
    notifications: Receiver<Notification>,
}

fn start(data: &Path) -> Running {
    let (queue, queued) = mpsc::channel();
    let (tray, paused) = mpsc::channel();
    let (notifier, notifications) = mpsc::channel();
    let app = App::load(data.to_owned(), &data.join("videos"), queue, tray, notifier);
    Running { app, queued, paused, notifications }
}

impl Running {
    fn send(&mut self, message: Message) {
        let _ = self.app.update(message);
    }

    fn send_link(&mut self, video_id: &str, copied: Instant) {
        self.send(Message::VideoLink { video_id: video_id.into(), copied });
    }

    fn copy(&mut self, video_id: &str) -> QueuedDownload {
        self.send_link(video_id, Instant::now());
        self.queued.try_recv().unwrap()
    }

    fn ignores(&mut self, video_id: &str) -> bool {
        self.send_link(video_id, Instant::now());
        self.queued.try_recv().is_err()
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

    fn click_watching_switch(&mut self) {
        let mut ui = simulator(self.app.view(window::Id::unique()));
        ui.click(selector::id("watching")).unwrap();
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
    assert!(running.queued.try_recv().is_err());
    assert!(running.shows("No internet connection"));

    running.click("Retry");
    assert!(running.shows("Queued"));
    assert!(!running.shows("No internet connection"));
    assert_eq!(running.queued.try_recv().unwrap().video_id, "AAAAAAAAAAA");
}

#[test]
fn a_retried_download_goes_to_the_end_of_the_queue() {
    let mut running = start(&empty_folder("retry-order"));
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
    assert!(start(&data).queued.try_recv().is_err());
}

#[test]
fn unfinished_downloads_continue_in_order_after_a_restart() {
    let data = empty_folder("resume");
    let mut running = start(&data);
    let active = running.copy("AAAAAAAAAAA");
    running.send(Message::Engine(active.id, Event::Started));
    running.send(Message::Engine(active.id, Event::Title("Me at the zoo".into())));
    running.copy("BBBBBBBBBBB");
    running.complete("CCCCCCCCCCC", "Done", &data.join("done.mp4"));

    let running = start(&data);
    assert!(running.shows("Me at the zoo"));
    let queued: Vec<_> = running.queued.try_iter().map(|download| download.video_id).collect();
    assert_eq!(queued, ["AAAAAAAAAAA", "BBBBBBBBBBB"]);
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
    assert!(running.queued.try_recv().is_err());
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
    assert!(running.queued.try_recv().is_err());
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
    assert!(running.queued.try_recv().is_err());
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
    let continued: Vec<_> = start(&data).queued.try_iter().map(|download| download.video_id).collect();
    assert_eq!(continued, ["AAAAAAAAAAA", "BBBBBBBBBBB"]);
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
    assert!(matches!(running.notifications.try_recv(), Ok(Notification::Close(id)) if id == download.id));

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
    running.send(message);
    assert!(appears(&data.join("videos.opened")));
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
    assert!(matches!(running.notifications.try_recv(), Ok(Notification::Close(id)) if id == download.id));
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
