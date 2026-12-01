# Compiles only the desktop overlay (C#) the same way build.rs does, into a scratch folder, to check for errors fast.
#   powershell -ExecutionPolicy Bypass -File tools\compile-overlay.ps1 [-Out <folder>]
param([string]$Out = (Join-Path $env:TEMP 'hilt-overlay-check'))
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\UnionMetadata'
$winmd = Get-ChildItem $sdk -Directory | Where-Object { $_.Name -like '10.*' -and (Test-Path (Join-Path $_.FullName 'Windows.winmd')) } |
  Sort-Object Name | Select-Object -Last 1
$refs = @('System.Drawing.dll','System.Windows.Forms.dll','System.Web.Extensions.dll','System.Net.Http.dll') | ForEach-Object { "/reference:$_" }
$refs += "/reference:$(Join-Path $winmd.FullName 'Windows.winmd')"
$gac = Join-Path $env:SystemRoot 'Microsoft.NET\assembly\GAC_MSIL'
foreach ($n in 'System.Runtime','System.Runtime.WindowsRuntime','System.Runtime.InteropServices.WindowsRuntime','System.Threading.Tasks','System.ObjectModel','UIAutomationClient','UIAutomationTypes','WindowsBase') {
  $dll = Get-ChildItem (Join-Path $gac $n) -Recurse -Filter "$n.dll" | Select-Object -First 1
  $refs += "/reference:$($dll.FullName)"
}
New-Item -ItemType Directory -Force $Out | Out-Null
Push-Location (Join-Path $repo 'src-tauri\overlay')
$icon = Join-Path $repo 'src-tauri\icons\icon.ico'
$extra = @(); if (Test-Path $icon) { $extra += "/win32icon:$icon" }
& $csc /nologo /optimize+ /target:winexe /platform:anycpu /utf8output /codepage:65001 @refs @extra "/out:$Out\HiltDesktop.exe" (Get-ChildItem *.cs | ForEach-Object Name)
$code = $LASTEXITCODE
Pop-Location
if ($code -eq 0) { "COMPILE OK -> $Out\HiltDesktop.exe" } else { "COMPILE FAILED ($code)" }
