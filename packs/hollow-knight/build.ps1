# Build the Hollow Knight plugin and put it in the catalog, with the source it was built from.
#   powershell -ExecutionPolicy Bypass -File packs\hollow-knight\build.ps1
# Needs: the .NET SDK, Hollow Knight (for its Assembly-CSharp.dll) and BepInEx 5's core folder.
param(
  [string]$GameDir = "$env:USERPROFILE\Desktop\Hollow Knight",
  [string]$BepInExDir = (Join-Path $PSScriptRoot '..\..\research-local\bepinex\x64\BepInEx\core')
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$out = Join-Path $here '..\..\catalog\games\hollow-knight'

& dotnet build (Join-Path $here 'HiltHollowKnight.csproj') -c Release -nologo -v q "-p:GameDir=$GameDir" "-p:BepInExDir=$((Resolve-Path $BepInExDir).Path)"
if ($LASTEXITCODE -ne 0) { throw "dotnet build failed ($LASTEXITCODE)" }

$dll = Join-Path $here 'bin\Release\netstandard2.1\HiltHollowKnight.dll'
$b64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes($dll)) -replace '(.{76})', "`$1`n"
[IO.File]::WriteAllText((Join-Path $out 'HiltHollowKnight.dll.b64'), $b64 + "`n")
Copy-Item (Join-Path $here 'Plugin.cs') (Join-Path $out 'Plugin.cs') -Force
Write-Host "OK  $((Get-Item $dll).Length) bytes -> catalog\games\hollow-knight"
