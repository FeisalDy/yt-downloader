use std::path::Path;
use std::time::Duration;
use std::{fs, io, thread};

use serde::Serialize;
use serde::de::DeserializeOwned;

const TRIES: u32 = 20;
const RETRY_DELAY: Duration = Duration::from_millis(100);

/// Windows refuses to change a file or folder for as long as a program that is just ending, or a
/// virus scanner, still has it open.
pub fn retried<T>(change: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 1;
    loop {
        match change() {
            Err(e) if cfg!(windows) && tries < TRIES && e.kind() != io::ErrorKind::NotFound => {
                tries += 1;
                thread::sleep(RETRY_DELAY);
            }
            result => return result,
        }
    }
}

/// Reads a JSON file, or gives the default if it is missing or damaged. A damaged file is kept aside.
pub fn read<T: DeserializeOwned + Default>(file: &Path) -> T {
    try_read(file).unwrap_or_else(|e| {
        eprintln!("cannot read {}: {e}", file.display());
        T::default()
    })
}

fn try_read<T: DeserializeOwned + Default>(file: &Path) -> io::Result<T> {
    let json = match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        json => json?,
    };
    serde_json::from_slice(&json).map_err(|e| {
        // the next save would replace it
        let _ = fs::rename(file, file.with_extension("json.damaged"));
        e.into()
    })
}

pub fn save(file: &Path, value: &impl Serialize) {
    let saved = serde_json::to_vec_pretty(value).map_err(io::Error::from).and_then(|json| write(file, &json));
    if let Err(e) = saved {
        eprintln!("cannot save {}: {e}", file.display());
    }
}

/// Replaces the file in one step, so that quitting halfway leaves the old one intact.
pub fn write(file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    fs::write(&new, bytes)?;
    retried(|| fs::rename(&new, file))
}
