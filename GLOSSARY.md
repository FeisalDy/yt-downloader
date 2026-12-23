# YT Downloader

A personal desktop app that sits in the system tray and downloads any YouTube video whose link the user copies.

## Language

**Video Link**:
Copied text that consists solely of a link to one YouTube video or Short. A link that also names a playlist counts, and refers only to that one video; playlist links, channel links and links inside longer text are not Video Links.
_Avoid_: URL, YouTube link

**Watching**:
The state in which the app reacts to Video Links the user copies. It continues while the window is closed.
_Avoid_: Monitoring, listening, clipboard detection

**Paused**:
The state in which Watching is suspended, either for a set time or until the user resumes it. Downloads already started or queued are unaffected.
_Avoid_: Stopped, disabled, snoozed

**Download**:
One video being fetched, or already fetched, in one format (video or audio) because of a Video Link. It is queued, active, completed, failed or cancelled; it is never Paused.
_Avoid_: Task, job, item

**Duplicate**:
A newly copied Video Link whose video is already queued, active or completed in the same format, provided a completed file still exists. The same video in the other format is not a Duplicate; the same format at a different quality is one, but the user is asked whether to download it again.
_Avoid_: Repeat, already downloaded
