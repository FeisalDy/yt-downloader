//! Downloads real public videos, so it needs internet, yt-dlp, ffmpeg and Deno. Run by tests/run.sh.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use yt_downloader::engine::{self, Event};

fn download(video_id: &str, folder: &Path) -> std::io::Result<PathBuf> {
    engine::download(video_id, folder, |_| {})
}

fn empty_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    folder
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn probe(file: &Path, stream: &str, entries: &str) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-of", "csv=p=0", "-select_streams", stream, "-show_entries", entries])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
#[ignore = "needs internet"]
fn a_4k_video_is_saved_as_a_1080p_h264_mp4() {
    let folder = empty_folder("landscape");
    let file = download("n5cW4FpGvhI", &folder).unwrap();

    let name = file.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("Shanghai, China's MEGA City"), "{name}");
    assert!(name.ends_with(" [1080p].mp4"), "{name}");
    assert_eq!(names_in(&folder), [name]);
    assert_eq!(probe(&file, "v:0", "stream=codec_name,width,height"), "h264,1920,1080");
    assert_eq!(probe(&file, "a:0", "stream=codec_name"), "aac");
    assert!(probe(&file, "v:0", "format=format_name").contains("mp4"));
}

#[test]
#[ignore = "needs internet"]
fn a_vertical_short_is_named_by_its_short_side() {
    let folder = empty_folder("vertical");
    let file = download("-62C9R_41Sc", &folder).unwrap();

    assert_eq!(names_in(&folder), ["From the Moon to the 50-Yard Line [1080p].mp4"]);
    assert_eq!(probe(&file, "v:0", "stream=codec_name,width,height"), "h264,1080,1920");
}

#[test]
#[ignore = "needs internet"]
fn a_file_with_the_same_name_is_kept() {
    let folder = empty_folder("same-name");
    fs::create_dir_all(&folder).unwrap();
    let existing = folder.join("Me at the zoo [240p].mp4");
    fs::write(&existing, "another video").unwrap();

    download("jNQXAC9IVRw", &folder).unwrap();

    assert_eq!(names_in(&folder), ["Me at the zoo [240p] (2).mp4", "Me at the zoo [240p].mp4"]);
    assert_eq!(fs::read_to_string(&existing).unwrap(), "another video");
}

#[test]
#[ignore = "needs internet"]
fn a_failed_download_leaves_nothing_behind() {
    let folder = empty_folder("failed");
    let error = download("AAAAAAAAAAA", &folder).unwrap_err();

    assert!(error.to_string().contains("unavailable"), "{error}");
    assert!(names_in(&folder).is_empty());
}

#[test]
#[ignore = "needs internet"]
fn title_thumbnail_and_progress_are_reported_while_downloading() {
    let folder = empty_folder("events");
    let mut events = Vec::new();
    engine::download("jNQXAC9IVRw", &folder, |event| {
        // Started comes before anything exists
        if event == Event::Started {
            return events.push(event);
        }
        assert!(names_in(&folder).iter().all(|name| name == ".partial"), "{event:?} came too late");
        events.push(event);
    })
    .unwrap();

    assert_eq!(events[..2], [Event::Started, Event::Title("Me at the zoo".into())]);
    let Event::Thumbnail(png) = &events[2] else { panic!("{:?}", events[2]) };
    assert!(png.starts_with(b"\x89PNG"));
    // the width in the PNG header
    assert_eq!(png[16..20], 240u32.to_be_bytes());
    let percents: Vec<_> = events[3..]
        .iter()
        .map(|event| match event {
            Event::Progress(percent) => *percent,
            other => panic!("{other:?}"),
        })
        .collect();
    assert!(percents.len() > 3, "{percents:?}");
    assert!(percents.is_sorted(), "{percents:?}");
    assert!(*percents.last().unwrap() >= 95, "{percents:?}");
}
