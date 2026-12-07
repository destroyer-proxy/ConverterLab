# Contributing

Use a local branch and check the [build prerequisites](README.md#build-from-source). Keep the capability registry, tests, and [format matrix](docs/formats.md) aligned. Add generated or lawfully redistributable fixtures for conversion paths and verify their outputs with an independent decoder where practical. Remove personal information from issue attachments.

Run the following from the repository root after preparing the media runtime and installing npm dependencies.

```powershell
npm run lint
npm run typecheck
npm test
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
ackit doctor
ackit scan --ci
```

For a release, match the application version in package.json, Cargo.toml, and tauri.conf.json and update both lockfiles. Run the packaging script and verify installation, upgrades, and uninstallation in disposable Windows environments. The tagged GitHub workflow creates a draft release for human review. Attach the complete matching media source archive when distributing the media binaries. Review the exact binary licenses and the recorded smoke tests before publishing.
