//! Clicks through the window without a display. Run by tests/run.sh, which puts a stand-in xdg-open on PATH.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use iced::window;
use iced_test::simulator;
use yt_downloader::app::{App, Job, Message};
use yt_downloader::engine::Event;

struct Running {
    app: App,
    jobs: Receiver<Job>,
}

fn start(data: &Path) -> Running {
    let (queue, jobs) = mpsc::channel();
    Running { app: App::load(data.to_owned(), queue), jobs }
}

impl Running {
    fn send(&mut self, message: Message) {
        let _ = self.app.update(message);
    }

    fn copy(&mut self, video_id: &str) -> Job {
        self.send(Message::VideoLink(video_id.into()));
        self.jobs.try_recv().unwrap()
    }

    fn complete(&mut self, video_id: &str, title: &str, file: &Path) {
        let job = self.copy(video_id);
        self.send(Message::Engine(job.id, Event::Title(title.into())));
        self.send(Message::Finished(job.id, Ok(file.to_owned())));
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

fn appears(file: &Path) -> bool {
    (0..200).any(|_| {
        thread::sleep(Duration::from_millis(10));
        file.exists()
    })
}

#[test]
fn an_active_download_shows_its_title_and_progress() {
    let mut running = start(&empty_folder("active"));
    let job = running.copy("AAAAAAAAAAA");
    assert_eq!(job.video_id, "AAAAAAAAAAA");
    assert!(running.shows("Queued"));

    running.send(Message::Engine(job.id, Event::Title("Me at the zoo".into())));
    running.send(Message::Engine(job.id, Event::Progress(42)));

    assert!(running.shows("Me at the zoo"));
    assert!(running.shows("42%"));
}

#[test]
fn active_downloads_are_above_the_history_with_the_newest_first() {
    let data = empty_folder("order");
    let mut running = start(&data);
    running.complete("AAAAAAAAAAA", "Older", &data.join("older.mp4"));
    running.complete("BBBBBBBBBBB", "Newer", &data.join("newer.mp4"));
    let job = running.copy("CCCCCCCCCCC");
    running.send(Message::Engine(job.id, Event::Title("Active".into())));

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
fn a_failed_download_can_only_be_removed() {
    let mut running = start(&empty_folder("failed"));
    let job = running.copy("AAAAAAAAAAA");
    running.send(Message::Finished(job.id, Err("no internet".into())));

    assert!(running.shows("Failed"));
    assert!(!running.shows("Open file"));
    running.click("Remove from list");
    assert!(!running.shows("Failed"));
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
