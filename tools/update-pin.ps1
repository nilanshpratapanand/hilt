# Rebuilds Hilt in release mode and replaces the exe behind the taskbar pin,
# so the pinned icon always opens the latest build.
#   powershell -ExecutionPolicy Bypass -File tools\update-pin.ps1 [-SkipBuild] [-Pin <path>]
param(
  [switch]$SkipBuild,
  [string]$Pin = (Join-Path ([Environment]::GetFolderPath('Desktop')) 'hilt.exe')
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo

if (-not $SkipBuild) {
  npm run build
  if ($LASTEXITCODE) { throw 'frontend build failed' }
  npx tauri build --no-bundle
  if ($LASTEXITCODE) { throw 'tauri build failed' }
}

$built = Join-Path $repo 'target\release\hilt.exe'
if (-not (Test-Path $built)) { throw "No release build at $built" }

# Close Hilt and its overlay so the exe is not locked.
Get-Process hilt, HiltOverlay, HiltDesktop -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 800

Copy-Item $built $Pin -Force
(Get-Item $Pin).LastWriteTime = Get-Date

# Nudge the pinned shortcut so Explorer re-reads the icon.
$lnk = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Hilt.lnk'
if (Test-Path $lnk) { (Get-Item $lnk).LastWriteTime = Get-Date }
ie4uinit.exe -show 2>$null

"Updated $Pin ($([math]::Round((Get-Item $Pin).Length / 1MB, 1)) MB)"
