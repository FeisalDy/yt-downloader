//! Updates stand-ins for yt-dlp. The real one is updated in tests/engine.rs.
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use yt_downloader::yt_dlp::YtDlp;

const HOUR: Duration = Duration::from_secs(60 * 60);

/// Linux refuses to run a file while another test is starting a process that still has it open for writing.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Setup {
    data: PathBuf,
    shipped: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

impl Setup {
    /// The shipped version is 2026.01.01, in a read-only folder. Updating it runs `update`, a shell script.
    fn new(name: &str, update: &str) -> Self {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("yt-dlp").join(name);
        let install = root.join("install");
        if install.exists() {
            fs::set_permissions(&install, Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&install).unwrap();
        let shipped = install.join("yt-dlp");
        fs::write(&shipped, script("2026.01.01", update)).unwrap();
        fs::set_permissions(&shipped, Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(&install, Permissions::from_mode(0o555)).unwrap();
        Self { data: root.join("data"), shipped, _alone: alone }
    }

    fn load(&self) -> YtDlp {
        YtDlp::load(&self.data, self.shipped.clone())
    }
}

fn script(version: &str, update: &str) -> String {
    format!("#!/bin/sh\ncase \"$*\" in\n*--version*) echo {version} ;;\n*'--update-to nightly'*) {update} ;;\nesac\n")
}

/// An update that replaces the file with `version`, which can itself be updated by `then`.
fn becomes(version: &str, then: &str) -> String {
    // each script contains the next, so each needs its own end marker
    format!("cat > \"$0\" <<'END {version}'\n{}END {version}\n", script(version, then))
}

fn version(program: &Path) -> String {
    let output = Command::new(program).arg("--version").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn now() -> SystemTime {
    SystemTime::now()
}

#[test]
fn an_update_is_used_now_and_after_a_restart_without_touching_the_install_folder() {
    let setup = Setup::new("used", &becomes("2026.02.02", "exit 1"));
    let yt_dlp = setup.load();
    assert_eq!(version(&yt_dlp.current()), "2026.01.01");

    yt_dlp.update_if_due(now());

    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
    assert_eq!(version(&setup.load().current()), "2026.02.02");
    assert_eq!(version(&setup.shipped), "2026.01.01");
}

#[test]
fn it_is_checked_once_a_day_also_across_restarts() {
    let setup = Setup::new("daily", &becomes("2026.02.02", &becomes("2026.03.03", "exit 1")));
    let start = now();
    setup.load().update_if_due(start);

    let yt_dlp = setup.load();
    yt_dlp.update_if_due(start + 23 * HOUR);
    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
    yt_dlp.update_if_due(start + 24 * HOUR);
    assert_eq!(version(&yt_dlp.current()), "2026.03.03");
}

#[test]
fn a_check_that_fails_keeps_the_version_and_is_repeated_without_waiting_a_day() {
    let setup = Setup::new("offline", "exit 100");
    let yt_dlp = setup.load();
    yt_dlp.update_if_due(now());
    assert_eq!(version(&yt_dlp.current()), "2026.01.01");

    let online = Setup { shipped: setup.shipped.with_file_name("online"), ..setup };
    let install = online.shipped.parent().unwrap();
    fs::set_permissions(install, Permissions::from_mode(0o755)).unwrap();
    fs::write(&online.shipped, script("2026.01.01", &becomes("2026.02.02", "exit 1"))).unwrap();
    fs::set_permissions(&online.shipped, Permissions::from_mode(0o755)).unwrap();
    let yt_dlp = online.load();
    yt_dlp.update_if_due(now());
    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
}

#[test]
fn a_broken_update_leaves_the_previous_version_in_use() {
    for (name, broken) in [("crashes", "echo 'exit 1' > \"$0\""), ("empty", ": > \"$0\""), ("gone", "rm \"$0\"")] {
        let setup = Setup::new(name, &becomes("2026.02.02", broken));
        let yt_dlp = setup.load();
        yt_dlp.update_if_due(now());
        yt_dlp.update_if_due(now() + 25 * HOUR);

        assert_eq!(version(&yt_dlp.current()), "2026.02.02", "{name}");
        assert_eq!(version(&setup.load().current()), "2026.02.02", "{name}");
    }
}

#[test]
fn a_version_stays_while_a_download_uses_it_and_is_removed_after() {
    let third = becomes("2026.04.04", "exit 1");
    let second = becomes("2026.03.03", &third);
    let setup = Setup::new("in-use", &becomes("2026.02.02", &second));
    let yt_dlp = setup.load();
    yt_dlp.update_if_due(now());
    let in_use = yt_dlp.current();

    yt_dlp.update_if_due(now() + 25 * HOUR);
    assert_eq!(version(&yt_dlp.current()), "2026.03.03");
    assert_eq!(version(&in_use), "2026.02.02");

    let old = in_use.to_path_buf();
    drop(in_use);
    yt_dlp.update_if_due(now() + 50 * HOUR);
    assert_eq!(version(&yt_dlp.current()), "2026.04.04");
    assert!(!old.exists());
}

#[test]
fn a_copy_that_got_damaged_is_replaced_by_the_shipped_version_which_can_update_again() {
    let setup = Setup::new("damaged", &becomes("2026.02.02", "exit 1"));
    let yt_dlp = setup.load();
    yt_dlp.update_if_due(now());
    yt_dlp.discard_if_broken();
    assert_eq!(version(&yt_dlp.current()), "2026.02.02");

    fs::write(&*yt_dlp.current(), "").unwrap();
    let yt_dlp = setup.load();
    yt_dlp.discard_if_broken();
    assert_eq!(version(&yt_dlp.current()), "2026.01.01");
    yt_dlp.update_if_due(now() + 25 * HOUR);
    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
}
