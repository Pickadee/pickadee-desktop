# Screenshot UI states with headless Edge against the Vite dev server (mock data).
# Usage: .\scripts\shoot_ui.ps1 -Out <dir> [-Base http://127.0.0.1:1420]
param([Parameter(Mandatory)] [string] $Out, [string] $Base = 'http://127.0.0.1:1420')

$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") |
  Where-Object { Test-Path $_ } | Select-Object -First 1
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path # Edge resolves relative paths against its own working folder
$shots = @(
  @{ n = 'home';            q = '';                                  w = 1440; h = 900 },
  @{ n = 'home-card';       q = '?scenario=card';                    w = 1440; h = 900 },
  @{ n = 'home-importing';  q = '?scenario=importing';               w = 1440; h = 900 },
  @{ n = 'home-empty';      q = '?scenario=empty';                   w = 1440; h = 900 },
  @{ n = 'home-narrow';     q = '';                                  w = 1024; h = 700 },
  @{ n = 'settings';        q = '?screen=settings';                  w = 1440; h = 900 },
  @{ n = 'import-choose';   q = '?screen=import';                    w = 1440; h = 900 },
  @{ n = 'import-done';     q = '?scenario=done';                    w = 1440; h = 900 },
  @{ n = 'home-full';       q = '?scenario=card';                    w = 1440; h = 1640 },
  @{ n = 'search-bar';      q = '?bar=egret';                        w = 1440; h = 900 },
  @{ n = 'search-bar-narrow'; q = '?bar=egret';                      w = 390;  h = 844 },
  @{ n = 'search-page';     q = '?screen=search&q=egret';            w = 1440; h = 900 }
)
foreach ($s in $shots) {
  $file = Join-Path $Out "$($s.n).png"
  $before = if (Test-Path $file) { (Get-Item $file).LastWriteTime } else { [datetime]::MinValue }
  $profile = Join-Path $env:TEMP "pickadee-edge-shot"
  & $edge --headless=new --disable-gpu --hide-scrollbars --user-data-dir="$profile" --virtual-time-budget=4000 `
    --window-size="$($s.w),$($s.h)" --screenshot="$file" "$Base/$($s.q)" 2>$null | Out-Null
  $fresh = (Test-Path $file) -and (Get-Item $file).LastWriteTime -gt $before
  "{0,-18} {1}" -f $s.n, $(if ($fresh) { 'ok' } else { 'MISSING' })
}
