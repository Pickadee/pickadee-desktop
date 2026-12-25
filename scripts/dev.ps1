# Runs Pickadee from this source beside the installed one, on its own catalog, settings and photos.
#
#   scripts\dev.cmd                    # or a double-click: goes on with the last session
#   scripts\dev.cmd -Fresh             # a new session, from the first-run setup
#   scripts\dev.cmd -Fresh -DownloadModels   # the setup downloads the models too (1.5 GB) instead of using models\
#   scripts\dev.cmd -Library E:\Copies # photos to work on: copies only, sidecars and rejects are written there
#   scripts\dev.cmd -Card E:\Card      # a folder with a DCIM inside, as a camera card
#
# Each session is a folder in data\dev\app\sessions. What Pickadee prints is also in data\dev\app\dev.log.
param([switch]$Fresh, [switch]$DownloadModels, [string]$Library, [string]$Card)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$app = Join-Path $repo 'data\dev\app'
$sessions = Join-Path $app 'sessions'
New-Item -ItemType Directory -Force $sessions | Out-Null

# Sessions are named by their start: the last by name is the newest.
$last = Get-ChildItem $sessions -Directory | Sort-Object Name | Select-Object -Last 1
$session = if ($Fresh -or -not $last) { Join-Path $sessions (Get-Date -Format 'yyyyMMdd-HHmmss') } else { $last.FullName }
$config = Join-Path $session 'config.toml'

if (-not $Library) {
    $copies = Join-Path $repo 'data\dev\nas-mirror\events'
    $Library = if (Test-Path $copies) { $copies } else { Join-Path $app 'library' }
}
if ($Card -and -not (Test-Path (Join-Path $Card 'DCIM'))) { throw "$Card has no DCIM folder inside." }
New-Item -ItemType Directory -Force $session, $Library | Out-Null

$env:PICKADEE_CONFIG = $config
$env:PICKADEE_LIBRARY = (Resolve-Path $Library).ProviderPath
# The setup may have chosen another data folder: its settings file then names it.
$chosen = if (Test-Path $config) { Select-String -Path $config -Pattern "^data = ['""](.+)['""]" | Select-Object -First 1 }
$env:PICKADEE_DATA = if ($chosen) { $chosen.Matches[0].Groups[1].Value } else { Join-Path $session 'data' }
if ($Card) { $env:PICKADEE_DEV_CARD = (Resolve-Path $Card).ProviderPath }
$models = Join-Path $session 'models'
if ($DownloadModels) { New-Item -ItemType Directory -Force $models | Out-Null }
if (Test-Path $models) {
    $env:PICKADEE_MODELS = $models
    $release = Select-String -Path (Join-Path $repo 'src-tauri\src\models.rs') -Pattern 'const RELEASE: &str = "(.+)"'
    $env:PICKADEE_MODELS_URL = $release.Matches[0].Groups[1].Value
}
$env:RUST_BACKTRACE = '1'

Write-Host "Session  $session"
Write-Host "Library  $env:PICKADEE_LIBRARY"
Write-Host "Log      $app\dev.log"
Write-Host "F12 in the window opens the page's developer tools. Closing the window ends the run.`n"
Set-Location $repo
. .\scripts\env.ps1
# cmd joins the two outputs: Windows PowerShell would turn every line of the second into an error.
cmd /c 'npm run tauri dev 2>&1' | Tee-Object -FilePath (Join-Path $app 'dev.log')
exit $LASTEXITCODE
