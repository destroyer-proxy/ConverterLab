# Third-party notices

The MIT license covers original ConverterLab source. Separate components stay under their own licenses.

- The distribution includes dependency version and license inventories and available license, copyright, and notice files in `third-party/generated/`. Production packages generate these files from the pinned Windows Cargo dependency graph and the installed npm dependency graph.
- FFmpeg and FFprobe run as separate executables. Their runtime directory includes vendor licensing information and the release build supplies source and attribution details. The DLLs can be replaced by a user-built ABI-compatible build. Review the media distribution notices for the exact build and source information.
- The media downloader bundles isolated CPython, yt-dlp, yt-dlp-ejs and QuickJS-NG. Each has its own license and source information in `download-runtime/SOURCE-AND-LICENSES.md` and `download-runtime/licenses/`.
- PDFs created by ConverterLab embed IBM Plex Mono under the SIL Open Font License 1.1. The license accompanies the distribution. [Pinned source files](https://github.com/google/fonts/tree/4662aa00aa3cbe69de11428b65ead922c2ab9683/ofl/ibmplexmono)
- The standard Windows installer includes Microsoft's Evergreen WebView2 Runtime redistributable for offline installation. Microsoft licenses that runtime separately. [WebView2 redistribution terms](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)
- The installer is generated using NSIS and Tauri. See the component licenses in the generated dependency inventory and the [NSIS license](https://nsis.sourceforge.io/License).
