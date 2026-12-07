# Release Verification Record (0.9.0)

## 0.9.1 follow-up

- The application downloader analyzed the reported YouTube radio link as a single video. It returned MP4, MP3, M4A, WAV, FLAC, OPUS, MKV and WebM choices. This check covered analysis.
- Both opt-in online tests passed. The downloader downloaded the CC0 MDN MP4 and MP3 samples and verified each output with FFprobe. The updater staged and rolled back an engine release from PyPI.
- The extra direct MP4 tests did not expose MP3 because the generic extractor returned no stream codec metadata, even though independent local probes found audio. Local conversion remains available for these files.
- 29 Rust tests and 12 frontend tests passed. Clippy, lint, TypeScript and the production frontend build passed.
- In the Edge UI fixture, selecting Turkish changed the settings labels before saving. Saving sent `tr` to the settings interface and updated the HTML language to `tr`.
- Windows x64 NSIS build produced a 327,494,504-byte installer and a 38,024,199-byte portable ZIP. All four artifact hashes match the manifest. A staged production executable opened its window. Per-user installation, same-version reinstall, Start Menu and Desktop shortcuts, the installed FFprobe executable, and uninstallation passed.

## Environment

- Operating system: Windows x64 (`x86_64-pc-windows-msvc`)
- Rust toolchain: `rustc 1.100.0 (0ef1bc386 2026-11-09)`
- Node.js / npm: `v24.19.0` / `11.17.0`
- Bundled FFmpeg / FFprobe: `9.1`
- Bundled downloader engine: isolated CPython 3.14 + `yt-dlp` + `yt-dlp-ejs` + QuickJS-NG

## Automated Checks

| Check | Result |
| --- | --- |
| `npm run lint` | Pass (0 warnings) |
| `npm run typecheck` | Pass |
| `npm test` | Pass (12 passed, 0 failed) |
| `npm run build` | Pass (`dist/` built in ~0.5s) |
| `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` | Pass |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings` | Pass |
| `cargo test --manifest-path src-tauri/Cargo.toml --locked` | Pass (28 passed, 0 failed, 2 ignored) |
| `ackit doctor` | Pass |
| `ackit scan --ci` | Pass (0 findings, readiness 93/100 >= 80) |

## Live Media Downloader & Engine Updater Verification

- `cargo test --manifest-path src-tauri/Cargo.toml --locked public_downloads_are_verified_and_usable -- --ignored --nocapture`: Pass
  - MP4 downloaded via Generic extractor (`https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4`) and verified by FFprobe (`1,128,375` bytes).
  - MP3 downloaded via Generic extractor (`https://interactive-examples.mdn.mozilla.net/media/cc0-audio/t-rex-roar.mp3`) and verified by FFprobe (`34,316` bytes).
- `cargo test --manifest-path src-tauri/Cargo.toml --locked official_release_stages_healthy_runtime_and_rolls_back -- --ignored --nocapture`: Pass
  - Verified PyPI release metadata fetch, SHA-256 wheel verification, PEP 427 archive layout check, staged runtime healthcheck, activation, and rollback to bundled runtime.

## Packaging & Installer Verification

- Portable launch on the local Windows host opened the ConverterLab window in 2,962 ms in a single process-to-window measurement.

- `scripts/package-windows.ps1 -SkipMedia`: Pass
  - Collected third-party dependency notices for 561 Cargo + npm packages (`third-party/generated/LICENSES.md` and `inventory.json`).
  - Built release `ConverterLab.exe`, NSIS installer, portable ZIP, corresponding FFmpeg source archive, and `SHA256SUMS.txt`.
  - All 4 entries in `release/0.9.0/SHA256SUMS.txt` matched recomputed SHA-256 hashes.
- `scripts/smoke-installer.ps1 -Installer release/0.9.0/ConverterLab-0.9.0-windows-x64-setup.exe`: Pass
  - Verified silent per-user installation (`HKCU` Installed Apps registration) and same-version reinstall.
  - Verified Start Menu shortcut (`ConverterLab\ConverterLab.lnk`) and Desktop shortcut (`ConverterLab.lnk`).
  - Verified installed `media-runtime/ffprobe.exe` execution (`ffprobe version 9.1`).
  - Verified silent uninstall cleanly removed the application, registry entry, and Start Menu shortcut.

## Known Limitations

- The NSIS installer and executable are unsigned; Windows SmartScreen may show a reputation warning until signed.
- Only Windows x64 (local host environment) was exercised for this release.
