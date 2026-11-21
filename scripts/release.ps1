# Build Hilt and put it where it runs from. The only way Hilt gets built for use.
#   powershell -ExecutionPolicy Bypass -File scripts\release.ps1 [-NoStart] [-Debug9222]
# 1. stops a running Hilt (in-game cheat scripts keep running, they don't need it),
# 2. builds the front-end and the app, forcing the app to re-embed the new front-end,
# 3. checks the exe really contains the front-end that was just built,
# 4. starts it.
param([switch]$NoStart, [switch]$Debug9222)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$exe = Join-Path $root 'target\release\hilt.exe'

# Only our own copy. An elevated process shows no path to us and can't be stopped from here.
Get-Process hilt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | ForEach-Object {
  Write-Host "stopping Hilt ($($_.Id))"
  $_.CloseMainWindow() | Out-Null
  if (-not $_.WaitForExit(5000)) { Stop-Process -Id $_.Id -Force }
}
if (Get-Process hilt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) { throw 'Hilt is still running; close it and retry' }
# Windows can hold the exe for a moment after the process ends; the linker fails if it does.
if (Test-Path $exe) {
  $free = $false
  for ($i = 0; $i -lt 40 -and -not $free; $i++) {
    try { [IO.File]::Open($exe, 'Open', 'ReadWrite', 'None').Close(); $free = $true } catch { Start-Sleep -Milliseconds 250 }
  }
  if (-not $free) { throw "$exe is still in use; close whatever has it open and retry" }
}

# The app embeds dist/ when lib.rs compiles; touching it makes cargo recompile it.
(Get-Item 'src-tauri\src\lib.rs').LastWriteTime = Get-Date
Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue

& npm run tauri build -- --no-bundle
if ($LASTEXITCODE -ne 0) { throw "build failed (exit $LASTEXITCODE)" }

$js = (Get-ChildItem 'dist\assets\index-*.js' | Sort-Object LastWriteTime -Descending | Select-Object -First 1).Name
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if (-not $text.Contains($js)) { throw "the exe does not contain ${js}; it embedded an old front-end" }
Write-Host "OK  $exe  built $((Get-Item $exe).LastWriteTime)  front-end ${js}"

if (-not $NoStart) {
  if ($Debug9222) { $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222' }
  Start-Process $exe
  Write-Host 'started'
}
