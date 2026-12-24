# Type-checks the app for macOS from Windows: `cargo check --target aarch64-apple-darwin`, with a
# stand-in C compiler (fakecc.py) since a check never links. It proves the macOS code compiles, not
# that it runs: that needs a Mac.
#   tools\macos-check\check.ps1            (writes data\dev\macos-check.log)
$repo = Split-Path (Split-Path $PSScriptRoot)
. (Join-Path $repo 'scripts\env.ps1')
rustup target add aarch64-apple-darwin | Out-Null
$env:CARGO_TARGET_DIR = Join-Path $repo 'target\macos-check'
$env:CC_aarch64_apple_darwin = Join-Path $PSScriptRoot 'cc.cmd'
$env:CXX_aarch64_apple_darwin = Join-Path $PSScriptRoot 'cc.cmd'
$env:AR_aarch64_apple_darwin = Join-Path $PSScriptRoot 'ar.cmd'
Set-Location $repo
cargo check --target aarch64-apple-darwin -p pickadee-app --all-targets 2>&1 | Out-File -Encoding utf8 (Join-Path $repo 'data\dev\macos-check.log')
"exit $LASTEXITCODE"
