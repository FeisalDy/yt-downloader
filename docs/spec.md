# YT Downloader v1 spec

A personal desktop app that sits in the tray and downloads any YouTube video whose link the user copies. Terms follow `GLOSSARY.md`.

## Platforms

| Platform | v1 status |
|---|---|
| KDE Wayland | Primary, built and tested first |
| Windows | Built and tested on GitHub's machines, but untested on a real one until we know what Smart App Control blocks |
| GNOME Wayland | Limited: the clipboard is checked only when the window is opened |

## Behaviour

### Watching

- A Video Link is `youtube.com/watch`, `youtu.be` or `/shorts/`, copied on its own. With `&list=`, only that video is downloaded.
- Playlist links, channel links and links inside longer text are ignored.
- Only new copies count. Links copied before the app started or while Paused are ignored. Exception: on GNOME Wayland, opening the window checks the current clipboard. A link that was already there at the previous check is not a new copy, and one found while Paused is ignored.
- Pause from the tray menu: 15 minutes, 1 hour, or until resumed. "Until resumed" survives a restart.

### Downloads

- A Video Link starts a Download immediately, without confirmation. Downloads beyond the "Downloads at once" limit are queued.
- A Download keeps the format that was set when its link was copied. Folder and quality are those set when it starts.
- Quitting keeps queued and active Downloads; they resume on the next start.
- Cancelling removes the partial file.
- After a few automatic retries, a Download fails with a plain reason such as "private video" or "no internet".
- Public videos only. Private, members-only, age-restricted and live videos fail with a clear reason.

### Duplicates

| Copied again | Result |
|---|---|
| Same format, same quality setting, file exists or Download unfinished | Skipped, with an "already downloaded" or "already in the list" notification |
| Same format, different quality setting | Notification asks whether to download again; ignoring it does nothing |
| Other format | Downloaded |
| Completed, but file deleted | Downloaded |

The quality setting does not apply to audio, so a different one counts as the same. A queued Download is checked again when it starts, and skipped if a file at the quality set by then already exists.

### Files

- Everything goes into one folder.
- Video: `Title [1080p].mp4`, using the resolution actually downloaded. Audio: `Title.m4a`.
- " (2)" is added when a different video already has that name. Files at other qualities are kept.
- Up to 1080p, H.264 is preferred for compatibility. "Best" takes the highest resolution in any codec that fits in MP4.

### Audio details

- Title and cover art (the thumbnail) are always set.
- Artist, album and track are set only when YouTube provides them. The channel name is never used as a substitute.

### Notifications

| Event | Buttons | Can be silenced |
|---|---|---|
| Download started | Cancel, Pause 1 hour | No |
| Finished | Open folder | Yes |
| Failed | None (Retry is in the list) | No |
| Already downloaded or in the list | None | No |
| Different quality | Download again | No |

"Pause 1 hour" stops Watching; the current Download continues.

### Window

- Watching switch at the top, then two sections: Downloads and Settings. Where the clipboard is checked only when the window is opened, the window says so.
- Downloads lists active items above history. Rows show thumbnail, title and progress, with cancel, open file, open folder, retry and remove from list as applicable.
- Removing a row never deletes the file. History stays until removed.
- Closing the window keeps the app running in the tray by default. Opening the app again shows the existing window.
- English only; follows the system light or dark theme.

### Tray menu

Open, Pause (three options) or Resume, Quit.

### Settings

| Setting | Default | Options |
|---|---|---|
| Download folder | `Downloads/YT Downloader` | Any folder |
| Format | Video (MP4) | Audio only (M4A) |
| Maximum quality | 1080p | 720p, best |
| Downloads at once | 1 | 1 to 5 |
| Close button | Keep running | Quit |
| Start with computer | Off | On |
| Notify when finished | On | Off |

## Technical decisions

