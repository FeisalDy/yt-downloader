pub mod app;
pub mod downloads;
pub mod engine;
pub mod link;
pub mod notifications;
#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(not(windows), path = "linux/mod.rs")]
pub mod platform;
pub mod settings;
pub mod storage;
pub mod watching;
pub mod yt_dlp;
