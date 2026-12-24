# Runs scripts\release.ps1 with the given notes, its output in data\dev\release-<version>.log.
#   powershell -File tools\release-run.ps1 -Version 0.29.1 -Notes "..."
param([Parameter(Mandatory = $true)][string]$Version, [Parameter(Mandatory = $true)][string]$Notes)
$repo = Split-Path -Parent $PSScriptRoot
$log = Join-Path $repo "data\dev\release-$Version.log"
& (Join-Path $repo 'scripts\release.ps1') -Notes $Notes *>&1 | ForEach-Object { "$_" } | Out-File -FilePath $log -Encoding utf8
"release exit: $?" | Out-File -FilePath $log -Append -Encoding utf8
