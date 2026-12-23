use std::cell::Cell;
use std::error::Error;
use std::sync::mpsc;
use std::{process, thread};

use iced::Task;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use rustix::process::{Signal, kill_current_process_group, setpgid};
use yt_downloader::app::{App, Job, Message};
use yt_downloader::clipboard::Clipboard;
use yt_downloader::instance::Instance;
use yt_downloader::{engine, link, tray};

fn main() {
    // our own process group, so that quitting also stops yt-dlp and whatever it started
    // fails only if we already lead a session, and then the group is ours anyway
    let _ = setpgid(None, None);

    if let Err(e) = run() {
        eprintln!("{e}");
    }
    quit();
}

fn run() -> Result<(), Box<dyn Error>> {
    let Some(instance) = Instance::claim()? else {
        return Ok(());
    };
    let folder = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
        .ok_or("cannot find the home folder")?
        .join("YT Downloader");
    let data = dirs::data_dir().ok_or("cannot find the data folder")?.join("yt-downloader");
    let clipboard = Clipboard::connect()?;
    let (messages, inbox) = unbounded();
    let (queue, jobs) = mpsc::channel::<Job>();

    let show_window = {
        let messages = messages.clone();
        move || send(&messages, Message::ShowWindow)
    };
    thread::spawn({
        let show_window = show_window.clone();
        move || instance.watch(show_window)
    });
    thread::spawn(|| tray::run(show_window, quit));
    thread::spawn({
        let messages = messages.clone();
        move || {
            for Job { id, video_id } in jobs {
                let result = engine::download(&video_id, &folder, |event| {
                    send(&messages, Message::Engine(id, event));
                });
                send(&messages, Message::Finished(id, result.map_err(|e| e.to_string())));
            }
        }
    });
    thread::spawn(move || {
        if let Err(e) = watch(clipboard, &messages) {
            eprintln!("{e}");
        }
        quit();
    });

    // iced asks for a function it could call again, but calls it once
    let start = Cell::new(Some((App::load(data, queue), Task::stream(inbox))));
    iced::daemon(move || start.take().expect("iced starts once"), App::update, App::view)
        .title("YT Downloader")
        .run()?;
    Ok(())
}

fn watch(mut clipboard: Clipboard, messages: &UnboundedSender<Message>) -> Result<(), Box<dyn Error>> {
    while let Some(text) = clipboard.next_text()? {
        if let Some(video_id) = link::video_id(&text) {
            send(messages, Message::VideoLink(video_id));
        }
    }
    Ok(())
}

fn send(messages: &UnboundedSender<Message>, message: Message) {
    // fails only while quitting
    let _ = messages.unbounded_send(message);
}

fn quit() {
    let _ = kill_current_process_group(Signal::TERM);
    process::exit(0);
}
