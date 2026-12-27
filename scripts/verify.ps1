# One command before saying a change is done (spec 2026-12-18-verification-workflow). It runs the checks
# that what changed needs and prints one line per check; logs go to data\dev\verify\.
#
#   .\scripts\verify.ps1            # files changed since the last passing run (all of them the first time)
#   .\scripts\verify.ps1 -Full      # every check, every crate, without stopping at a failure (before a release)
#   .\scripts\verify.ps1 -NoSweep   # skip the screen sweep
#
# UI changes get the type check, the UI tests, the screen sweep (tools\ui-sweep), whose proof page is what to
# show before any build, and the scenarios on the mock (tools\scenarios). Rust changes get the changed crates'
# tests and the app's, the scenarios that drive the app, and the tests of Pickadee Training when it is in the
# folder beside this one and shares the crate. A dependency or build setting gets everything.
#
# tools\hooks\pre-commit compares what is committed with the last pass this records.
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
$roots = 'ui\src', 'ui\tests', 'src-tauri\src', 'src-tauri\tests', 'crates', 'tools\ui-sweep', 'tools\scenarios'
# Any of these changes everything. tools\hooks\pre-commit has the same list.
$build = 'Cargo.toml', 'Cargo.lock', 'package.json', 'package-lock.json', 'rust-toolchain.toml', 'vite.config.ts', 'svelte.config.js', 'tsconfig.json', 'ui\index.html',
    'src-tauri\Cargo.toml', 'src-tauri\build.rs', 'src-tauri\tauri.conf.json', 'src-tauri\models.json', 'src-tauri\capabilities\default.json'
