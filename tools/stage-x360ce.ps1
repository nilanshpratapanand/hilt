# Builds the patched x360ce fork (third_party/x360ce, LGPL-3.0) with Visual Studio's MSBuild and
# stages it where Hilt's Controllers page looks for it.
#   powershell -ExecutionPolicy Bypass -File tools\stage-x360ce.ps1 [-SkipBuild]
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$src = Join-Path $repo 'third_party\x360ce'
$out = Join-Path $src 'App.v4\bin\Release'
$dest = Join-Path $env:LOCALAPPDATA 'dev.nilansh.hilt\x360ce'

if (-not $SkipBuild) {
  $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
  $ms = & $vswhere -latest -products * -requires Microsoft.Component.MSBuild -find 'MSBuild\**\Bin\amd64\MSBuild.exe' | Select-Object -First 1
  if (-not $ms) { throw 'Visual Studio MSBuild not found' }
  & $ms (Join-Path $src 'App.v4\x360ce.App.v4.csproj') /restore /p:Configuration=Release /p:Platform=AnyCPU /v:m /nologo
  if ($LASTEXITCODE) { throw 'x360ce build failed' }
}
if (-not (Test-Path (Join-Path $out 'x360ce.exe'))) { throw "No x360ce build in $out" }

Get-Process x360ce -ErrorAction SilentlyContinue | Stop-Process -Force
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $out '*') $dest -Recurse -Force
"x360ce staged in $dest"
