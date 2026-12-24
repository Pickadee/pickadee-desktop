# Tries relinking on a copy of the catalog against the library, which is only read. Every file of
# the library is listed before and after: name, size and time must be the same.
#   .\tools\relink\try_on_copy.ps1 -Copy <catalog-copy.sqlite> -Library <folder> -Out <folder> [-Test <built test .exe>]
param([Parameter(Mandatory)] [string]$Copy, [Parameter(Mandatory)] [string]$Library,
      [Parameter(Mandatory)] [string]$Out, [string]$Test = '')
. "$PSScriptRoot\..\..\scripts\env.ps1"
$env:PICKADEE_CATALOG_COPY = (Resolve-Path $Copy).ProviderPath
$env:PICKADEE_LIBRARY_READ = $Library
$env:PICKADEE_DATA = Join-Path (Resolve-Path $Out).ProviderPath 'app-data'
$env:PYTHONIOENCODING = 'utf-8'
New-Item -ItemType Directory -Force $env:PICKADEE_DATA | Out-Null
python "$PSScriptRoot\list_library.py" $Library "$Out\library-before.txt"
$name = 'relink::tests::a_real_catalog_copy_relinks'
if ($Test) { cmd /c "`"$Test`" $name --exact --ignored --nocapture > `"$Out\run.log`" 2>&1" }
else { cmd /c "cargo test -p pickadee-app $name -- --ignored --nocapture > `"$Out\run.log`" 2>&1" }
"test exit code $LASTEXITCODE"
python "$PSScriptRoot\list_library.py" $Library "$Out\library-after.txt"
if ((Get-FileHash "$Out\library-before.txt").Hash -eq (Get-FileHash "$Out\library-after.txt").Hash) { 'library: the same before and after' }
else { 'library: CHANGED between the two listings' }