# A file copied in keeps its old date, but not the day it was made here.
function Test-New($file) { $file.LastWriteTime -gt $since -or $file.CreationTime -gt $since }
if (@($build | Where-Object { (Test-Path $_) -and (Test-New (Get-Item $_)) }).Count -gt 0) { $Full = $true }
$changed = foreach ($r in $roots) {
    if (Test-Path $r) {
        Get-ChildItem $r -Recurse -File -Include *.rs, *.ts, *.svelte, *.css, *.toml, *.json, *.js, *.mjs, *.txt, *.py |
            Where-Object { (Test-New $_) -and $_.FullName -notmatch '\\(target|node_modules)\\' } |
            ForEach-Object { $_.FullName.Substring($repo.Length + 1) }
    }
}
# A deleted file has no date, and a renamed one keeps its old one.
$gone = git status --porcelain --untracked-files=no | Where-Object { $_ -match '^(D|R|.D)' } |
    ForEach-Object { $_.Substring(3) -split ' -> ' } | ForEach-Object { $_.Trim('"') -replace '/', '\' } |
    Where-Object { $f = $_; $build -contains $f -or @($roots | Where-Object { $f.StartsWith("$_\") }).Count -gt 0 }
if (@($gone | Where-Object { $build -contains $_ }).Count -gt 0) { $Full = $true }
$changed = @(@($changed) + @($gone) | Where-Object { $_ } | Sort-Object -Unique)
$ui = @($changed | Where-Object { $_ -match '^(ui|tools\\(ui-sweep|scenarios))\\' }).Count -gt 0
$crates = @($changed | Where-Object { $_ -match '^crates\\([^\\]+)\\' } | ForEach-Object { $Matches[1] } | Sort-Object -Unique)
$app = $crates.Count -gt 0 -or @($changed | Where-Object { $_ -match '^src-tauri\\' }).Count -gt 0
# Pickadee Training, in the folder beside this one when there is one, is built from these crates.
$training = Join-Path (Split-Path -Parent $repo) 'pickadee-training\scripts\verify.ps1'
$shared = 'pickadee-engine', 'pickadee-library', 'pickadee-link', 'pickadee-rank', 'pickadee-raw'
$training = if ((Test-Path $training) -and ($Full -or @($crates | Where-Object { $shared -contains $_ }).Count -gt 0)) { $training }

$results = New-Object System.Collections.ArrayList
function Get-Log([string]$name) { Join-Path $out (($name -replace '[^\w.-]', '_') + '.log') }
function Add-Result([string]$name, [int]$code, [int]$seconds, [switch]$Pictures) {
    $log = Get-Log $name
    $look = $Pictures -and $code -eq 3   # every step passed, a screenshot differs: for a person to judge
    $ok = $code -eq 0 -or $look
    $result = if ($look) { 'pass, look at the changed screenshots' } elseif ($ok) { 'pass' } else { 'FAIL' }
    [void]$results.Add([pscustomobject]@{ Check = $name; Seconds = $seconds; Result = $result; Log = $log; Ok = $ok })
    Write-Host ("{0,-34} {1,5} s  {2}" -f $name, $seconds, $(if ($ok) { $result } else { "FAIL  $log" }))
}
function Invoke-Check([string]$name, [string]$command, [switch]$Pictures) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    cmd /c "$command > `"$(Get-Log $name)`" 2>&1"
    Add-Result $name $LASTEXITCODE $sw.Elapsed.TotalSeconds -Pictures:$Pictures
}

Write-Host ("{0} files changed{1}" -f $changed.Count, $(if ($since -eq [datetime]::MinValue) { ' (first or full run: everything)' } else { " since $since" }))
if ($Full) {
    Invoke-Check 'cargo test --workspace' 'cargo test --workspace --no-fail-fast'
} else {
    foreach ($c in $crates) { if (Test-Path "crates\$c\Cargo.toml") { Invoke-Check "cargo test -p $c" "cargo test -p $c --tests" } }
    if ($app) { Invoke-Check 'cargo test -p pickadee-app' 'cargo test -p pickadee-app' }
}
# The engine's tests on real photos pass without a word when there are none.
$noPhotos = ($Full -or $crates -contains 'pickadee-engine') -and -not ((Test-Path 'models') -and (Test-Path 'samples'))
$scenarios = Get-ChildItem tools\scenarios\*.txt | ForEach-Object { $_.BaseName }
$byApp = 'pickadee-ingest', 'pickadee-library'
if ($Full -or @($changed | Where-Object { $_ -match '^(src-tauri|tools\\scenarios)\\' }).Count -gt 0 -or @($crates | Where-Object { $byApp -contains $_ }).Count -gt 0) {
    Invoke-Check 'scenarios on the app' "node tools\scenarios\run.mjs $(@($scenarios | Where-Object { $_ -notlike 'mock-*' }) -join ' ')" -Pictures
}
if ($training) { Invoke-Check 'Pickadee Training' "powershell -NoProfile -ExecutionPolicy Bypass -File `"$training`" -RustOnly" }
if ($Full -or $ui) {
    Invoke-Check 'npm run check' 'npm run check'
    Invoke-Check 'UI tests' 'cd ui && node --experimental-strip-types --test tests/*.test.ts'
    # The scenarios on the mock have a server and a browser of their own, so they run beside the sweep.
    $mock = 'scenarios on the mock'
    $mockRun = Start-Process cmd -PassThru -WindowStyle Hidden -ArgumentList "/c `"node tools\scenarios\run.mjs $(@($scenarios | Where-Object { $_ -like 'mock-*' }) -join ' ') > `"$(Get-Log $mock)`" 2>&1`""
    $null = $mockRun.Handle   # without it, PowerShell 5.1 loses the exit code
    if (-not $NoSweep) {
        # The sweep needs the mock on a port of its own; it is started here and stopped after. Vite takes a free
        # one (0) and its log says which: on a fixed one, another checkout's server could answer. Without
        # --bypass-lock, Vite refuses to start beside another dev server of this project.
        $viteLog = Join-Path $out 'vite.log'; $viteErr = Join-Path $out 'vite-err.log'
        $vite = Start-Process -FilePath 'node' -ArgumentList 'node_modules\vite\bin\vite.js', '--host', '127.0.0.1', '--port', '0', '--bypass-lock' -PassThru -WindowStyle Hidden -RedirectStandardOutput $viteLog -RedirectStandardError $viteErr
        try {
            $base = $null
            for ($i = 0; $i -lt 60 -and -not $base -and -not $vite.HasExited; $i++) {
                Start-Sleep -Milliseconds 500
                if (((Get-Content $viteLog -Raw) -replace '\x1b\[\d+m') -match '(http://127\.0\.0\.1:\d+)/') { $base = $Matches[1] }
            }
            if ($base) { Invoke-Check 'screen sweep' "node tools\ui-sweep\sweep.mjs --base $base" }
            else { Copy-Item $viteErr (Get-Log 'screen sweep'); Add-Result 'screen sweep' 1 ($i / 2) }
        } finally { Stop-Process -Id $vite.Id -Force -ErrorAction SilentlyContinue }
    }
    $mockRun.WaitForExit()
    Add-Result $mock $mockRun.ExitCode ($mockRun.ExitTime - $mockRun.StartTime).TotalSeconds -Pictures
}
# Code that can lose photos gets a second look before it reaches main: what may delete or overwrite, the
# migrations, and which cards may be cleared.
$guard = 'crates/pickadee-library/tests/no_delete_calls.rs'
$risky = @([regex]::Matches((Get-Content $guard -Raw), '\("([^"]+\.rs)",') | ForEach-Object { $_.Groups[1].Value }) + $guard, 'crates/pickadee-library/src/schema.rs', 'src-tauri/src/cards.rs'
$from = git merge-base main HEAD
$review = if ($from) { @(git diff --name-only $from | Where-Object { $risky -contains $_ }) } else { @('there is no branch main to compare with') }
Pop-Location

if ($results.Count -eq 0) { Write-Host 'Nothing to check.'; exit 0 }
$failed = @($results | Where-Object { -not $_.Ok })
Write-Host ''
Write-Host ('| Check | Time | Result |')
Write-Host ('|---|---|---|')
foreach ($r in $results) { Write-Host ("| {0} | {1} s | {2} |" -f $r.Check, $r.Seconds, $r.Result) }
if ($noPhotos) { Write-Host '| engine on real photos | | NOT TESTED: no models\ or samples\ here |' }
if ($review.Count -gt 0) { Write-Host ''; Write-Host "REVIEW NEEDED before main, by someone who didn't write it: $($review -join ', ')" }
if (($Full -or $ui) -and -not $NoSweep) { Write-Host ''; Write-Host "Proof page: $(Join-Path $repo 'data\dev\ui-sweep\latest\proof.html')" }
if ($failed.Count -gt 0) { exit 1 }
if ($NoSweep -and ($Full -or $ui)) { Write-Host 'The screens were not swept: this run is not recorded as a pass.'; exit 0 }
$runStart.ToString('o') | Set-Content $stamp
(Get-Item $stamp).LastWriteTime = $runStart   # the commit hook compares file dates
exit 0
