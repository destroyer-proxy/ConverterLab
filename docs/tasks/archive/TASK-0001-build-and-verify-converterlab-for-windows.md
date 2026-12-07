---
id: "TASK-0001"
title: "Build and verify ConverterLab for Windows"
status: completed
schemaVersion: 2
dependencies:
  []
createdAt: "2026-12-06"
completedAt: 2026-12-06
---


## Purpose

Deliver an installable local file converter and media downloader for Windows x64.

## Scope

- Build the capability registry, bounded unified queue, native providers, online downloader, media integration, and desktop interface.
- Generate and verify the Windows installer and portable distribution with licensing information.

## Out of scope

- Remote publication and sharing files with external services.

## Affected files

- `src-tauri/`, `src/`, `scripts/`, `.github/`, and product documentation.

## Required tests

- Conversion round trips, malformed files, archive safety, queue transitions, output safety, and desktop installation.

## Acceptance criteria

- [x] Build, test, package, and verify the documented conversion and media download capabilities.

## Test steps

1. Run formatting, lint, type checks, and automated tests.
2. Launch the release build and check a conversion through the desktop interface.
3. Install and uninstall the Windows bundle and record artifact hashes.

## Risks

- External decoder availability, redistribution requirements, and the WebView2 runtime.

## Rollback plan

Focused commit revert.

## Completion notes

- Fixed 4 Rust clippy errors (`downloader.rs`, `engine_update.rs`, `providers/images.rs`, `providers/media.rs`) and formatted Rust sources (`cargo fmt`).
- Fixed Windows Winsock non-blocking inheritance bug in `src-tauri/src/network_proxy.rs` (`client.set_nonblocking(false)`), unblocking live media downloads on Windows.
- Allowed PEP 427 `.data/` wheel entries in `src-tauri/src/engine_update.rs`, unblocking official PyPI `yt-dlp` wheel verification and rollback.
- Fixed pre-1980 file timestamp clamping and clean staging in `scripts/package-windows.ps1` for `Compress-Archive`.
- Added `docs/verification.md` recording release verification evidence.
- Verification results:
  - `npm run lint`: pass (0 warnings)
  - `npm run typecheck`: pass
  - `npm test`: 12 passed, 0 failed
  - `npm run build`: pass
  - `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`: pass
  - `cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings`: pass
  - `cargo test --manifest-path src-tauri/Cargo.toml --locked`: 28 passed, 0 failed, 2 ignored
  - `cargo test --manifest-path src-tauri/Cargo.toml --locked public_downloads_are_verified_and_usable -- --ignored --nocapture`: 1 passed (MP4 1,128,375 bytes + MP3 34,316 bytes verified by FFprobe)
  - `cargo test --manifest-path src-tauri/Cargo.toml --locked official_release_stages_healthy_runtime_and_rolls_back -- --ignored --nocapture`: 1 passed
  - `.\scripts\package-windows.ps1 -SkipMedia`: pass (561 dependency notices, NSIS installer 327,490,986 bytes, portable ZIP 37,015,790 bytes, exe 27,170,816 bytes, FFmpeg source 265,888,098 bytes, all 4 SHA-256 hashes verified)
  - `.\scripts\smoke-installer.ps1 -Installer release\0.9.0\ConverterLab-0.9.0-windows-x64-setup.exe`: pass (per-user install, same-version reinstall, Start Menu shortcut, Desktop shortcut, FFprobe 9.1, clean uninstall)
  - Portable `ConverterLab.exe` GUI smoke launch: pass (`WindowTitle: 'ConverterLab'`, clean exit)
  - `ackit doctor` & `ackit scan --ci`: pass (0 findings, readiness 93/100)
