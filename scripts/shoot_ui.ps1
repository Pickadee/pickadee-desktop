# Screenshot UI states with the default browser, headless, against the Vite dev server (mock data).
# Usage: .\scripts\shoot_ui.ps1 -Out <dir> [-Base http://127.0.0.1:1420]
param([Parameter(Mandatory)] [string] $Out, [string] $Base = 'http://127.0.0.1:1420')

node "$PSScriptRoot\..\tools\ui-sweep\shoot.mjs" $Out $Base
exit $LASTEXITCODE
