# Media platforms

ConverterLab uses the bundled yt-dlp engine to inspect public HTTP and HTTPS media links. Extractors include support for services such as YouTube, X, TikTok, Instagram, Facebook, Reddit, Vimeo, Dailymotion, and SoundCloud. Availability depends on the source, the media item, and the installed engine version. The application reports unsupported, unavailable, private, or authentication-required items.

Only accessible, non-DRM media with supported streams is considered. The app does not collect account credentials or browser cookies. Playlists and live broadcasts are excluded. A selected maximum resolution may result in a lower available resolution. MP3 re-encoding cannot recover detail missing from the source.

The downloader accepts public destinations and routes engine traffic through a local proxy that rejects private or local network destinations. Temporary media is removed after failure or cancellation. The history stores the media title and output location, not URL query parameters.

Review the separate release verification record for tested sites and media. The presence of a yt-dlp extractor does not assert successful live testing or availability of every item.
