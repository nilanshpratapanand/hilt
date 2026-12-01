Set-Location (Split-Path -Parent $PSScriptRoot)
npm run build 2>&1 | Tee-Object build-bar.log
if ($LASTEXITCODE) { 'FRONTEND FAILED' | Tee-Object -Append build-bar.log; exit 1 }
npx tauri build --no-bundle 2>&1 | Tee-Object -Append build-bar.log
if ($LASTEXITCODE) { 'TAURI BUILD FAILED' | Tee-Object -Append build-bar.log; exit 1 }
'BUILD OK' | Tee-Object -Append build-bar.log
