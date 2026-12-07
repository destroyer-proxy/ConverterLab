# ConverterLab security

Conversion takes place on the user's device. Choose inputs and output folders from the system dialog, pass inputs as command-line arguments, or drop them onto the application. The UI can request registered conversions on approved inputs. It cannot run arbitrary system commands.

The queue creates private temporary outputs in the destination directory. It promotes successful results after checking cancellation and name collisions. Archive extraction accepts regular files and directories and rejects links, unsafe filenames, duplicate paths, and excessive entry count, size, and expansion. Source files are kept in place.

FFmpeg and FFprobe run with bounded diagnostic output and local protocol restrictions. Converters process untrusted file formats under the current user account. A resource limit or a format allowlist cannot guarantee protection against every parser defect. Current-user permissions, OS and WebView2 updates, and current converter dependencies are part of the deployment security model.

Media analysis and downloading use yt-dlp in an isolated local runtime. A local proxy validates destination addresses for media requests. URL credentials, browser cookies, external plugins, playlists, and remote code components are excluded from the workflow. Use media only when you have permission to download it.

Report security defects privately to the maintainers using **Report a vulnerability** after private vulnerability reporting is enabled on the published repository. For a local checkout, pass a private report to the owner. Include the affected version, Windows build, expected and actual results, and the least-sensitive fixture needed to reproduce the behavior. Keep unpatched details, personal files, and credentials out of public issues.
