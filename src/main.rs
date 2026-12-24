use std::cell::Cell;
use std::error::Error;
use std::sync::{Arc, mpsc};
use std::{process, thread};

use iced::{Event, Subscription, Task, event, system, window};
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use rustix::process::{Signal, kill_current_process_group, setpgid};
use yt_downloader::app::{App, Message, StartedDownload};
use yt_downloader::autostart::Autostart;
use yt_downloader::clipboard::{Clipboard, CopiedText};
use yt_downloader::instance::Instance;
use yt_downloader::yt_dlp::{self, YtDlp};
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
    let autostart = Autostart::new(&dirs::config_dir().ok_or("cannot find the settings folder")?);
    let clipboard = Clipboard::connect()?;
    let yt_dlp = Arc::new(YtDlp::load(&data, yt_dlp::shipped()));
    let (messages, inbox) = unbounded();
    let (engine, started) = mpsc::channel::<StartedDownload>();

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
        let yt_dlp = yt_dlp.clone();
        move || yt_dlp.keep_updated()
    });
    thread::spawn({
        let messages = messages.clone();
        move || {
            for StartedDownload { id, video_id, folder, format, quality, cancel } in started {
                let messages = messages.clone();
                let yt_dlp = yt_dlp.clone();
                thread::spawn(move || {
                    let result = engine::download(&yt_dlp, &video_id, &folder, format, quality, &cancel, |event| {
                        send(&messages, Message::Engine(id, event));
                    });
                    send(&messages, Message::Finished(id, result));
                });
            }
        }
    });
    let sees_copies = clipboard.is_some();
    if let Some(clipboard) = clipboard {
        thread::spawn(move || {
            if let Err(e) = watch(clipboard, &messages) {
                eprintln!("{e}");
            }
            quit();
        });
    }

    // iced asks for a function it could call again, but calls it once
    let tasks = Task::batch([Task::stream(inbox), system::theme().map(Message::SystemTheme)]);
    let start = Cell::new(Some((App::load(data, folder, autostart, sees_copies, engine, tray, notifier), tasks)));
    iced::daemon(move || start.take().expect("iced starts once"), App::update, App::view)
        .title("YT Downloader")
        .theme(App::theme)
        .subscription(|_| {
            Subscription::batch([
                system::theme_changes().map(Message::SystemTheme),
                window::close_events().map(Message::WindowClosed),
                event::listen_with(|event, _, id| {
                    matches!(event, Event::Window(window::Event::Focused)).then_some(Message::WindowFocused(id))
                }),
            ])
        })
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
