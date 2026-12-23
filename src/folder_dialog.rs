use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use url::Url;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, message};

const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const TOKEN: &str = "folder";
const CHOSEN: u32 = 0;
const CANCELLED: u32 = 1;

/// Lets the user choose a folder in the desktop's own dialog, and waits until they do. Returns
/// nothing if they close it.
pub fn choose(current: &Path) -> zbus::Result<Option<PathBuf>> {
    // a connection of its own, so that every dialog has its own address for the answer
    let connection = Connection::session()?;
    let name = connection.unique_name().ok_or(zbus::Error::MissingField)?;
    let sender = name.trim_start_matches(':').replace('.', "_");
    let answered = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface("org.freedesktop.portal.Request")?
        .member("Response")?
        .path(format!("{PATH}/request/{sender}/{TOKEN}"))?
        .build();
    // before asking, or a quick answer would be missed
    let mut answers = MessageIterator::for_match_rule(answered, &connection, None)?;

    // the portal wants the path as bytes with a zero at the end
    let current: Vec<u8> = current.as_os_str().as_bytes().iter().copied().chain([0]).collect();
    let options = HashMap::from([
        ("handle_token", Value::from(TOKEN)),
        ("directory", Value::from(true)),
        ("current_folder", Value::from(current)),
    ]);
    connection.call_method(
        Some(SERVICE),
        PATH,
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", "Choose the download folder", options),
    )?;

    let answer = answers.next().ok_or(zbus::Error::InvalidReply)??;
    let (outcome, mut results): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize()?;
    match outcome {
        CHOSEN => {
            let uris = results.remove("uris").ok_or(zbus::Error::MissingField)?;
            let uris = Vec::<String>::try_from(uris)?;
            let folder = uris.first().and_then(|uri| Url::parse(uri).ok()?.to_file_path().ok());
            folder.map(Some).ok_or(zbus::Error::InvalidReply)
        }
        CANCELLED => Ok(None),
        _ => Err(zbus::Error::Failure("the folder dialog ended unexpectedly".into())),
    }
}
