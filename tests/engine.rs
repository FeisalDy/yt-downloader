//! Downloads real public videos, so it needs internet, yt-dlp, ffmpeg and Deno. Run by tests/run.sh.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use yt_downloader::engine::{self, Cancel, Event, Format, Quality};
use yt_downloader::yt_dlp::{self, YtDlp};

/// The version in tests/Dockerfile, never updated.
fn shipped() -> YtDlp {
    YtDlp::load(Path::new("/nonexistent"), yt_dlp::shipped())
}

/// Five seconds long, so that downloading it in 4K stays small.
const SHORT_4K: &str = "I9JvDaciaFk";

fn download(video_id: &str, folder: &Path) -> Result<PathBuf, String> {
    engine::download(&shipped(), video_id, folder, Format::Video, Quality::P1080, &Cancel::default(), |_| {})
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
    let file = download(SHORT_4K, &folder).unwrap();

    let name = file.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("8K Video Test 5 Seconds"), "{name}");
    assert!(name.ends_with(" [1080p].mp4"), "{name}");
    assert_eq!(names_in(&folder), [name]);
    assert_eq!(probe(&file, "v:0", "stream=codec_name,width,height"), "h264,1920,1080");
    assert_eq!(probe(&file, "a:0", "stream=codec_name"), "aac");
    assert!(probe(&file, "v:0", "format=format_name").contains("mp4"));
}

