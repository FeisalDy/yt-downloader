//! Updates stand-ins for yt-dlp. The real one is updated in tests/engine.rs.
use std::fs::{self, OpenOptions};
use std::io::Write;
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
    /// The shipped version is read-only, also its folder. `steps` are its version and what each
    /// update turns it into, separated by commas. See examples/stand_in_yt_dlp.rs.
    fn new(name: &str, steps: &str) -> Self {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("yt-dlp").join(name);
        let install = root.join("install");
        if install.exists() {
            set_read_only(&install, false);
            for file in fs::read_dir(&install).unwrap() {
                set_read_only(&file.unwrap().path(), false);
            }
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&install).unwrap();
        let shipped = install.join("yt-dlp.exe");
        write_stand_in(&shipped, steps);
        set_read_only(&shipped, true);
        set_read_only(&install, true);
        Self { data: root.join("data"), shipped, _alone: alone }
    }

    fn load(&self) -> YtDlp {
        YtDlp::load(&self.data, self.shipped.clone())
    }
}

fn write_stand_in(file: &Path, steps: &str) {
    let name = format!("examples/stand_in_yt_dlp{}", std::env::consts::EXE_SUFFIX);
    // how deep the tests are below that folder depends on the version of Cargo
    let own = std::env::current_exe().unwrap();
    let program = own.ancestors().map(|folder| folder.join(&name)).find(|program| program.is_file());
    fs::copy(program.expect("the example stand_in_yt_dlp has to be built first"), file).unwrap();
    let mut file = OpenOptions::new().append(true).open(file).unwrap();
    write!(file, "what this stand-in does:{steps}").unwrap();
}

#[allow(clippy::permissions_set_readonly_false)]
fn set_read_only(path: &Path, read_only: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions).unwrap();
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
    let setup = Setup::new("used", "2026.01.01,2026.02.02");
    let yt_dlp = setup.load();
    assert_eq!(version(&yt_dlp.current()), "2026.01.01");

    yt_dlp.update_if_due(now());

    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
    assert_eq!(version(&setup.load().current()), "2026.02.02");
    assert_eq!(version(&setup.shipped), "2026.01.01");
}

#[test]
fn it_is_checked_once_a_day_also_across_restarts() {
    let setup = Setup::new("daily", "2026.01.01,2026.02.02,2026.03.03");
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
    let setup = Setup::new("offline", "2026.01.01,fails");
    let yt_dlp = setup.load();
    yt_dlp.update_if_due(now());
    assert_eq!(version(&yt_dlp.current()), "2026.01.01");

    let online = Setup { shipped: setup.shipped.with_file_name("online.exe"), ..setup };
    set_read_only(online.shipped.parent().unwrap(), false);
    write_stand_in(&online.shipped, "2026.01.01,2026.02.02");
    let yt_dlp = online.load();
    yt_dlp.update_if_due(now());
    assert_eq!(version(&yt_dlp.current()), "2026.02.02");
}

#[test]
fn a_broken_update_leaves_the_previous_version_in_use() {
    for name in ["crashes", "empty", "gone"] {
        let setup = Setup::new(name, &format!("2026.01.01,2026.02.02,{name}"));
        let yt_dlp = setup.load();
        yt_dlp.update_if_due(now());
        yt_dlp.update_if_due(now() + 25 * HOUR);

        assert_eq!(version(&yt_dlp.current()), "2026.02.02", "{name}");
        assert_eq!(version(&setup.load().current()), "2026.02.02", "{name}");
    }
}

#[test]
fn a_version_stays_while_a_download_uses_it_and_is_removed_after() {
    let setup = Setup::new("in-use", "2026.01.01,2026.02.02,2026.03.03,2026.04.04");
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
    let setup = Setup::new("damaged", "2026.01.01,2026.02.02");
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
