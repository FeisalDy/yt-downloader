//! Stands in for yt-dlp in tests/yt_dlp.rs. Test helper only.
//!
//! The end of the file says what it does: its version, and then what each update turns it into.
use std::error::Error;
use std::ffi::OsString;
use std::path::PathBuf;
use std::{env, fs, process};

// in two parts, or it would also be found in the code
const MARKER: [&str; 2] = ["what this stand-in ", "does:"];

fn main() -> Result<(), Box<dyn Error>> {
    let own = env::current_exe()?;
    let bytes = fs::read(&own)?;
    let marker = MARKER.concat();
    let start = bytes.windows(marker.len()).rposition(|w| w == marker.as_bytes()).ok_or("no marker")? + marker.len();
    let (code, steps) = bytes.split_at(start);
    let steps = std::str::from_utf8(steps)?;
    let (version, rest) = steps.split_once(',').unwrap_or((steps, "fails"));

    let args: Vec<_> = env::args().collect();
    if args.iter().any(|arg| arg == "--version") {
        if version == "crashes" {
            process::exit(1);
        }
        println!("{version}");
    } else if args.windows(2).any(|args| args == ["--update-to", "nightly"]) {
        if rest == "fails" {
            process::exit(100);
        }
        // like the real one, because a running program cannot be written to
        let mut old = OsString::from(&own);
        old.push(".old");
        let old = PathBuf::from(old);
        fs::rename(&own, &old)?;
        match rest {
            "gone" => {}
            "empty" => fs::write(&own, "")?,
            _ => fs::write(&own, [code, rest.as_bytes()].concat())?,
        }
        if rest != "gone" {
            fs::set_permissions(&own, fs::metadata(&old)?.permissions())?;
        }
    }
    Ok(())
}
