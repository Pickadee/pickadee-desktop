# Times `pickadee-cli import` of one card with two builds, turn about, each into a fresh library and catalog
# (a photo read back while the next one copies). The library is reached as a network path
# (\\localhost\D$\... by default, or -Library \\nas\share\folder), so copies and read-backs go through
# SMB as they do to the NAS. Each run's library folder and catalog are removed after it is timed.
#
#   powershell -File tools\perf\import_ab.ps1 -Card data\dev\card -Before pickadee-cli-before.exe -After target\release\pickadee-cli.exe [-Runs 2] [-Library \\nas\share\pickadee-ab]

param(
    [Parameter(Mandatory)] [string]$Card,
    [Parameter(Mandatory)] [string]$Before,
    [Parameter(Mandatory)] [string]$After,
    [int]$Runs = 2,
    [string]$Library = ""
)

# The main checkout's data\, also when this runs from a worktree.
$common = git -C $PSScriptRoot rev-parse --git-common-dir
if (-not [IO.Path]::IsPathRooted($common)) { $common = Join-Path $PSScriptRoot $common }
$repo = Split-Path -Parent (Resolve-Path $common).Path
$work = Join-Path $repo 'data\dev\verify-copy'
New-Item -ItemType Directory -Force $work | Out-Null
if (-not $Library) {
    $Library = '\\localhost\' + $work.Substring(0, 1) + '$' + $work.Substring(2)
}
$cardFiles = Get-ChildItem (Join-Path $Card 'DCIM') -Recurse -File | Where-Object { $_.Extension -match '^\.(ARW|JPG|HIF)$' }
$mb = ($cardFiles | Measure-Object Length -Sum).Sum / 1e6
"card: {0} photo files, {1:N0} MB; library: {2}" -f $cardFiles.Count, $mb, $Library

$results = @()
for ($r = 1; $r -le $Runs; $r++) {
    foreach ($side in @(@{ name = 'before'; exe = $Before }, @{ name = 'after'; exe = $After })) {
        $tag = "ab-$($side.name)-$r"
        $lib = Join-Path $Library $tag
        $catalog = Join-Path $work "$tag.sqlite"
        if (Test-Path $lib) { throw "$lib already exists" }
        New-Item -ItemType Directory -Force $lib | Out-Null
        $t = Measure-Command { & $side.exe import $Card --library $lib --catalog $catalog | Out-File (Join-Path $work "$tag.log") }
        $copied = (Get-ChildItem $lib -Recurse -File | Measure-Object Length -Sum).Sum / 1e6
        $results += [pscustomobject]@{ run = $r; build = $side.name; seconds = [math]::Round($t.TotalSeconds, 1); MB = [math]::Round($copied); 'MB/s' = [math]::Round($copied / $t.TotalSeconds, 1) }
        Remove-Item -Recurse -Force $lib
        Remove-Item -Force $catalog -ErrorAction SilentlyContinue
        Remove-Item -Force "$catalog-wal", "$catalog-shm" -ErrorAction SilentlyContinue
    }
}
$results | Format-Table -AutoSize
foreach ($b in 'before', 'after') {
    $s = ($results | Where-Object build -eq $b | Measure-Object seconds -Average).Average
    "{0,-7} average {1:N1} s" -f $b, $s
}
