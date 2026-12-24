# YT Downloader

A desktop app that sits in the system tray and downloads any YouTube video whose link you copy, as an MP4 or as an M4A with only the audio.

| Platform | Status |
|---|---|
| KDE on Wayland | Main target |
| GNOME on Wayland | Limited: the clipboard is checked only when you open the window |
| Windows 10 (1809 or newer) and 11, 64-bit | Tested only on GitHub's machines |
| X11 | Not supported |

## Install

Download the file for your system from the [latest release](https://github.com/FeisalDy/yt-downloader/releases/latest), or [build it yourself](#build). New versions are installed the same way, over the old one.

### Ubuntu 26.04 or newer

In the folder with the `.deb`:

```sh
sudo apt install ./yt-downloader.deb
```

Then start **YT Downloader** from the application menu. To uninstall:

```sh
sudo apt remove yt-downloader
```

### Windows

Run `yt-downloader-setup.exe`. It needs no administrator. The installer is unsigned, so Windows may warn about it, and Smart App Control may block it. Uninstall it from Windows' settings like any other app.

## Use

1. Start the app. No window opens, only a tray icon.
2. Copy a link to a YouTube video or Short. The download starts by itself. On GNOME, open the window after copying.
3. Find the file in `Downloads/YT Downloader`.

Start the app again, or use the tray icon, to open the window with the downloads and settings. The tray menu can also pause the app or quit it.

Playlists, channels, livestreams and videos that are not public are not supported.

Settings and history are in `~/.local/share/yt-downloader` on Linux and `%LOCALAPPDATA%\yt-downloader` on Windows. Uninstalling keeps them and your videos.

## Build

### Linux package

Needs only Docker; Rust runs inside the container.

```sh
tests/run.sh deb
```

This makes `target/deb/yt-downloader.deb` and tests installing it on a clean Ubuntu. The test downloads a short video from YouTube. Install the result with:

```sh
sudo apt install ./target/deb/yt-downloader.deb
```

### Windows installer

Needs [PowerShell 7.4 or newer](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows), [Rust](https://rustup.rs) with the Visual Studio C++ build tools, and [Inno Setup 6](https://jrsoftware.org/isdl.php) in its default folder. In PowerShell 7:

```powershell
packaging/windows/build.ps1
```

This downloads yt-dlp, Deno and ffmpeg, and makes `target\windows-installer\yt-downloader-setup.exe`.

### Run without installing

Needs Rust 1.93 or newer and a C compiler, plus `yt-dlp`, `deno`, `ffmpeg` and `ffprobe` on your `PATH`. On Linux, run it in a Wayland session.

```sh
cargo run --release
```

On Windows, notifications only appear once the app is installed.

## Test

```sh
tests/run.sh          # everything, in Docker
tests/run.sh cargo    # unit, window and engine tests
tests/run.sh kde      # a KDE session without a screen
tests/run.sh gnome    # a GNOME session without a screen
tests/run.sh deb      # builds and installs the .deb
tests/run.sh windows  # only checks that the Windows code compiles
```

The first run builds the Docker images, so it takes longer. The `cargo` and `deb` parts need YouTube to be reachable. The Windows tests run on GitHub for every pull request that changes more than documentation.

## Release

1. Set the new `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and merge that into `main`.
2. Tag it with the same version:

   ```sh
   git switch main && git pull
   git tag v0.1.0
   git push origin v0.1.0
   ```

GitHub then builds and tests both packages and publishes them as a release. If a test fails, nothing is published.

## Code

| Path | Contents |
|---|---|
| `src/main.rs` | Starts the app and connects its parts |
| `src/app.rs` | The window: downloads and settings |
| `src/watching.rs`, `src/link.rs` | Pausing, and recognising video links |
| `src/downloads.rs` | Queue, duplicates and history |
| `src/engine.rs`, `src/yt_dlp.rs` | Running yt-dlp and keeping it up to date |
| `src/linux/`, `src/windows/` | Clipboard, tray, notifications and the rest that differs per system |
| `packaging/` | The `.deb` and the Windows installer |

[docs/spec.md](docs/spec.md) describes the full behaviour and what is still untested, and [GLOSSARY.md](GLOSSARY.md) the terms.

## Licence

[MIT](LICENSE). The packages also contain yt-dlp and Deno, and on Windows ffmpeg, which have their own licences; these are included in the packages.
