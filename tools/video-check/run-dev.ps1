# Runs a developer Pickadee for the playback check: its own data folder and an empty library root (the
# installed Pickadee's data is never opened), Vite on port 1435 (1420 is the user's), and WebView2's
# debugging port 9223 so probe.mjs can drive the page. Run from the worktree root.
# Its own target folder: another Pickadee dev run may hold the shared target's pickadee.exe.
param([string] $Data, [string] $Target)

$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $Data) { $Data = Join-Path $repo 'data\dev\video-review' }
if (-not $Target) { $Target = Join-Path $repo 'data\dev\video-review-target' }
. (Join-Path $repo 'scripts\env.ps1')
$env:CARGO_TARGET_DIR = $Target
$env:PICKADEE_DATA = $Data
$env:PICKADEE_LIBRARY = Join-Path $Data 'library'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9223'
New-Item -ItemType Directory -Force $env:PICKADEE_LIBRARY | Out-Null
# A file, not inline JSON: PowerShell 5.1 drops the quotes inside arguments to native programs.
npx tauri dev --config tools/video-check/dev.conf.json
