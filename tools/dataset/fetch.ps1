<#
.SYNOPSIS
  Downloads a tier of the public test dataset into samples\public and checks every file's sha256.
  .\tools\dataset\fetch.ps1 [-Tier small|full] [-Version v1]
  Run again to resume: files already there and matching are kept. Nothing else is replaced.
#>
param(
    [ValidateSet('small', 'full')] [string]$Tier = 'small',
    [string]$Version = 'v1',
    # Set once the dataset is published: an address nobody owns yet could be anybody's.
    [string]$BaseUrl = '',
    [string]$Out = (Join-Path $PSScriptRoot '..\..\samples\public')
)
$ErrorActionPreference = 'Stop'
if (-not $BaseUrl) { throw 'The dataset is not published yet: give its address with -BaseUrl.' }
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 'Tls12'

New-Item -ItemType Directory -Force $Out | Out-Null
$base = "$BaseUrl/$Version"
# The manifest is fetched afresh each time, beside the old one until it is read.
$part = Join-Path $Out 'manifest.csv.part'
Invoke-WebRequest -UseBasicParsing "$base/manifest.csv" -OutFile $part
$rows = @(Import-Csv $part | Where-Object { $Tier -eq 'full' -or $_.tier -eq 'small' })
Move-Item -Force $part (Join-Path $Out 'manifest.csv')
if ($rows.Count -eq 0) { throw "The manifest lists no file for the $Tier tier." }

$bad = @()
$n = 0
foreach ($row in $rows) {
    $n++
    $name = $row.file
    # The manifest is downloaded data: only a plain raw file name may become a path.
    if ($name -notmatch '^[^\\/:]+\.(arw|nef|cr2|cr3|raf|orf|rw2|dng)$') { throw "Not a plain raw file name in the manifest: $name" }
    $path = Join-Path $Out $name
    if ((Test-Path -LiteralPath $path) -and (Get-FileHash -LiteralPath $path).Hash -eq $row.sha256) { continue }
    Write-Host "[$n/$($rows.Count)] $name"
    $part = "$path.part"
    Invoke-WebRequest -UseBasicParsing "$base/$([Uri]::EscapeDataString($name))" -OutFile $part
    if ((Get-FileHash -LiteralPath $part).Hash -ne $row.sha256) {
        # Only the file just downloaded here is removed.
        Remove-Item -LiteralPath $part
        $bad += $name
        continue
    }
    Move-Item -Force -LiteralPath $part $path
    # Labelled photos have a sidecar beside them; format files have none.
    if ($row.verdict) {
        $xmp = [IO.Path]::ChangeExtension($name, 'xmp')
        Invoke-WebRequest -UseBasicParsing "$base/$([Uri]::EscapeDataString($xmp))" -OutFile (Join-Path $Out $xmp)
    }
}
if ($bad.Count) { throw "Wrong or partial downloads, removed: $($bad -join ', ')" }
Write-Host "$($rows.Count) files in $Out match the manifest."
