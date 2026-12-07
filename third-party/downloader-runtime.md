# Bundled media download engine

ConverterLab runs `python.exe -I -m yt_dlp` using the Python Software Foundation's Windows x64 embeddable package. Python loads two pinned official PyPI wheels through an isolated path configuration. The bundled QuickJS-NG executable supports the local EJS challenge scripts. The application uses this runtime as a set of separate executables and packages.

| Component | Version | License and source |
| --- | --- | --- |
| CPython embeddable distribution | 3.14.10 | Python Software Foundation License and bundled notices. [Python source and Windows distribution](https://www.python.org/downloads/release/python-31410/) |
| yt-dlp | 2026.12.06 | Unlicense. [GitHub source](https://github.com/yt-dlp/yt-dlp/tree/2026.12.06) and [official wheel and source distribution](https://pypi.org/project/yt-dlp/2026.12.6/) |
| yt-dlp-ejs | 0.9.0 | See the wheel's license and credits for compiler and bundler components. [GitHub source](https://github.com/yt-dlp/ejs) and [official wheel and source distribution](https://pypi.org/project/yt-dlp-ejs/0.9.0/) |
| QuickJS-NG | 0.18.0 | MIT. [Source, license and Windows executable](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0) |

License texts are under `download-runtime/LICENSE.txt` and `download-runtime/licenses/`. `pwsh -File scripts/prepare-downloader.ps1` verifies all five inputs against `third-party/downloader-lock.json`, checks the Python Software Foundation's Authenticode signature, and tests the Python, EJS and QuickJS-NG entry points. The application can then invoke those tools without a separate Python or JavaScript installation. See the upstream requirements and runtime notes. [yt-dlp EJS documentation](https://github.com/yt-dlp/yt-dlp/wiki/EJS)
