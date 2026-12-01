# Runs a freshly compiled desktop overlay from a scratch copy (own settings copy), or restores the installed one.
#   bar-test.ps1 start   -> stop the installed overlay, run the scratch build (compile-overlay.ps1 output)
#   bar-test.ps1 restore -> stop the scratch build and start the installed overlay again
#   bar-test.ps1 shot <file.png> [height] -> save the top of the primary screen
param([string]$Mode = 'start', [string]$Arg1 = '', [int]$Height = 140)
$ErrorActionPreference = 'Stop'
$src = Join-Path $env:LOCALAPPDATA 'dev.nilansh.hilt\overlay'
$rt = Get-ChildItem $src -Directory -Filter 'runtime-*' | Sort-Object LastWriteTime | Select-Object -Last 1
$t = Join-Path $env:TEMP 'hilt-bar-test'
function Stop-Overlay { Get-Process HiltOverlay, HiltDesktop -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep -Milliseconds 900 }
switch ($Mode) {
  'start' {
    Stop-Overlay
    if (-not (Test-Path "$t\widgets.json")) {
      New-Item -ItemType Directory -Force "$t\rt" | Out-Null
      Copy-Item "$($rt.FullName)\*" "$t\rt" -Force
      Copy-Item "$src\widgets.json", "$src\game-mode.txt", "$src\GeistMono-Medium.ttf" $t -Force
    }
    Copy-Item (Join-Path $env:TEMP 'hilt-overlay-check\HiltDesktop.exe') "$t\rt\HiltDesktop.exe" -Force
    Start-Process "$t\rt\HiltOverlay.exe" -ArgumentList ('"' + $t + '"'), ('"' + $t + '\rt\HiltDesktop.exe"'), '0' -WindowStyle Hidden
    Start-Sleep 4
    'scratch overlay started: ' + ((Get-Process HiltOverlay, HiltDesktop -ErrorAction SilentlyContinue | ForEach-Object Name) -join ', ')
  }
  'restore' {
    Stop-Overlay
    Start-Process "$($rt.FullName)\HiltOverlay.exe" -ArgumentList ('"' + $src + '"'), ('"' + $rt.FullName + '\HiltDesktop.exe"'), '0' -WindowStyle Hidden
    Start-Sleep 3
    'installed overlay restored: ' + ((Get-Process HiltOverlay, HiltDesktop -ErrorAction SilentlyContinue | ForEach-Object Name) -join ', ')
  }
  'shot' {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    Add-Type -TypeDefinition 'using System.Runtime.InteropServices; public class HiltDpi { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }'
    [void][HiltDpi]::SetProcessDPIAware()
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $h = [Math]::Min($Height, $b.Height)
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
    $bmp.Save($Arg1, [System.Drawing.Imaging.ImageFormat]::Png)
    "saved $Arg1 ($($b.Width)x$h)"
  }
}
