# ConverterLab

Universal File Converter & Media Downloader
Created by Can

**Convert anything. Download effortlessly.**

ConverterLab is a Windows desktop converter and media downloader. Convert images, audio, video, documents, archives, and structured data locally, or analyze a public media URL and download available formats through yt-dlp. Original application code is MIT-licensed. The app has no account, advertising, telemetry, or API keys.

## Install on Windows

**[Download the compact Windows x64 installer · v0.9.1](https://github.com/destroyer-proxy/ConverterLab/releases/download/v0.9.1/ConverterLab-0.9.1-windows-x64-compact-setup.exe)**

1. Run the downloaded EXE and complete the installation.
2. Open **ConverterLab** from the Start menu.
3. To switch to Turkish, go to **Settings → Language**, select **Türkçe**, and save your changes.

[Portable ZIP](https://github.com/destroyer-proxy/ConverterLab/releases/download/v0.9.1/ConverterLab-0.9.1-windows-x64-portable.zip) · [Offline installer and checksums](https://github.com/destroyer-proxy/ConverterLab/releases/tag/v0.9.1)

The compact installer includes the media runtime and uses the WebView2 Runtime already on your PC. If WebView2 is missing, setup needs internet access to download it from Microsoft. The offline installer includes Microsoft's Evergreen WebView2 redistributable. Both install for the current Windows user. Launch ConverterLab from the Start menu or desktop shortcut. Uninstall from **Settings → Apps → Installed apps**.

The portable ZIP works on a Windows x64 machine with Microsoft Edge WebView2 Runtime already installed. Extract every file into a writable directory and run `ConverterLab.exe`. Keep the media folder beside the application. The separate release executable is for inspection or deployment into a prepared installation with the runtime files.

ConverterLab targets Windows 10 and Windows 11 x64 with WebView2. Only environments listed in the [release verification record](docs/verification.md) were exercised. The current installer is unsigned. Windows SmartScreen may display a reputation warning. Check the download against `SHA256SUMS.txt` before installing.

## Convert files

1. Drop files or folders onto ConverterLab, use the system file picker, or pass paths as command-line arguments.
2. Choose a conversion category and output format. The application derives available formats and controls from the local conversion engines.
3. Keep the output beside the original or select another folder. Use **Advanced** for per-format options and per-file overrides.
4. Start the batch. Follow progress in the queue, cancel work, retry recent failed jobs, or open completed outputs.

The archive view can inspect supported containers, extract into a new folder, or pack multiple selected roots into one archive. File name collisions are handled by saving a new name, skipping, or replacing a regular destination file after confirmation. ConverterLab protects selected source paths from replacement.

## Download media

Open **Media Downloader**, paste one public HTTP or HTTPS URL per line, analyze the source, choose a format and an available maximum resolution, select a destination, and start the download. The queue shows download and conversion progress when measurable. Only download media you have permission to use. Existing creator attribution and watermarks remain part of the source.

The bundled yt-dlp engine changes with its upstream project. Supported services, formats, and publicly available content can change. See [media platform details](docs/media-platforms.md). Files are obtained directly from the source service and its media hosts. The downloader needs internet access, while local conversions work offline.

English and Turkish are available. Use the system appearance or choose the light or dark theme. Preferences and the configured number of recent jobs are stored locally. Set history retention to zero or clear history in Settings.

## Formats, fidelity, and privacy

See the [conversion matrix](docs/formats.md) for exact input and output support, limitations, and settings. Animated images and transparency are preserved where supported. Some conversions require a deliberate choice to flatten transparency or keep only the first frame. Conversion to a lossless audio format cannot recover information lost in the source.

The Windows packages carry FFmpeg, FFprobe, and an isolated yt-dlp runtime. If media binaries or their DLLs are missing, the corresponding functions report their unavailability and built-in providers remain available. Document layout conversion, OCR, PDF rendering, and hardware encoding are unavailable in this release.

The app performs conversions offline. URL analysis, media downloads, and requested update checks access the internet. FFmpeg uses local files, and the frontend has no general filesystem, shell, or network API. Opening a completed result hands the file to its Windows default app, which controls its own network and privacy behavior. Windows and WebView2 can independently maintain their own caches and perform system updates. See the [security model](SECURITY.md) and [third-party notices](THIRD_PARTY_NOTICES.md).

## Build from source

Install Rust 1.100.0 with the x64 MSVC target and clippy and rustfmt components, Node.js 24.19.0, PowerShell 7, Visual Studio C++ Build Tools and the Windows SDK, and Microsoft Edge WebView2. Run these commands from the repository root.

```powershell
rustup toolchain install 1.100.0 --profile minimal --component clippy --component rustfmt
rustup override set 1.100.0
npm ci
./scripts/prepare-media.ps1
./scripts/prepare-downloader.ps1
npm run tauri -- dev
```

For the installer, portable ZIP, executable, dependency notices, matching media source, and checksums, run `./scripts/package-windows.ps1 -SkipMedia` after media preparation. The build downloads pinned dependencies and release build tools. Installed core conversions do not need those downloads or developer tools.

See [architecture](docs/architecture.md), [contributing](CONTRIBUTING.md), and the [changelog](CHANGELOG.md).
