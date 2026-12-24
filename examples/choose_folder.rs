//! Opens the folder dialog and prints the outcome. Test helper only.
use std::path::Path;

fn main() {
    println!("{:?}", yt_downloader::platform::folder_dialog::choose(Path::new("/tmp")));
}
