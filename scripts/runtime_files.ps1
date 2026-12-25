# Windows doesn't include Microsoft's C++ runtime, which the program needs: the installer puts these files
# beside it. `. .\scripts\runtime_files.ps1`, then Copy-RuntimeFiles before the build and
# Assert-RuntimeFiles after it.
$RuntimeFiles = @('msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')

# The VC folder of the newest Visual Studio that has both the compiler and the runtime's files.
function Get-VcFolder {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { throw 'No Visual Studio C++ build tools on this computer.' }
    $found = & $vswhere -products * -sort -property installationPath | ForEach-Object { Join-Path $_ 'VC' } |
        Where-Object { (Test-Path "$_\Redist\MSVC\*\x64\Microsoft.VC*.CRT\msvcp140.dll") -and (Test-Path "$_\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe") } |
        Select-Object -First 1
    if (-not $found) { throw 'No C++ runtime files to ship: add the C++ Redistributable Update in the Visual Studio Installer.' }
    $found
}

# Copies the runtime's files, as Microsoft signed them, to $To, and writes there the settings that add them
# to the installer. Returns the settings file, for `tauri build --config`.
function Copy-RuntimeFiles([string]$To) {
    $newest = Get-ChildItem "$(Get-VcFolder)\Redist\MSVC\*\x64\Microsoft.VC*.CRT\msvcp140.dll" |
        Sort-Object { [version]$_.VersionInfo.FileVersion } | Select-Object -Last 1
    New-Item -ItemType Directory -Force $To | Out-Null
    $resources = [ordered]@{}
    foreach ($name in $RuntimeFiles) {
        $file = Join-Path $newest.DirectoryName $name
        if ((Get-AuthenticodeSignature $file).Status -ne 'Valid') { throw "The signature of $file isn't valid." }
        Copy-Item $file $To -Force
        $resources[(Join-Path $To $name).Replace('\', '/')] = $name
    }
    $settings = Join-Path $To 'tauri.runtime.json'
    $json = @{ bundle = @{ resources = $resources } } | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText($settings, $json, (New-Object Text.UTF8Encoding $false))
    $settings
}

# Throws unless $Exe finds every library it needs in $Shipped or in Windows itself, and the runtime there
# is at least as new as the compiler: an older one can crash the program.
function Assert-RuntimeFiles([string]$Exe, [string]$Shipped) {
    $dumpbin = Get-ChildItem "$(Get-VcFolder)\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1
    $files = @(Get-Item $Exe) + @(Get-ChildItem $Shipped -Filter *.dll)
    $missing = foreach ($file in $files) {
        $needs = & $dumpbin.FullName /nologo /dependents $file.FullName |
            Where-Object { $_ -match '^\s+(\S+\.dll)\s*$' } | ForEach-Object { $Matches[1] }
        if (-not $needs) { throw "Can't read what $($file.Name) needs." }
        foreach ($dll in $needs) {
            # api-ms-win-*: names Windows resolves itself.
            if ($dll -like 'api-ms-win-*' -or (Test-Path (Join-Path $Shipped $dll))) { continue }
            # By product name: System32 also holds what other installers put there.
            $system = Join-Path $env:SystemRoot "System32\$dll"
            if ((Test-Path $system) -and (Get-Item $system).VersionInfo.ProductName -match 'Windows.*Operating System') { continue }
            "  $dll, for $($file.Name)"
        }
    }
    if ($missing) { throw "The installer lacks files that Windows doesn't include:`n$(($missing | Sort-Object -Unique) -join "`n")" }

    $linker = & $dumpbin.FullName /nologo /headers $Exe |
        Where-Object { $_ -match '^\s+(\d+\.\d+) linker version' } | ForEach-Object { [version]$Matches[1] }
    if (-not $linker) { throw "Can't read which compiler built $Exe." }
    $runtime = [version](Get-Item (Join-Path $Shipped 'msvcp140.dll')).VersionInfo.FileVersion
    if ($runtime -lt $linker) { throw "The C++ runtime to ship ($runtime) is older than the compiler ($linker)." }
}
