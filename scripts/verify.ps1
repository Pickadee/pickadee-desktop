# One command before saying a change is done (spec 2026-12-18-verification-workflow). It runs the checks
# that what changed needs and prints one line per check; logs go to data\dev\verify\.
#
#   .\scripts\verify.ps1            # files changed since the last passing run (all of them the first time)
#   .\scripts\verify.ps1 -Full      # every check, every crate, without stopping at a failure (before a release)
#   .\scripts\verify.ps1 -NoSweep   # skip the screen sweep
#
# UI changes get the type check, the UI tests and the screen sweep (tools\ui-sweep), whose proof page is
# what to show before any build. Rust changes get the changed crates' tests and the app's, and those of
# Pickadee Training when it is in the folder beside this one and shares the crate.
param([switch]$Full, [switch]$NoSweep)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$out = Join-Path $repo 'data\dev\verify'
New-Item -ItemType Directory -Force $out | Out-Null
$stamp = Join-Path $out 'last-pass.txt'
$runStart = Get-Date   # an edit made while this runs is checked next time
Push-Location $repo
if (Test-Path (Join-Path $repo 'toolchains')) { . (Join-Path $repo 'scripts\env.ps1') }

# What changed: files written since the last passing run. Git can't say it while most of the tree is
# untracked, and other sessions' edits in this checkout need checking too.
$since = if ($Full -or -not (Test-Path $stamp)) { [datetime]::MinValue } else { [datetime](Get-Content $stamp) }
$roots = 'ui\src', 'ui\tests', 'src-tauri\src', 'src-tauri\tests', 'crates', 'tools\ui-sweep'
$changed = foreach ($r in $roots) {
    if (Test-Path $r) {
        Get-ChildItem $r -Recurse -File -Include *.rs, *.ts, *.svelte, *.css, *.toml, *.json, *.js, *.mjs |
            Where-Object { $_.LastWriteTime -gt $since -and $_.FullName -notmatch '\\(target|node_modules)\\' } |
            ForEach-Object { $_.FullName.Substring($repo.Length + 1) }
    }
}
$changed = @($changed)
$ui = @($changed | Where-Object { $_ -match '^(ui|tools\\ui-sweep)\\' }).Count -gt 0
$crates = @($changed | Where-Object { $_ -match '^crates\\([^\\]+)\\' } | ForEach-Object { $Matches[1] } | Sort-Object -Unique)
$app = $crates.Count -gt 0 -or @($changed | Where-Object { $_ -match '^src-tauri\\' }).Count -gt 0
# Pickadee Training, in the folder beside this one when there is one, is built from these crates.
$training = Join-Path (Split-Path -Parent $repo) 'pickadee-training\scripts\verify.ps1'
$shared = 'pickadee-engine', 'pickadee-library', 'pickadee-link', 'pickadee-rank', 'pickadee-raw'
$training = if ((Test-Path $training) -and ($Full -or @($crates | Where-Object { $shared -contains $_ }).Count -gt 0)) { $training }

$results = New-Object System.Collections.ArrayList
function Invoke-Check([string]$name, [string]$command) {
    $log = Join-Path $out (($name -replace '[^\w.-]', '_') + '.log')
    $sw = [Diagnostics.Stopwatch]::StartNew()
    cmd /c "$command > `"$log`" 2>&1"
    $ok = $LASTEXITCODE -eq 0
    [void]$results.Add([pscustomobject]@{ Check = $name; Seconds = [int]$sw.Elapsed.TotalSeconds; Result = $(if ($ok) { 'pass' } else { 'FAIL' }); Log = $log })
    Write-Host ("{0,-34} {1,5} s  {2}" -f $name, [int]$sw.Elapsed.TotalSeconds, $(if ($ok) { 'pass' } else { "FAIL  $log" }))
}

Write-Host ("{0} files changed{1}" -f $changed.Count, $(if ($since -eq [datetime]::MinValue) { ' (first or full run: everything)' } else { " since $since" }))
if ($Full) {
    Invoke-Check 'cargo test --workspace' 'cargo test --workspace --no-fail-fast'
} else {
    foreach ($c in $crates) { if (Test-Path "crates\$c\Cargo.toml") { Invoke-Check "cargo test -p $c" "cargo test -p $c --tests" } }
    if ($app) { Invoke-Check 'cargo test -p pickadee-app' 'cargo test -p pickadee-app' }
}
if ($training) { Invoke-Check 'Pickadee Training' "powershell -NoProfile -ExecutionPolicy Bypass -File `"$training`" -RustOnly" }
if ($Full -or $ui) {
    Invoke-Check 'npm run check' 'npm run check'
    Invoke-Check 'UI tests' 'cd ui && node --experimental-strip-types --test tests/*.test.ts'
    if (-not $NoSweep) {
        # The sweep needs the mock on a port of its own; it is started here and stopped after. Without
        # --bypass-lock, Vite refuses to start beside another dev server of this project.
        $port = 1437
        $vite = Start-Process -FilePath 'node' -ArgumentList 'node_modules\vite\bin\vite.js', '--host', '127.0.0.1', '--port', $port, '--strictPort', '--bypass-lock' -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $out 'vite.log') -RedirectStandardError (Join-Path $out 'vite-err.log')
        try {
            $up = $false
            for ($i = 0; $i -lt 60 -and -not $up; $i++) {
                try { Invoke-WebRequest "http://127.0.0.1:$port/" -UseBasicParsing -TimeoutSec 2 | Out-Null; $up = $true } catch { Start-Sleep -Milliseconds 500 }
            }
            Invoke-Check 'screen sweep' "node tools\ui-sweep\sweep.mjs --base http://127.0.0.1:$port"
        } finally { Stop-Process -Id $vite.Id -Force -ErrorAction SilentlyContinue }
    }
}
Pop-Location

if ($results.Count -eq 0) { Write-Host 'Nothing to check.'; exit 0 }
$failed = @($results | Where-Object { $_.Result -ne 'pass' })
Write-Host ''
Write-Host ('| Check | Time | Result |')
Write-Host ('|---|---|---|')
foreach ($r in $results) { Write-Host ("| {0} | {1} s | {2} |" -f $r.Check, $r.Seconds, $r.Result) }
if (($Full -or $ui) -and -not $NoSweep) { Write-Host ''; Write-Host "Proof page: $(Join-Path $repo 'data\dev\ui-sweep\latest\proof.html')" }
if ($failed.Count -eq 0) { $runStart.ToString('o') | Set-Content $stamp; exit 0 }
exit 1
