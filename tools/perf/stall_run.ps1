# Starts the release build on the stall rig and prints the stalls its start recorded.
# The rig is a copy of the real catalog (tools\perf\catalog_copy.py, kept in
# data\dev\stall-check\real\pristine) with the NAS mirror as its library; every run starts from
# the same catalog.
#   powershell -File tools\perf\stall_run.ps1                 # commands on their own thread
#   powershell -File tools\perf\stall_run.ps1 -OnMain         # as it once was, to compare
#   powershell -File tools\perf\stall_run.ps1 -Keep           # a second start, on the catalog as the last run left it
# The build is run from a copy in the rig, so a build under way never finds target\release's exe in use.
#   powershell -File tools\perf\stall_run.ps1 -Keep -NoEngine # with no models: the engine analyses nothing, so nothing changes between two starts
param([switch]$OnMain, [switch]$Keep, [switch]$NoEngine, [int]$Seconds = 90, [string]$Query = '')
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$rig = Join-Path $repo 'data\dev\stall-check\real'
$data = Join-Path $rig 'data'
$pristine = Join-Path $rig 'pristine\catalog.sqlite'
if (-not (Test-Path $pristine)) { throw "No $pristine : run tools\perf\catalog_copy.py first." }
if (-not $Keep) {
    foreach ($f in 'catalog.sqlite', 'catalog.sqlite-wal', 'catalog.sqlite-shm') {
        $p = Join-Path $data $f
        if (Test-Path $p) { Remove-Item $p -Confirm:$false }
    }
    Copy-Item $pristine (Join-Path $data 'catalog.sqlite')
}
$exe = Join-Path $rig 'pickadee.exe'
# -Keep runs the build the rig already has: the same one as the start before it.
if (-not $Keep -or -not (Test-Path $exe)) { Copy-Item (Join-Path $repo 'target\release\pickadee.exe') $exe -Force }

$events = Join-Path $repo 'data\dev\nas-mirror\events'
$env:PICKADEE_DATA = $data
$env:PICKADEE_LIBRARY = '\\localhost\' + $events.Substring(0, 1) + '$' + $events.Substring(2)
$env:PICKADEE_SAMPLES = Join-Path $repo 'data\dev\samples'
if ($OnMain) { $env:PICKADEE_DEV_ON_MAIN = '1' } else { Remove-Item Env:PICKADEE_DEV_ON_MAIN -ErrorAction SilentlyContinue }
if ($Query) { $env:PICKADEE_START_QUERY = $Query }
if ($NoEngine) {
    $env:PICKADEE_MODELS = Join-Path $rig 'no-models'
    New-Item -ItemType Directory -Force $env:PICKADEE_MODELS | Out-Null
} else { Remove-Item Env:PICKADEE_MODELS -ErrorAction SilentlyContinue }
$mode = if ($OnMain) { 'on-main' } else { 'commands-thread' }
$err = Join-Path $rig "run-$mode.err.log"
$out = Join-Path $rig "run-$mode.out.log"
$since = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ss')
$app = Start-Process $exe -PassThru -RedirectStandardError $err -RedirectStandardOutput $out
Write-Host "$mode : pid $($app.Id), $Seconds s"
Start-Sleep -Seconds $Seconds

# Only this run's own processes: the app started above and the engine worker it started.
$children = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id)" | Where-Object { $_.Name -eq 'pickadee.exe' }
[void]$app.CloseMainWindow()
if (-not $app.WaitForExit(15000)) { Stop-Process -Id $app.Id -Force -Confirm:$false }
foreach ($c in $children) {
    if (Get-Process -Id $c.ProcessId -ErrorAction SilentlyContinue) { Stop-Process -Id $c.ProcessId -Force -Confirm:$false }
    # Gone before the next run copies the build over this one.
    Wait-Process -Id $c.ProcessId -Timeout 15 -ErrorAction SilentlyContinue
}

$log = Join-Path $data ("cache\logs\perf-{0}.jsonl" -f (Get-Date).ToString('yyyy-MM'))
$stalls = @()
if (Test-Path $log) {
    $stalls = Get-Content $log | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.what -eq 'stall' -and $_.at -ge $since }
}
Write-Host "$mode : $(@($stalls | Where-Object source -eq 'main').Count) stalls of the main thread, $(@($stalls | Where-Object source -eq 'commands').Count) of the commands thread"
$stalls | Sort-Object at | Format-Table at, source, ms, command -AutoSize | Out-String -Width 160 | Write-Host
