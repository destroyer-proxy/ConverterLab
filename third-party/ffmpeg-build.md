# Bundled FFmpeg build

ConverterLab invokes FFmpeg and FFprobe as separate local executables. The media runtime uses unmodified upstream FFmpeg 9.1 sources. The build script enables a restricted set of muxers, demuxers, decoders, encoders and filters. The build enables the `file` and `pipe` protocols and disables network support. FFmpeg is licensed under LGPL-2.1-or-later for this configuration.

The dynamically linked codec libraries come from the MSYS2 MINGW64 repository. The media runtime directory includes their license texts. ConverterLab's own MIT license is independent of those licenses. Codec DLLs can be replaced with ABI-compatible builds.

| Component | Package version | License |
| --- | --- | --- |
| FFmpeg | 9.1 | LGPL-2.1-or-later |
| LAME | 4.0-1 | LGPL-2.0-or-later |
| mpg123 | 1.33.7-2 | LGPL-2.1-or-later |
| libogg | 1.3.6-1 | BSD-3-Clause |
| libvorbis | 1.3.7-3 | BSD-3-Clause |
| libvpx | 1.17.0-1 | BSD-3-Clause and WebM patent grant |
| Opus | 1.6.1-2 | BSD-3-Clause |
| OpenH264 | 2.7.0-1 | BSD-2-Clause |
| GCC runtime and libstdc++ | 16.2.0-7 | GPL-3.0-or-later with GCC Runtime Library Exception 3.1 |
| winpthreads | 14.0.0.r777.g38da246f8-1 | Included MinGW-w64 / winpthreads notices |

## Corresponding source and rebuild

The release includes `ffmpeg-corresponding-source.zip` alongside the Windows packages. Keep this archive available at the same location as any redistributed binary packages. The archive contains the signed upstream FFmpeg source, MSYS2 source packages with patches and package build recipes for the shipped DLLs, the FFmpeg build script, and the recorded build configuration. Follow each source package's included `PKGBUILD` in an MSYS2 MINGW64 shell to rebuild that library. Rebuild FFmpeg with `bash build-ffmpeg.sh SOURCE_DIR BUILD_DIR`. The script expects the DLL development packages, `make`, `diffutils`, NASM, pkgconf and GCC in the MINGW64 environment.

`pwsh -File scripts/prepare-media.ps1` prepares the build under `.media-cache`, extracts the runtime into `src-tauri/media-runtime`, and writes the corresponding-source archive into `release`. The FFmpeg and codec source and binary package checksums are pinned in `third-party/media-lock.json`. The FFmpeg release signature is verified against the project's documented signing key.

- [FFmpeg source and release signing information](https://ffmpeg.org/download.html)
- [FFmpeg licensing](https://ffmpeg.org/legal.html)
- [MSYS2 packaging sources](https://github.com/msys2/MINGW-packages)
