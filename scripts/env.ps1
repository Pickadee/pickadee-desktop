# Dot-source before cargo/npm on this machine: `. .\scripts\env.ps1`
# When the repository holds a toolchains\ folder (git-ignored), the Rust toolchain, crate cache and npm
# cache in it are used. Without one this does nothing, and your own Rust and npm are used.
$repo = Split-Path -Parent $PSScriptRoot
$toolchains = Join-Path $repo 'toolchains'
if (-not (Test-Path $toolchains)) { return }
$env:RUSTUP_HOME = Join-Path $toolchains 'rust\rustup'
$env:CARGO_HOME = Join-Path $toolchains 'rust\cargo'
$env:RUSTUP_TOOLCHAIN = '1.99.1-x86_64-pc-windows-msvc'
$env:npm_config_cache = Join-Path $toolchains 'npm-cache'
$toolchainBin = Join-Path $env:RUSTUP_HOME "toolchains\$env:RUSTUP_TOOLCHAIN\bin"
if (-not ($env:Path -like "$toolchainBin;*")) { $env:Path = "$toolchainBin;$env:Path" }
