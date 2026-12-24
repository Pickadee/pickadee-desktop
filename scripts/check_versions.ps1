# One release, one number. Get-ReleaseVersion reads the
# three places it lives and throws, listing them, if they differ; otherwise it returns the version.
#   . .\scripts\check_versions.ps1; Get-ReleaseVersion $repo
function Get-CargoVersion([string]$path) {
    $m = [regex]::Match((Get-Content $path -Raw), '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $m.Success) { throw "No version in $path" }
    $m.Groups[1].Value
}

function Get-ReleaseVersion([string]$repo) {
    $json = { param($p) (Get-Content (Join-Path $repo $p) -Raw | ConvertFrom-Json).version }
    $found = [ordered]@{
        'src-tauri\tauri.conf.json' = & $json 'src-tauri\tauri.conf.json'
        'src-tauri\Cargo.toml'      = Get-CargoVersion (Join-Path $repo 'src-tauri\Cargo.toml')
        'package.json'              = & $json 'package.json'
    }
    $missing = @($found.Values | Where-Object { [string]::IsNullOrWhiteSpace($_) })
    $distinct = @($found.Values | Sort-Object -Unique)
    if ($missing.Count -gt 0 -or $distinct.Count -ne 1) {
        $lines = ($found.GetEnumerator() | ForEach-Object { "  $($_.Key): $($_.Value)" }) -join "`n"
        throw "The versions differ; bump all three to one number:`n$lines"
    }
    $distinct[0]
}
