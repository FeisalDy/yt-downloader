use std::cell::Cell;
use std::error::Error;
use std::sync::mpsc;
use std::{process, thread};

use iced::{Task, system};
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use rustix::process::{Signal, kill_current_process_group, setpgid};
use yt_downloader::app::{App, Message, QueuedDownload};
use yt_downloader::clipboard::{Clipboard, CopiedText};
use yt_downloader::instance::Instance;
use yt_downloader::{engine, link, notifications, tray};

fn main() {
    // our own process group, so that quitting also stops whatever we started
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
    let (queue, queued) = mpsc::channel::<QueuedDownload>();

    let (tray, paused) = mpsc::channel();
    let (notifier, notified) = mpsc::channel();

    thread::spawn({
        let messages = messages.clone();
        move || instance.watch(|| send(&messages, Message::ShowWindow))
    });
    thread::spawn({
        let messages = messages.clone();
        move || tray::run(move |message| send(&messages, message), &paused, quit)
    });
    thread::spawn({
        let messages = messages.clone();
        move || {
            if let Err(e) = notifications::run(move |message| send(&messages, message), &notified) {
                eprintln!("cannot show notifications: {e}");
            }
        }
    });
    thread::spawn({
        let messages = messages.clone();
        let folder = folder.clone();
        move || {
            for QueuedDownload { id, video_id, cancel } in queued {
                let result = engine::download(&video_id, &folder, &cancel, |event| {
                    send(&messages, Message::Engine(id, event));
                });
                send(&messages, Message::Finished(id, result));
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
    let tasks = Task::batch([Task::stream(inbox), system::theme().map(Message::SystemTheme)]);
    let start = Cell::new(Some((App::load(data, &folder, queue, tray, notifier), tasks)));
    iced::daemon(move || start.take().expect("iced starts once"), App::update, App::view)
        .title("YT Downloader")
        .theme(App::theme)
        .subscription(|_| system::theme_changes().map(Message::SystemTheme))
        .run()?;
    Ok(())
}

fn watch(mut clipboard: Clipboard, messages: &UnboundedSender<Message>) -> Result<(), Box<dyn Error>> {
    while let Some(CopiedText { text, copied }) = clipboard.next_text()? {
        if let Some(video_id) = link::video_id(&text) {
            send(messages, Message::VideoLink { video_id, copied });
        }
    }
    Ok(())
}

fn send(messages: &UnboundedSender<Message>, message: Message) {
    // fails only while quitting
    let _ = messages.unbounded_send(message);
}

fn quit() {
    engine::stop_for_quit();
    notifications::close_for_quit();
    let _ = kill_current_process_group(Signal::TERM);
    process::exit(0);
}
