---
id: "TASK-0002"
title: "Fix YouTube radio links and Turkish settings"
status: completed
schemaVersion: 2
dependencies:
  []
createdAt: "2026-12-07"
completedAt: 2026-12-07
---


## Purpose

Implement: Fix YouTube radio links and Turkish settings.

## Scope

- Select one YouTube video from watch, share, radio and Shorts links.
- Preview the selected language in Settings and apply it across the application when saved.

## Out of scope

-

## Affected files

-

## Required tests

-

## Acceptance criteria

- [x] Verify link handling, Turkish settings, the test suites, and Windows packaging.

## Test steps

1.

## Risks

-

## Rollback plan

Focused commit revert.

## Completion notes

- Clippy, 29 Rust tests, 12 frontend tests, production build, and ACKit verification passed.
- Both opt-in online tests passed. The reported YouTube link analyzed successfully, and the CC0 MP4 and MP3 outputs were independently verified.
- NSIS, four SHA-256 checks, launch, installation, reinstall, shortcuts, and uninstallation passed. See [verification](../../verification.md).
