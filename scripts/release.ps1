# Builds Hilt and publishes it as a GitHub release.
# Usage (PowerShell, from the repo root):  .\scripts\release.ps1
# Needs: Node, Rust (MSVC), git, and the GitHub CLI signed in (gh auth login).
$ErrorActionPreference = "Stop"
$conf = Get-Content src-tauri\tauri.conf.json -Raw | ConvertFrom-Json
$ver  = $conf.version
$tag  = "v$ver"

npm install
npm run tauri build

$setup = Get-ChildItem target\release\bundle\nsis\*setup.exe | Sort-Object LastWriteTime | Select-Object -Last 1
$exe   = "target\release\hilt.exe"
New-Item -ItemType Directory -Force dist-release | Out-Null
Copy-Item $setup.FullName "dist-release\Hilt-$ver-setup.exe" -Force
Copy-Item $exe "dist-release\Hilt-$ver-portable.exe" -Force
$sums = Get-ChildItem dist-release\*.exe | ForEach-Object {
  "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)" }
$sums | Set-Content dist-release\SHA256SUMS.txt

git add -A
git commit -m "Open source Hilt under MIT" 2>$null
git push origin main

gh release create $tag dist-release\* --title "Hilt $ver" --notes "Windows installer and portable exe. SHA-256 hashes are in SHA256SUMS.txt."
