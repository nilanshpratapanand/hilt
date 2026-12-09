# Releasing Hilt

Releases are built on a Windows PC and published on the GitHub Releases page.

1. Change `version` in `src-tauri/tauri.conf.json` (and `package.json`, `src-tauri/Cargo.toml`).
2. Run `cargo test -p hilt-core` and `npm run build`.
3. Run `.\scripts\release.ps1` from the repo root. It builds the app, then copies the installer and the portable exe into `dist-release/` as `Hilt-<version>-setup.exe` and `Hilt-<version>-portable.exe`, writes `SHA256SUMS.txt`, pushes `main`, and creates the release tag `v<version>` with those files attached.

You need Node, Rust (MSVC), WebView2, git, and the GitHub CLI signed in (`gh auth login`).

## Checking a download

```
Get-FileHash .\Hilt-0.1.0-setup.exe -Algorithm SHA256
```

The hash must match the line in `SHA256SUMS.txt` on the release page.

## SmartScreen

The builds are not code-signed yet, so Windows SmartScreen may say "Windows protected your PC". Choose **More info**, then **Run anyway**, after checking the SHA-256.
