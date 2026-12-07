# Supported conversions

The application displays the available routes for the active installation. File extensions in parentheses are aliases. A file can still be rejected if its content is corrupt, a stream is unsupported, or the target cannot represent the data.

| Area | Inputs | Outputs and conditions |
| --- | --- | --- |
| Images | PNG/APNG, JPEG (JPG), WebP, BMP, TIFF (TIF), ICO, GIF, SVG | PNG, JPEG, lossless WebP, BMP, TIFF, ICO, GIF, AVIF. Animated GIF, APNG, and WebP can produce animated GIF. Static outputs require first-frame consent for animation. Multi-page TIFF needs first-page consent. ICO is limited to one representation of up to 256 × 256. SVG input is rasterized. AVIF supports encoding. |
| Video | MP4, MKV, AVI, MOV, WebM, WMV, FLV, MPEG (MPG), M4V, GIF | MP4, MKV, AVI, MOV, WebM, WMV, FLV, MPEG, M4V, animated GIF. Exact codecs depend on the bundled FFmpeg build. The original preset copies supported compatible streams when possible. Re-encoding, dimensions, frame rate, preset, quality, bitrate, and audio removal depend on the target. |
| Audio | MP3, WAV, FLAC, AAC, OGG, M4A, OPUS, AIFF (AIF), and supported video with an audio stream | MP3, WAV, FLAC, AAC, OGG, M4A, OPUS, AIFF as exposed by the installed encoder set. The first useful audio stream is selected. Sampling rate, mono or stereo, bitrate for lossy formats, and metadata handling depend on the target. |
| Documents | TXT, Markdown (MD), HTML (HTM), DOCX, ODT, PDF with a text layer, unencrypted EPUB | TXT from MD, HTML, DOCX, ODT, PDF, or EPUB. MD from TXT. HTML from TXT or MD. Text-only PDF and RTF from TXT, MD, HTML, DOCX, or ODT. EPUB reads the linear HTML/XHTML chapters of the first rendition. |
| Archives | Regular files and folders, ZIP, TAR, TAR.GZ, TAR.BZ2, TAR.XZ | Create any of the listed containers from selected files and folders. Inspect and extract each container to a new directory, or repack to a different container. Compression levels depend on the format. |
| Data | JSON, CSV, XML, YAML (YML), TOML | JSON, YAML, and XML from all listed inputs. CSV from CSV or uniform string-valued object arrays in JSON/YAML/TOML. TOML from JSON/YAML/TOML representable as a root table. |

## Representation choices

- Image options include resampling, aspect-ratio preservation, output-specific compression and quality, transparency handling, and readable EXIF/ICC metadata for supported targets. Output uses 8-bit channels. PNG and WebP can preserve transparency. JPEG, BMP, and partially transparent GIF require a supported background choice when transparency cannot be represented.
- Data conversions preserve structure or fail. CSV headers become keys and cell values stay strings. Typed ConverterLab XML represents structured values directly. Arbitrary XML to JSON or YAML requires explicit selection of the ordered XML tree mapping.
- PDF creation uses an embedded IBM Plex Mono font. Unsupported glyphs produce an error. Extraction needs actual text in the PDF. Page appearance, images, layout, OCR, PDF-to-DOCX, and PDF-to-image rendering are outside the built-in document providers.
- The built-in ZIP/TAR providers cap entries at 10,000, individual expanded files at 2 GiB, and total expanded output at 4 GiB. Encrypted archives, symlinks, device entries, 7Z, and standalone GZ, BZ2, and XZ streams are outside the current provider.
- Hardware video encoders, standalone AVIF decoding, raster-to-SVG vectorization, and advanced Office conversions are unavailable.