- **UI:** Iced, pinned version, software renderer, daemon mode. See `docs/adr/0001-iced-for-the-desktop-ui.md`.
- **Clipboard on KDE Wayland:** the `ext-data-control-v1` protocol, which reports changes without window focus.
- **Clipboard on GNOME Wayland:** read through the window once it has the focus. This applies to every Wayland desktop without a data control protocol, not to GNOME by name.
- **Folder dialog on Linux:** the desktop's own, through its portal (`org.freedesktop.portal.FileChooser`), so the `.deb` has to depend on `xdg-desktop-portal`.
- **Clipboard on Windows:** a hidden window that Windows tells about every copy (`AddClipboardFormatListener`).
- **Folder dialog, tray and notifications on Windows:** Windows' own, through Microsoft's `windows` crate. Notifications only appear for an app with a Start menu shortcut that has its id, which the installer makes.
- **Tray on Linux:** StatusNotifierItem through `ksni`, avoiding GTK. Registration retries, because at login KDE's tray service may not be ready yet.
- **Engine:** yt-dlp, run only while downloading or updating it, with ffmpeg and Deno. The `.deb` contains yt-dlp and Deno, which take precedence over any others on the computer, and depends on Ubuntu's ffmpeg, so that Ubuntu provides its security updates and source code.
- **yt-dlp updates:** checked daily on the nightly channel. The updatable copy lives in the user's data folder, since the install folder may be read-only. Each version gets its own folder there, because a running yt-dlp keeps reading its own file. An update is used once it starts and reports its version; a failed one keeps the working version. If the copy no longer runs when the app starts, the shipped version is used again. A check that fails, for example offline, is repeated hourly without telling the user.
- **Start with computer on Linux:** an entry in the user's `autostart` folder and nothing in the app's own settings, because the desktop's settings can change it too. The desktop skips it once the app is uninstalled.
- **Start with computer on Windows:** likewise nothing but a shortcut in the user's Startup folder. If the user turned it off in Windows, the app shows it as off.
- **Quitting on Windows:** yt-dlp and what it starts run in a job object, which Windows ends together with the app, even if it crashes.
- **File names on Windows:** yt-dlp replaces reserved characters with similar ones. Titles are shortened so that the whole path stays within 259 characters, unless the download folder itself is nearly that long, and an audio title that is a device name, such as "NUL", gets a "_" in front.
- **Windows installer:** made with Inno Setup, for one user, so it needs no administrator. It contains yt-dlp, Deno and an LGPL build of ffmpeg, and closes the running app before an upgrade.
- **Packaging:** Windows installer and `.deb`, built by GitHub Actions, unsigned. New app versions are installed by hand.

## Build order

Each step must work before the next one starts.

1. **Clipboard proof on KDE Wayland:** a minimal background program with a tray icon that detects a copied Video Link while another app has focus. Done in a headless KWin 6.6.7 sandbox; rerun with `tests/run.sh kde`.
2. **Engine:** one link in, a correct MP4 or tagged M4A out.
3. **Downloads:** queue, resume, cancel, Duplicates, history.
4. **App:** window, settings, notifications, tray menu, start with computer.
5. **Packaging:** `.deb`, then the Windows installer.
6. **Windows test:** find out what Smart App Control blocks, then decide on signing.

## Unverified

- Clipboard detection and the tray icon work in the KDE sandbox, but have not been tried on a real KDE machine or with links copied from a browser.
- GNOME Wayland works in a sandbox without a screen, but has not been tried on a real machine.
- Notification buttons work in the KDE sandbox, where the test has Plasma report the press. Real mouse clicks are untried.
- On Windows, notifications reach the notification list, but GitHub's machines never show them, so their look and buttons are untried.
- No video has been downloaded on Windows yet, because YouTube refuses GitHub's machines. The app, its yt-dlp and stopping them are tested there.
- On Windows, the folder dialog, turning "Start with computer" off in Task Manager, a real login and scaled screens are untried.
- The folder dialog is tested only against a stand-in portal.
- The `.deb` is tested on Ubuntu 26.04 in a container, including what the desktop runs at login, but not with a real login.
- Windows Smart App Control has no per-app exception and may block the unsigned app, yt-dlp or ffmpeg (step 6).

## Not in v1

X11, playlists, channels, subtitles, livestreams, non-public videos, sites other than YouTube, list filters, app self-update, code signing.
