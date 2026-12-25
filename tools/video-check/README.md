# Playback check in Pickadee itself

Video review design §9: before the Videos view was built, real clips from the NAS were played in
Pickadee's own web view through the `pickadee` protocol (`/video/<id>`, `/vproxy/<id>`).

## How to run it

1. `powershell -File tools\video-check\run-dev.ps1` from the worktree root. It runs a developer Pickadee
   with its own data folder (`data\dev\video-review`), an empty library root, its own build folder
   (another dev run may hold the shared target's exe), Vite on port 1435 (`dev.conf.json`) and
   WebView2's debugging port 9223.
2. `python tools\video-check\seed.py <data folder> <event folder on the NAS> <name>` adds one event
   pointing at a real folder (read only). Pass the UNC path from a script or PowerShell: Git Bash
   eats one of its leading backslashes.
3. `node tools\video-check\probe.mjs 9223 <name part> --rescan` rescans the event (its photos and
   clips are listed and read), then plays the biggest clip with a proxy: its proxy, then its
   original, muted, off screen corner; measures the first frame, a seek to 80 %, a one-frame step
   and two seconds of play.
4. `node tools\video-check\show.mjs <clip id> original|proxy|close` shows a clip with sound and
   controls over the page, for the eye and the ear.

## Results, 29 Nov 2026

Event EastBayCormorantSolo on the NAS (USB GbE), WebView2 158, this computer's graphics card:
the rescan added 732 photos and 61 clips. The biggest clip with a proxy, C0415.MP4 (1.56 GB, 81.6 s):

| | Proxy (HEVC 10-bit 1080p50) | Original (HEVC 10-bit 2160p50, 166 Mbit/s) |
|---|---|---|
| Decodes | yes, 1920×1080 | yes, 3840×2160 |
| First frame | 1069 ms | 1020 ms |
| Seek to 80 % | 161 ms | 659 ms |
| One-frame step (1/50 s) | lands 0.0200 s on | lands 0.0200 s on |
| 2 s of play | 1.96 s played, 0 of 112 frames dropped | 1.96 s played, 0 of 112 frames dropped |

The original plays with its picture over Pickadee's page (`data\dev\video-review\shots\original-playing.png`).
Colours against the default player and sound are the user's to confirm.
