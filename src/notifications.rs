use crate::app::Message;
use crate::downloads::Id;

/// What a notification tells about. There is at most one at a time for each.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    Download(Id),
    /// A video whose link was copied again. Separate, so that it does not take the place of the
    /// Download's own notification or the other way around.
    Link(String),
}

/// What the desktop is asked to show.
#[derive(Debug)]
pub enum Notification {
    /// Takes the place of the earlier notification about the same.
    Show {
        about: About,
        title: String,
        text: String,
        /// Labels, and the message each button sends.
        buttons: Vec<(&'static str, Message)>,
    },
    Close(About),
}
