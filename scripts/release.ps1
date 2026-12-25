# Builds the installer for the version in src-tauri\tauri.conf.json, signed for in-app updates,
# and puts what friends' Pickadees need in released\:
#   Pickadee_<v>_x64-setup.exe      the installer (first install, and the update itself)
#   Pickadee_<v>_x64-setup.exe.sig  its signature
#   latest.json                         what every installed Pickadee reads to learn of <v>
# The three versions (scripts\check_versions.ps1) must agree, or nothing is built.
# Pickadee Training has its own repository, version and installer.
# Upload the installer and latest.json to the release <v> at $Base (see docs\updates.md).
#
#   .\scripts\release.ps1 -Notes "Faster import; the copy speed in the import drawer"
param(
    [Parameter(Mandatory = $true)][string]$Notes,
    # The releases' home; tauri.conf.json's updater endpoint is $Base/latest/download/latest.json.
    [string]$Base = 'https://github.com/Pickadee/pickadee-desktop/releases',
    # The private half of the update key; never in the repo (docs\updates.md: back it up).
    [string]$Key = "$env:USERPROFILE\.tauri\pickadee-updater.key"
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
. (Join-Path $repo 'scripts\env.ps1')
if (-not (Test-Path $Key)) { throw "No update key at $($Key): updates could not be signed." }

. (Join-Path $repo 'scripts\check_versions.ps1')
. (Join-Path $repo 'scripts\runtime_files.ps1')
$version = Get-ReleaseVersion $repo   # throws, listing the three places, if they differ
$env:TAURI_SIGNING_PRIVATE_KEY = $Key
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
# The compiler writes the place of every source file into the program: keep this computer's folders out of
# it. The flags are parted by the unit separator, since a folder's name may hold a space.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$repo=/pickadee", "--remap-path-prefix=$cargo=/cargo") -join [char]0x1f
$runtime = Join-Path $repo 'target\runtime-files'
$settings = Copy-RuntimeFiles $runtime
Push-Location $repo
# PowerShell 5.1 turns a native tool's stderr lines into errors once output is redirected; the
# build writes its progress there, so only its exit code counts.
$ErrorActionPreference = 'Continue'
try {
    & .\node_modules\.bin\tauri.cmd build --config $settings
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed ($LASTEXITCODE)" }
} finally { Pop-Location; $ErrorActionPreference = 'Stop'; Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }

Assert-RuntimeFiles (Join-Path $repo 'target\release\pickadee.exe') $runtime

$name = "Pickadee_${version}_x64-setup.exe"
$nsis = Join-Path $repo "target\release\bundle\nsis"
$released = Join-Path $repo 'released'
# Both must exist before any is copied, so released\ is never left half-updated.
$built = @($name, "$name.sig")
foreach ($file in $built) {
    if (-not (Test-Path (Join-Path $nsis $file))) { throw "The build left no $file in $nsis" }
}
foreach ($file in $built) { Copy-Item (Join-Path $nsis $file) $released -Force }

# GitHub turns the space of an uploaded file's name into a dot.
$asset = $name.Replace(' ', '.')
$latest = [ordered]@{
    version   = $version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = (Get-Content (Join-Path $released "$name.sig") -Raw).Trim()
            url       = "$Base/download/v$version/$asset"
        }
    }
}
$json = $latest | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path $released 'latest.json'), $json, (New-Object Text.UTF8Encoding $false))
Write-Host "Pickadee $version is in $released : upload '$name' and latest.json to the release v$version."
