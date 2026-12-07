# ConverterLab architecture

## Desktop and worker boundaries

Tauri serves embedded React and TypeScript assets in WebView2 on Windows. The browser layer renders data and calls explicit Rust commands. It receives only the main-window permission for job and drag/drop events. Native Rust commands own the file dialogs and grant referenced paths to the queue. Command-line paths and native drop payloads also grant their specific input paths.

The Rust capability registry combines native conversion providers with the bundled media engine's runtime encoder, muxer, demuxer, and filter inventory. Each path defines its input formats, output format, bounded settings, and limitations. The conversion queue revalidates every requested path and option separately from the UI. FFprobe validates media streams and the underlying format.

Queue state transitions from queued to processing and then to completed, failed, or cancelled. Workers run outside the application event loop and concurrency is bounded. An atomic cancellation signal reaches each provider. FFmpeg processes are terminated on cancellation. The UI receives updates by event, with an indeterminate indicator for work that cannot provide a measurable completion fraction.

Online media analysis and downloads invoke yt-dlp from an isolated, bundled runtime. Analysis results live in a bounded in-memory cache. Download workers use the same job state and finalization machinery, with a separate concurrency limit. yt-dlp traffic passes through a local HTTP proxy that resolves each destination and rejects private or local addresses. FFmpeg post-processing is restricted to local inputs. URL query strings are not included in persistent job history.

## Data and file handling

Every conversion writes into a temporary file or empty extraction directory under the destination filesystem. Workers promote a result only after conversion and cancellation checks. File finalization uses the platform's replace or no-clobber behavior according to the requested collision handling. Failure and cancellation clean temporary outputs through owned handles. Extraction is staged and never replaces an existing directory.

The queue stores versioned JSON settings and a bounded list of completed jobs. State is atomically replaced. A corrupt file is moved to a backup and defaults are loaded. The Windows installation uses the Tauri local app data directory. The portable marker makes product preferences and history stay in the portable folder's `data/` directory.

## Release

The standard installer is a current-user NSIS package with the offline Evergreen WebView2 installer. Bundling the latter inflates the installer but removes the need to fetch a desktop runtime on a fresh offline machine. The lighter portable ZIP relies on an existing Evergreen WebView2 installation. Both carry the same tested media binaries and third-party notices.