#[test]
#[ignore = "needs internet"]
fn quality_limits_or_raises_the_resolution() {
    for (quality, name, size) in [(Quality::P720, "[720p].mp4", "1280,720"), (Quality::Best, "[4320p].mp4", "7680,4320")] {
        let folder = empty_folder(name);
        let file = engine::download(&shipped(), SHORT_4K, &folder, Format::Video, quality, &Cancel::default(), |_| {}).unwrap();

        assert!(file.to_str().unwrap().ends_with(name), "{file:?}");
        assert_eq!(probe(&file, "v:0", "stream=width,height"), size);
        assert!(probe(&file, "v:0", "format=format_name").contains("mp4"));
        assert!(!probe(&file, "a:0", "stream=codec_name").is_empty());
    }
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

fn download_audio(video_id: &str, folder: &Path) -> PathBuf {
    engine::download(&shipped(), video_id, folder, Format::Audio, Quality::P1080, &Cancel::default(), |_| {}).unwrap()
}

fn tag(file: &Path, name: &str) -> String {
    probe(file, "a:0", &format!("format_tags={name}"))
}

fn has_cover(file: &Path) -> bool {
    probe(file, "v:0", "stream_disposition=attached_pic") == "1"
}

#[test]
#[ignore = "needs internet"]
fn an_official_music_upload_is_saved_as_an_m4a_with_its_artist_and_album() {
    let folder = empty_folder("music");
    let file = download_audio("lYBUbBu4W08", &folder);

    assert_eq!(names_in(&folder), ["Never Gonna Give You Up.m4a"]);
    assert_eq!(probe(&file, "a:0", "stream=codec_name"), "aac");
    assert_eq!(tag(&file, "title"), "Never Gonna Give You Up");
    assert_eq!(tag(&file, "artist"), "Rick Astley");
    assert_eq!(tag(&file, "album"), "Whenever You Need Somebody");
    assert!(has_cover(&file));
}

#[test]
#[ignore = "needs internet"]
fn audio_of_an_ordinary_video_has_a_title_and_cover_but_no_artist_or_album() {
    let folder = empty_folder("ordinary-audio");
    let file = download_audio("jNQXAC9IVRw", &folder);

    assert_eq!(names_in(&folder), ["Me at the zoo.m4a"]);
    assert_eq!(probe(&file, "a:0", "stream=codec_name"), "aac");
    assert_eq!(tag(&file, "title"), "Me at the zoo");
    // the channel is called jawed
    for name in ["artist", "album", "album_artist"] {
        assert_eq!(tag(&file, name), "", "{name}");
    }
    assert!(has_cover(&file));
}

#[test]
#[ignore = "needs internet"]
fn audio_left_half_converted_by_quitting_is_not_taken_for_finished() {
    let folder = empty_folder("half-converted");
    let partial = folder.join(".partial/jNQXAC9IVRw.m4a");
    fs::create_dir_all(&partial).unwrap();
    let made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine", "-t", "1", "-c:a", "aac"])
        .arg(partial.join("_Me at the zoo.m4a"))
        .status()
        .unwrap();
    assert!(made.success());

    let file = download_audio("jNQXAC9IVRw", &folder);

    let seconds: f64 = probe(&file, "a:0", "format=duration").parse().unwrap();
    assert!(seconds > 18.0, "{seconds}");
}

#[test]
#[ignore = "needs internet"]
fn a_failed_download_leaves_nothing_behind() {
    let folder = empty_folder("failed");
    let error = download("AAAAAAAAAAA", &folder).unwrap_err();

    assert_eq!(error, "This video is unavailable");
    assert!(names_in(&folder).is_empty());
}

fn fails_with(video_id: &str, reason: &str) {
    let folder = empty_folder(video_id);
    // stops at the first byte: a video that is no longer refused can be gigabytes
    let cancel = Cancel::default();
    let result = engine::download(&shipped(), video_id, &folder, Format::Video, Quality::P1080, &cancel, |event| {
        if let Event::Progress(_) = event {
            cancel.cancel();
        }
    });
    assert_eq!(result.unwrap_err(), reason);
    assert!(names_in(&folder).is_empty());
}

#[test]
#[ignore = "needs internet"]
fn a_private_video_fails_with_its_reason() {
    fails_with("yZIXLfi8CZQ", "This video is private");
}

#[test]
#[ignore = "needs internet"]
fn a_members_only_video_fails_with_its_reason() {
    fails_with("W5JifBbP7D4", "This video is for channel members only");
}

#[test]
#[ignore = "needs internet"]
fn an_age_restricted_video_fails_with_its_reason() {
    fails_with("Tq92D6wQ1mg", "This video is age-restricted");
}

#[test]
#[ignore = "needs internet"]
fn an_age_restricted_video_that_youtube_hands_out_anyway_fails_too() {
    fails_with("HtVdAasjOgU", "This video is age-restricted");
}

#[test]
#[ignore = "needs internet"]
fn a_live_video_fails_with_its_reason() {
    // Lofi Girl radio, live around the clock
    fails_with("rFZHOHl-L8A", "Live and upcoming videos cannot be downloaded");
}

#[test]
#[ignore = "needs internet"]
fn cancelling_an_active_download_removes_its_partial_file() {
    let folder = empty_folder("cancel");
    let cancel = Cancel::default();
    let mut partial_existed = false;
    let result = engine::download(&shipped(), "n5cW4FpGvhI", &folder, Format::Video, Quality::P1080, &cancel, |event| {
        if let Event::Progress(percent) = event {
            assert!(percent < 100, "cancelled too late");
            partial_existed = folder.join(".partial/n5cW4FpGvhI").exists();
            cancel.cancel();
        }
    });

    assert_eq!(result.unwrap_err(), "Cancelled");
    assert!(partial_existed);
    assert!(names_in(&folder).is_empty());
}

#[test]
fn cancelling_a_queued_download_removes_what_an_earlier_run_left() {
    let folder = empty_folder("cancel-queued");
    let partial = folder.join(".partial/AAAAAAAAAAA");
    fs::create_dir_all(&partial).unwrap();
    fs::write(partial.join("video.mp4.part"), "half").unwrap();
    let cancel = Cancel::default();
    cancel.cancel();

    let result = engine::download(&shipped(), "AAAAAAAAAAA", &folder, Format::Video, Quality::P1080, &cancel, |event| panic!("{event:?}"));

    assert_eq!(result.unwrap_err(), "Cancelled");
    assert!(names_in(&folder).is_empty());
}

#[test]
#[ignore = "needs internet"]
fn title_thumbnail_and_progress_are_reported_while_downloading() {
    let folder = empty_folder("events");
    let mut events = Vec::new();
    engine::download(&shipped(), "jNQXAC9IVRw", &folder, Format::Video, Quality::P1080, &Cancel::default(), |event| {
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

#[test]
#[ignore = "needs internet"]
fn yt_dlp_is_updated_to_a_nightly_version_that_can_download() {
    let data = empty_folder("update-data");
    let yt_dlp = YtDlp::load(&data, yt_dlp::shipped());
    yt_dlp.update_if_due(SystemTime::now());

    let updated = yt_dlp.current();
    assert!(updated.starts_with(&data), "{updated:?}");
    let folder = empty_folder("update");
    engine::download(&yt_dlp, "jNQXAC9IVRw", &folder, Format::Video, Quality::P1080, &Cancel::default(), |_| {}).unwrap();
    assert_eq!(names_in(&folder), ["Me at the zoo [240p].mp4"]);
}
