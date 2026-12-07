use crate::network_proxy::{Proxy, validate_url};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const ANALYZE_TIMEOUT: Duration = Duration::from_secs(100);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(3 * 60 * 60);
const MAX_METADATA: usize = 8 * 1024 * 1024;
const MAX_DOWNLOAD: u64 = 4 * 1024 * 1024 * 1024;
const RESERVE: u64 = 64 * 1024 * 1024;
const HYGIENE: &[&str] = &[
    "--ignore-config",
    "--no-plugin-dirs",
    "--no-update",
    "--no-remote-components",
    "--no-js-runtimes",
    "--no-cache-dir",
    "--no-cookies",
    "--no-cookies-from-browser",
    "--no-exec",
    "--no-playlist",
    "--playlist-items",
    "1",
    "--default-search",
    "error",
    "--no-color",
    "--no-geo-bypass",
];
const SAFE_PROTOCOLS: &[&str] = &["http", "https", "m3u8_native", "http_dash_segments"];
const PROTOCOL_PATTERN: &str = "[protocol~='^(https?|m3u8_native|http_dash_segments)$']";

pub(crate) struct Downloader {
    bundled: PathBuf,
    override_dir: Mutex<Option<PathBuf>>,
    media_dir: PathBuf,
    versions: Mutex<HashMap<PathBuf, Result<String, String>>>,
}

#[derive(Clone)]
struct Engine {
    python: PathBuf,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    js_runtime: Option<(&'static str, PathBuf)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadStatus {
    pub available: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaInfo {
    pub title: String,
    pub platform: String,
    pub duration_seconds: Option<f64>,
    pub resolutions: Vec<u32>,
    pub codecs: Vec<String>,
    pub estimated_bytes: Option<u64>,
    pub formats: Vec<String>,
    pub thumbnail: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadOptions {
    pub format: String,
    pub max_height: Option<u32>,
    pub mp3_bitrate: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Progress {
    pub fraction: Option<f64>,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<f64>,
    pub converting: bool,
}

impl Downloader {
    pub(crate) fn discover(resource_dir: Option<&Path>, _state_dir: &Path) -> Self {
        let root = resource_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        Self {
            bundled: root.join("download-runtime"),
            media_dir: root.join("media-runtime"),
            override_dir: Mutex::new(None),
            versions: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn set_override(&self, dir: Option<PathBuf>) {
        *self
            .override_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = dir;
        self.versions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    pub(crate) fn status(&self) -> DownloadStatus {
        let result = self.engine().and_then(|engine| {
            let mut versions = self
                .versions
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            versions
                .entry(engine.python.clone())
                .or_insert_with(|| engine.version())
                .clone()
        });
        match result {
            Ok(version) => DownloadStatus {
                available: true,
                version: Some(version),
                error: None,
            },
            Err(error) => DownloadStatus {
                available: false,
                version: None,
                error: Some(error),
            },
        }
    }

    fn engine(&self) -> Result<Engine, String> {
        let dir = self
            .override_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .unwrap_or_else(|| self.bundled.clone());
        let python =
            executable(&dir, "python").ok_or("The media downloader runtime is unavailable")?;
        let ffmpeg =
            executable(&self.media_dir, "ffmpeg").ok_or("The bundled FFmpeg is unavailable")?;
        let ffprobe =
            executable(&self.media_dir, "ffprobe").ok_or("The bundled FFprobe is unavailable")?;
        let js_runtime =
            [("deno", "deno"), ("quickjs", "qjs")]
                .into_iter()
                .find_map(|(kind, name)| {
                    executable(&dir, name)
                        .or_else(|| executable(&self.bundled, name))
                        .map(|path| (kind, path))
                });
        Ok(Engine {
            python,
            ffmpeg,
            ffprobe,
            js_runtime,
        })
    }

    pub(crate) fn analyze(&self, url: &str) -> Result<MediaInfo, String> {
        let url = validated_url(url)?;
        let engine = self.engine()?;
        let proxy = Proxy::new()?;
        let scratch =
            tempfile::tempdir().map_err(|_| "Could not create a temporary downloader directory")?;
        let mut command = engine.command(scratch.path());
        configure_network(&mut command, &proxy);
        command.args([
            "--simulate",
            "--flat-playlist",
            "--match-filter",
            "!is_live",
            "--dump-single-json",
            "--batch-file",
            "-",
        ]);
        let process = run(
            &mut command,
            Some(&url),
            ANALYZE_TIMEOUT,
            &AtomicBool::new(false),
            None,
            None,
        )?;
        #[cfg(test)]
        if url == "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4"
            && !process.status.success()
        {
            eprintln!(
                "Public demo diagnostic: {}",
                String::from_utf8_lossy(&process.stderr)
            );
        }
        ensure_success(&process)?;
        parse_info(&process.stdout)
    }

    pub(crate) fn download(
        &self,
        url: &str,
        options: &DownloadOptions,
        destination: &Path,
        cancelled: &AtomicBool,
        report: &dyn Fn(Progress),
    ) -> Result<(), String> {
        check_cancelled(cancelled)?;
        let url = validated_url(url)?;
        let engine = self.engine()?;
        let parent = destination.parent().ok_or("Missing download directory")?;
        require_space(parent)?;
        let scratch = tempfile::Builder::new()
            .prefix("download-")
            .tempdir_in(parent)
            .map_err(|_| "Could not create a temporary downloader directory")?;
        let mut command = engine.command(scratch.path());
        let proxy = Proxy::new()?;
        configure_network(&mut command, &proxy);
        configure_output(&mut command, options)?;
        command.args([
            "--downloader", "native", "--no-simulate", "--quiet", "--progress", "--newline", "--progress-delta", "0.3",
            "--match-filter", "!is_live & !playlist_id", "--max-filesize", "4G", "--no-continue", "--no-mtime",
            "--no-overwrites", "--no-write-info-json", "--no-write-thumbnail", "--no-embed-metadata", "--no-embed-thumbnail",
            "--output", "media.%(ext)s", "--postprocessor-args", "ffmpeg_i:-protocol_whitelist file,pipe,crypto,data",
            "--print", "before_dl:CL_START:%(requested_formats.:.format_id)j",
            "--progress-template", "download:CL_PROGRESS:%(progress.downloaded_bytes)j:%(progress.total_bytes)j:%(progress.total_bytes_estimate)j:%(progress.speed)j:%(progress.eta)j",
            "--progress-template", "postprocess:CL_CONVERT", "--batch-file", "-",
        ]);
        let process = run(
            &mut command,
            Some(&url),
            DOWNLOAD_TIMEOUT,
            cancelled,
            Some(scratch.path()),
            Some(report),
        )?;
        ensure_success(&process)?;
        let mut file = scratch.path().join(format!("media.{}", options.format));
        let size = file
            .metadata()
            .map_err(|_| "The selected download did not produce an output file")?
            .len();
        if size == 0 || size > MAX_DOWNLOAD {
            return Err("The download is empty or exceeds the size limit".into());
        }
        report(Progress {
            converting: true,
            ..Progress::default()
        });
        let bitrate = engine.verify(&file, &options.format, cancelled)?;
        let requested = u64::from(options.mp3_bitrate.unwrap_or(192)) * 1_000;
        if options.format == "mp3"
            && bitrate.is_none_or(|actual| actual.abs_diff(requested) > 1_000)
        {
            let normalized = scratch.path().join("encoded.mp3");
            engine.encode_mp3(&file, &normalized, requested, cancelled)?;
            if engine
                .verify(&normalized, "mp3", cancelled)?
                .is_none_or(|actual| actual.abs_diff(requested) > 1_000)
            {
                return Err("The completed MP3 differs from the selected bitrate".into());
            }
            file = normalized;
        }
        copy_completed(&file, destination, cancelled)
    }
}

pub(crate) fn validated_url(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.len() > 4096 || input.chars().any(char::is_control) {
        return Err("A media URL must be one line and at most 4,096 bytes".into());
    }
    let url = validate_url(input)?;
    Ok(single_youtube_video(url).to_string())
}

fn single_youtube_video(mut url: url::Url) -> url::Url {
    url.set_fragment(None);
    let Some(host) = url.host_str() else {
        return url;
    };
    let video = match (host, url.path()) {
        ("youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com", "/watch") => {
            url.query_pairs()
                .find(|(key, _)| key == "v")
                .map(|(_, value)| value.into_owned())
        }
        ("youtu.be", path) => path.strip_prefix('/').map(str::to_owned),
        ("youtube.com" | "www.youtube.com" | "m.youtube.com", path) => path
            .strip_prefix("/shorts/")
            .or_else(|| path.strip_prefix("/live/"))
            .map(str::to_owned),
        _ => None,
    };
    if let Some(id) = video.filter(|id| {
        id.len() == 11
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }) {
        let mut single = url::Url::parse("https://www.youtube.com/watch").expect("static URL");
        single.query_pairs_mut().append_pair("v", &id);
        return single;
    }
    url
}

#[test]
fn youtube_radio_links_select_one_video() {
    for input in [
        "https://www.youtube.com/watch?v=vG_Z1JDkTd8&list=RDvG_Z1JDkTd8&start_radio=1",
        "https://youtu.be/vG_Z1JDkTd8?si=example",
        "https://m.youtube.com/shorts/vG_Z1JDkTd8?feature=share",
    ] {
        assert_eq!(
            single_youtube_video(url::Url::parse(input).unwrap()).as_str(),
            "https://www.youtube.com/watch?v=vG_Z1JDkTd8"
        );
    }
    for input in [
        "https://www.youtube.com/playlist?list=123",
        "https://example.com/watch?v=vG_Z1JDkTd8&list=abc",
    ] {
        assert_eq!(
            single_youtube_video(url::Url::parse(input).unwrap()).as_str(),
            input
        );
    }
}

fn executable(directory: &Path, name: &str) -> Option<PathBuf> {
    let candidate = directory.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !candidate.is_file() {
        return None;
    }
    // Canonicalize for safe executable resolution even with a private working directory.
    candidate.canonicalize().ok().map(|path| local_path(&path))
}

fn local_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(stripped) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{stripped}"));
        }
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path.to_owned()
}

impl Engine {
    fn command(&self, work: &Path) -> Command {
        let mut command = Command::new(&self.python);
        hide(&mut command);
        command
            .current_dir(work)
            .args(["-I", "-m", "yt_dlp"])
            .args(HYGIENE);
        for name in [
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "no_proxy",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "PYTHONPATH",
            "PYTHONHOME",
            "PYTHONSTARTUP",
            "SSLKEYLOGFILE",
            "DENO_AUTH_TOKENS",
            "DENO_TLS_CA_STORE",
            "DENO_CERT",
        ] {
            command.env_remove(name);
        }
        command.env("DENO_DIR", work.join("deno-cache"));
        command.arg("--ffmpeg-location").arg(&self.ffmpeg);
        if let Some((kind, executable)) = &self.js_runtime {
            let mut argument = OsString::from(format!("{kind}:"));
            argument.push(executable);
            command.arg("--js-runtimes").arg(argument);
        }
        command
    }

    fn version(&self) -> Result<String, String> {
        let scratch = tempfile::tempdir().map_err(|_| "Could not check the downloader runtime")?;
        let process = run(
            self.command(scratch.path()).arg("--version"),
            None,
            Duration::from_secs(8),
            &AtomicBool::new(false),
            None,
            None,
        )?;
        ensure_success(&process)?;
        let version = std::str::from_utf8(&process.stdout)
            .map_err(|_| "Downloader reported an invalid version")?
            .trim();
        if version.len() < 8
            || version.len() > 32
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte))
        {
            return Err("Downloader reported an invalid version".into());
        }
        Ok(version.to_owned())
    }

    fn verify(
        &self,
        file: &Path,
        format: &str,
        cancelled: &AtomicBool,
    ) -> Result<Option<u64>, String> {
        let mut command = Command::new(&self.ffprobe);
        hide(&mut command);
        command
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "mov,mp3,matroska,webm,ogg,wav,flac",
                "-probesize",
                "8000000",
                "-analyzeduration",
                "8000000",
                "-show_entries",
                "format=format_name:stream=codec_type,codec_name,bit_rate",
                "-of",
                "json",
            ])
            .arg(local_path(file));
        let output = run(
            &mut command,
            None,
            Duration::from_secs(25),
            cancelled,
            None,
            None,
        )?;
        if !output.status.success() {
            return Err("The completed file could not be independently verified".into());
        }
        let info: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|_| "The completed file could not be independently verified")?;
        let types = info["streams"]
            .as_array()
            .ok_or("The completed file contains no usable media stream")?;
        let mut names = info["format"]["format_name"]
            .as_str()
            .unwrap_or_default()
            .split(',');
        let expected = match format {
            "mp4" | "m4a" => "mov",
            "mkv" | "webm" => "matroska",
            "opus" => "ogg",
            other => other,
        };
        let video = matches!(format, "mp4" | "mkv" | "webm");
        let required = if video { "video" } else { "audio" };
        let stream = types.iter().find(|stream| stream["codec_type"] == required);
        if !names.any(|item| item == expected) || stream.is_none() {
            return Err("The completed file differs from the selected output format".into());
        }
        Ok(stream
            .and_then(|stream| stream["bit_rate"].as_str())
            .and_then(|rate| rate.parse().ok()))
    }

    fn encode_mp3(
        &self,
        source: &Path,
        destination: &Path,
        bitrate: u64,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        let mut command = Command::new(&self.ffmpeg);
        hide(&mut command);
        command
            .args([
                "-v",
                "error",
                "-nostdin",
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "mp3",
                "-i",
            ])
            .arg(local_path(source))
            .args([
                "-vn",
                "-map_metadata",
                "-1",
                "-c:a",
                "libmp3lame",
                "-b:a",
                &bitrate.to_string(),
                "-f",
                "mp3",
            ])
            .arg(local_path(destination));
        let output = run(
            &mut command,
            None,
            DOWNLOAD_TIMEOUT,
            cancelled,
            destination.parent(),
            None,
        )?;
        if !output.status.success() {
            return Err("The downloaded audio could not be encoded at the selected bitrate".into());
        }
        Ok(())
    }
}

fn configure_network(command: &mut Command, proxy: &Proxy) {
    let endpoint = proxy.url();
    command.args([
        "--proxy",
        endpoint,
        "--socket-timeout",
        "20",
        "--retries",
        "2",
        "--fragment-retries",
        "2",
        "--extractor-retries",
        "1",
    ]);
    command
        .env("http_proxy", endpoint)
        .env("https_proxy", endpoint)
        .env("all_proxy", endpoint)
        .env("no_proxy", "");
}

fn configure_output(command: &mut Command, options: &DownloadOptions) -> Result<(), String> {
    let height = match options.max_height {
        Some(height) if (32..=4320).contains(&height) => format!("[height<={height}]"),
        Some(_) => return Err("Unsupported video height".into()),
        None => String::new(),
    };
    let video = |selector: &str| format!("{selector}{height}{PROTOCOL_PATTERN}");
    let audio = |selector: &str| format!("{selector}{PROTOCOL_PATTERN}");
    let selector = match options.format.as_str() {
        "mp4" => format!(
            "{}+{}/{}/{}+{}/{}",
            video("bv[ext=mp4][vcodec^=avc]"),
            audio("ba[ext=m4a]"),
            video("b[ext=mp4][vcodec^=avc]"),
            video("bv[ext=mp4]"),
            audio("ba[ext=m4a]"),
            video("b[ext=mp4]")
        ),
        "webm" => format!(
            "{}+{}/{}",
            video("bv[ext=webm]"),
            audio("ba[ext=webm]"),
            video("b[ext=webm]")
        ),
        "mkv" => format!("{}+{}/{}", video("bv"), audio("ba"), video("b")),
        "mp3" | "m4a" | "wav" | "flac" | "opus" => format!("{}/{}", audio("ba"), audio("b")),
        _ => return Err("Unsupported download output format".into()),
    };
    command.args(["--format", &selector]);
    if matches!(options.format.as_str(), "mp4" | "mkv" | "webm") {
        command.args([
            "--merge-output-format",
            &options.format,
            "--remux-video",
            &options.format,
        ]);
    } else {
        command.args(["--extract-audio", "--audio-format", &options.format]);
        if options.format == "mp3" {
            let bitrate = options.mp3_bitrate.unwrap_or(192);
            if !matches!(bitrate, 128 | 192 | 256 | 320) {
                return Err("Unsupported MP3 output bitrate".into());
            }
            command.arg("--audio-quality").arg(format!("{bitrate}K"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct EngineInfo {
    #[serde(rename = "_type")]
    kind: Option<String>,
    title: Option<String>,
    extractor_key: Option<String>,
    duration: Option<f64>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    is_live: Option<bool>,
    formats: Option<Vec<StreamInfo>>,
    availability: Option<String>,
    #[serde(flatten)]
    stream: StreamInfo,
}

#[derive(Deserialize, Default)]
struct StreamInfo {
    ext: Option<String>,
    vcodec: Option<String>,
    acodec: Option<String>,
    protocol: Option<String>,
    height: Option<u32>,
    has_drm: Option<bool>,
}

fn parse_info(bytes: &[u8]) -> Result<MediaInfo, String> {
    let info: EngineInfo = serde_json::from_slice(bytes)
        .map_err(|_| "The downloader did not return readable media details")?;
    if info.kind.as_ref().is_some_and(|kind| kind != "video") {
        return Err(
            "Open a single media item to analyze. Playlists and bulk links are unsupported".into(),
        );
    }
    if info.is_live == Some(true) {
        return Err("Select a recording that has finished broadcasting".into());
    }
    if matches!(
        info.availability.as_deref(),
        Some("private" | "premium_only" | "subscriber_only" | "needs_auth")
    ) {
        return Err(
            "This media requires authorization or an account that ConverterLab does not collect"
                .into(),
        );
    }
    let streams = info.formats.unwrap_or_else(|| vec![info.stream]);
    let mut resolutions = BTreeSet::new();
    let mut codecs = BTreeSet::new();
    let mut video = false;
    let mut audio = false;
    let mut mp4_video = false;
    let mut mp4_audio = false;
    let mut mp4_combined = false;
    let mut webm_video = false;
    let mut webm_audio = false;
    let mut webm_combined = false;
    let mut video_containers = BTreeSet::new();
    for stream in streams.iter().filter(|stream| {
        stream.has_drm != Some(true)
            && stream
                .protocol
                .as_deref()
                .is_some_and(|protocol| SAFE_PROTOCOLS.contains(&protocol))
    }) {
        let vcodec = stream
            .vcodec
            .as_deref()
            .filter(|codec| *codec != "none" && !codec.is_empty());
        let acodec = stream
            .acodec
            .as_deref()
            .filter(|codec| *codec != "none" && !codec.is_empty());
        let has_video = vcodec.is_some();
        let audio_container = matches!(
            stream.ext.as_deref(),
            Some("mp3" | "m4a" | "wav" | "flac" | "opus" | "ogg" | "aac")
        );
        let has_audio =
            acodec.is_some() || (audio_container && stream.acodec.is_none() && !has_video);
        if stream.acodec.is_none()
            && stream.vcodec.is_none()
            && let Some(container @ ("mp4" | "webm" | "mkv")) = stream.ext.as_deref()
        {
            video_containers.insert(container);
        }
        video |= has_video;
        audio |= has_audio;
        if has_video && let Some(height) = stream.height.filter(|h| (32..=4320).contains(h)) {
            resolutions.insert(height);
        }
        mp4_video |= has_video && !has_audio && stream.ext.as_deref() == Some("mp4");
        mp4_audio |= has_audio && !has_video && stream.ext.as_deref() == Some("m4a");
        mp4_combined |= has_video && has_audio && stream.ext.as_deref() == Some("mp4");
        webm_video |= has_video && !has_audio && stream.ext.as_deref() == Some("webm");
        webm_audio |= has_audio && !has_video && stream.ext.as_deref() == Some("webm");
        webm_combined |= has_video && has_audio && stream.ext.as_deref() == Some("webm");
        for codec in [vcodec, acodec].into_iter().flatten() {
            if codec.len() <= 48
                && codec
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            {
                codecs.insert(codec.to_owned());
            }
        }
    }
    let mut formats = Vec::new();
    if mp4_combined || (mp4_video && mp4_audio) || video_containers.contains("mp4") {
        formats.push("mp4".to_owned());
    }
    if audio {
        formats.extend(["mp3", "m4a", "wav", "flac", "opus"].map(str::to_owned));
    }
    if video || !video_containers.is_empty() {
        formats.push("mkv".to_owned());
    }
    if webm_combined || (webm_video && webm_audio) || video_containers.contains("webm") {
        formats.push("webm".to_owned());
    }
    if formats.is_empty() {
        return Err("No supported public audio or video streams were found".into());
    }
    let raw_title = info.title.as_deref().unwrap_or("Media");
    let title = safe_label(raw_title, "Media");
    let platform = safe_label(
        info.extractor_key.as_deref().unwrap_or("Public media"),
        "Public media",
    );
    Ok(MediaInfo {
        title,
        platform,
        duration_seconds: info
            .duration
            .filter(|value| value.is_finite() && *value > 0.0),
        resolutions: resolutions.into_iter().rev().collect(),
        codecs: codecs.into_iter().collect(),
        estimated_bytes: info
            .filesize
            .or(info.filesize_approx)
            .filter(|size| *size > 0),
        formats,
        thumbnail: None,
    })
}

fn safe_label(raw: &str, fallback: &str) -> String {
    if raw.contains("://") {
        return fallback.to_owned();
    }
    let text: String = raw
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(140)
        .collect();
    if text.trim().is_empty() {
        fallback.to_owned()
    } else {
        text.trim().to_owned()
    }
}

struct ProcessResult {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

enum StreamChunk {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
}

fn read_pipe(
    mut pipe: impl Read + Send + 'static,
    sender: mpsc::SyncSender<StreamChunk>,
    stderr: bool,
) {
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let bytes = buffer[..n].to_vec();
                    let chunk = if stderr {
                        StreamChunk::Stderr(bytes)
                    } else {
                        StreamChunk::Stdout(bytes)
                    };
                    if sender.send(chunk).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

fn run(
    command: &mut Command,
    url: Option<&str>,
    timeout: Duration,
    cancelled: &AtomicBool,
    staging: Option<&Path>,
    report: Option<&dyn Fn(Progress)>,
) -> Result<ProcessResult, String> {
    check_cancelled(cancelled)?;
    let stdin = if url.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let child = command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Could not start the media engine")?;
    let mut process = Process::new(child)?;
    let (tx, rx) = mpsc::sync_channel(12);
    let stdout = process
        .child
        .stdout
        .take()
        .ok_or("Missing media output stream")?;
    let stderr = process
        .child
        .stderr
        .take()
        .ok_or("Missing media message stream")?;
    read_pipe(stdout, tx.clone(), false);
    read_pipe(stderr, tx, true);
    if let Some(url) = url {
        let mut stdin = process
            .child
            .stdin
            .take()
            .ok_or("Missing media URL stream")?;
        stdin
            .write_all(url.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .map_err(|_| "Could not supply the URL to the downloader")?;
    }
    let started = Instant::now();
    let mut checked = Instant::now();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut progress = ProgressParser::default();
    loop {
        check_cancelled(cancelled)?;
        if started.elapsed() > timeout {
            return Err("The media operation reached its time limit".into());
        }
        if let Some(staging) = staging
            && checked.elapsed() >= Duration::from_secs(2)
        {
            check_staging(staging)?;
            checked = Instant::now();
        }
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(StreamChunk::Stderr(bytes)) => {
                if stderr.len() < 8192 {
                    stderr.extend_from_slice(&bytes[..bytes.len().min(8192 - stderr.len())]);
                }
            }
            Ok(StreamChunk::Stdout(bytes)) => {
                if let Some(report) = report {
                    progress.feed(&bytes, report)?;
                } else {
                    if stdout.len() + bytes.len() > MAX_METADATA {
                        return Err("Media details exceed the supported size limit".into());
                    }
                    stdout.extend_from_slice(&bytes);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(status) = process
                    .child
                    .try_wait()
                    .map_err(|_| "Could not read the media engine result")?
                {
                    return Ok(ProcessResult {
                        status,
                        stdout,
                        stderr,
                    });
                }
                thread::sleep(Duration::from_millis(80));
            }
        }
    }
}

#[derive(Default)]
struct ProgressParser {
    line: Vec<u8>,
    maybe_multiple: bool,
}

impl ProgressParser {
    fn feed(&mut self, bytes: &[u8], report: &dyn Fn(Progress)) -> Result<(), String> {
        for &byte in bytes {
            if byte != b'\n' {
                if self.line.len() >= 16_384 {
                    return Err("The media progress message exceeded its size limit".into());
                }
                self.line.push(byte);
                continue;
            }
            if let Ok(line) = std::str::from_utf8(&self.line) {
                let line = line.trim();
                if let Some(formats) = line.strip_prefix("CL_START:") {
                    self.maybe_multiple = serde_json::from_str::<Vec<String>>(formats)
                        .is_ok_and(|formats| formats.len() > 1);
                } else if let Some(fields) = line.strip_prefix("CL_PROGRESS:") {
                    let mut numbers = fields.split(':').map(|value| {
                        value
                            .parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite() && *value >= 0.0)
                    });
                    let downloaded = numbers.next().flatten();
                    let total = numbers.next().flatten();
                    let estimate = numbers.next().flatten();
                    let speed = numbers.next().flatten();
                    let eta = numbers.next().flatten();
                    let fraction = if self.maybe_multiple {
                        None
                    } else {
                        downloaded
                            .zip(total.or(estimate).filter(|total| *total > 0.0))
                            .map(|(downloaded, total)| (downloaded / total).clamp(0.0, 0.99))
                    };
                    report(Progress {
                        fraction,
                        bytes_per_second: speed,
                        eta_seconds: if self.maybe_multiple { None } else { eta },
                        converting: false,
                    });
                } else if line == "CL_CONVERT" {
                    report(Progress {
                        converting: true,
                        ..Progress::default()
                    });
                }
            }
            self.line.clear();
        }
        Ok(())
    }
}

fn ensure_success(output: &ProcessResult) -> Result<(), String> {
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    let message = if stderr.contains("geographic")
        || stderr.contains("not available in your country")
        || stderr.contains("geo restricted")
    {
        "This media is restricted in your region"
    } else if [
        "sign in",
        "login",
        "log in",
        "authentication",
        "private video",
        "cookies",
        "not a bot",
    ]
    .iter()
    .any(|text| stderr.contains(text))
    {
        "This media requires authentication or platform verification"
    } else if stderr.contains("unsupported url") || stderr.contains("no suitable extractor") {
        "This media address is unsupported by the installed download engine"
    } else if stderr.contains("requested format is not available")
        || stderr.contains("no video formats")
    {
        "The selected output is unavailable from this media source"
    } else if stderr.contains("proxy") || stderr.contains("tunnel connection failed") {
        "The media connection was unavailable or rejected by the public network filter"
    } else if stderr.contains("timed out")
        || stderr.contains("name resolution")
        || stderr.contains("network is unreachable")
    {
        "The media service could not be reached"
    } else {
        "The downloader could not access or process this media"
    };
    Err(message.into())
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        Err("Download cancelled".into())
    } else {
        Ok(())
    }
}

fn require_space(directory: &Path) -> Result<(), String> {
    if fs2::available_space(directory).map_err(|_| "Could not check the output drive")? < RESERVE {
        return Err("The output drive has less than 64 MiB available".into());
    }
    Ok(())
}

fn check_staging(directory: &Path) -> Result<(), String> {
    require_space(directory)?;
    let mut bytes = 0u64;
    for entry in fs::read_dir(directory).map_err(|_| "Could not inspect the temporary download")? {
        let meta = entry
            .and_then(|entry| entry.metadata())
            .map_err(|_| "Could not inspect the temporary download")?;
        bytes = bytes.saturating_add(meta.len());
    }
    if bytes > MAX_DOWNLOAD.saturating_mul(2) {
        return Err("Temporary media exceeded the download size limit".into());
    }
    Ok(())
}

fn copy_completed(source: &Path, destination: &Path, cancelled: &AtomicBool) -> Result<(), String> {
    let mut source = File::open(source).map_err(|_| "Could not read the downloaded media file")?;
    let mut target =
        File::create(destination).map_err(|_| "Could not write the output media file")?;
    let mut buffer = [0; 65_536];
    loop {
        check_cancelled(cancelled)?;
        let count = source
            .read(&mut buffer)
            .map_err(|_| "Could not read the downloaded media file")?;
        if count == 0 {
            break;
        }
        target
            .write_all(&buffer[..count])
            .map_err(|_| "Could not write the output media file")?;
    }
    target
        .flush()
        .map_err(|_| "Could not save the output media file".to_owned())
}

fn hide(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

struct Process {
    child: Child,
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
}

impl Process {
    fn new(mut child: Child) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            };
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let successful = !job.is_null()
                && unsafe {
                    SetInformationJobObject(
                        job,
                        JobObjectExtendedLimitInformation,
                        (&raw const limits).cast(),
                        std::mem::size_of_val(&limits) as u32,
                    ) != 0
                        && AssignProcessToJobObject(job, child.as_raw_handle()) != 0
                };
            if !successful {
                if !job.is_null() {
                    unsafe { CloseHandle(job) };
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err("Could not place the media engine in a managed process group".into());
            }
            Ok(Self { child, job })
        }
        #[cfg(not(windows))]
        Ok(Self { child })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job)
        };
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_masks_sensitive_metadata_and_only_lists_usable_streams() {
        let fixture = br#"{"title":"Lake view?token=secret","extractor_key":"Vimeo","duration":54.5,"filesize_approx":1234,
            "thumbnail":"https://example.com/image?key=secret", "formats":[
              {"ext":"mp4","vcodec":"avc1","acodec":"mp4a","protocol":"https","height":720},
              {"ext":"webm","vcodec":"vp9","acodec":"opus","protocol":"m3u8_native","height":1080},
              {"ext":"mp4","vcodec":"avc1","acodec":"mp4a","protocol":"https","height":2160,"has_drm":true},
              {"ext":"mp4","vcodec":"avc1","acodec":"mp4a","protocol":"ftp","height":1440}] }"#;
        let analysis = parse_info(fixture).unwrap();
        assert_eq!(analysis.title, "Lake view");
        assert_eq!(analysis.resolutions, [1080, 720]);
        assert_eq!(analysis.estimated_bytes, Some(1234));
        assert!(analysis.formats.contains(&"mp4".into()));
        assert!(analysis.formats.contains(&"mp3".into()));
        assert!(!serde_json::to_string(&analysis).unwrap().contains("secret"));
        assert!(parse_info(br#"{"_type":"playlist","entries":[{}]}"#).is_err());
    }

    #[test]
    fn progress_preserves_unknown_and_measured_values() {
        let mut parser = ProgressParser::default();
        let observed = std::cell::RefCell::new(Vec::new());
        let report = |progress| observed.borrow_mut().push(progress);
        parser
            .feed(
                b"CL_START:NA\nCL_PROGRESS:12:30:NA:2.5:7\nCL_PROGRESS:14:",
                &report,
            )
            .unwrap();
        parser
            .feed(
                b"NA:NA:1:NA\nCL_START:[\"1\",\"2\"]\nCL_PROGRESS:15:30:NA:2:8\nCL_CONVERT\n",
                &report,
            )
            .unwrap();
        let observed = observed.into_inner();
        assert_eq!(observed[0].fraction, Some(0.4));
        assert_eq!(observed[0].bytes_per_second, Some(2.5));
        assert_eq!(observed[0].eta_seconds, Some(7.0));
        assert!(observed[1].fraction.is_none());
        assert!(observed[2].fraction.is_none());
        assert!(observed[3].converting);
    }

    #[test]
    fn output_flags_are_selected_from_a_fixed_contract() {
        let mut command = Command::new("runtime");
        configure_output(
            &mut command,
            &DownloadOptions {
                format: "mp3".into(),
                max_height: None,
                mp3_bitrate: Some(256),
            },
        )
        .unwrap();
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>();
        assert!(args.contains(&"256K".into()));
        assert!(
            configure_output(
                &mut command,
                &DownloadOptions {
                    format: "--exec".into(),
                    max_height: None,
                    mp3_bitrate: None
                }
            )
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn cancellation_ends_running_media_helper() {
        let system = std::env::var_os("SystemRoot").expect("Windows system directory");
        let shell = PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let mut command = Command::new(shell);
        hide(&mut command);
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 15",
        ]);
        let cancelled = AtomicBool::new(false);
        let time = Instant::now();
        thread::scope(|worker| {
            worker.spawn(|| {
                thread::sleep(Duration::from_millis(250));
                cancelled.store(true, Ordering::Release);
            });
            let error = run(
                &mut command,
                None,
                Duration::from_secs(5),
                &cancelled,
                None,
                None,
            )
            .err()
            .expect("running helper was cancelled");
            assert_eq!(error, "Download cancelled");
        });
        assert!(time.elapsed() < Duration::from_secs(4));
    }

    #[test]
    #[ignore = "Runs against explicitly authorized public demonstration media"]
    fn public_downloads_are_verified_and_usable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let temporary = tempfile::tempdir().unwrap();
        let downloader = Downloader::discover(Some(root), temporary.path());
        let status = downloader.status();
        assert!(status.available, "{:?}", status.error);
        if let Ok(url) = std::env::var("CONVERTERLAB_ANALYZE_URL") {
            let details = downloader.analyze(&url).expect("requested media analysis");
            eprintln!(
                "Requested URL analyzed via {}. Formats: {:?}",
                details.platform, details.formats
            );
            assert!(!details.formats.is_empty());
        }
        let media = [
            (
                "CONVERTERLAB_PUBLIC_VIDEO",
                "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4",
                "mp4",
            ),
            (
                "CONVERTERLAB_PUBLIC_AUDIO",
                "https://interactive-examples.mdn.mozilla.net/media/cc0-audio/t-rex-roar.mp3",
                "mp3",
            ),
        ];
        for (variable, default_url, format) in media {
            let url = std::env::var(variable).unwrap_or_else(|_| default_url.to_owned());
            let analysis = downloader
                .analyze(&url)
                .unwrap_or_else(|error| panic!("{format} analysis: {error}"));
            assert!(
                analysis.formats.iter().any(|candidate| candidate == format),
                "{format} unavailable from {}",
                analysis.platform
            );
            let target = temporary.path().join(format!("validated.{format}"));
            let cancelled = AtomicBool::new(false);
            downloader
                .download(
                    &url,
                    &DownloadOptions {
                        format: format.to_owned(),
                        max_height: None,
                        mp3_bitrate: Some(128),
                    },
                    &target,
                    &cancelled,
                    &|_| {},
                )
                .unwrap_or_else(|error| panic!("{format} download: {error}"));
            let bytes = target.metadata().unwrap().len();
            let bitrate = downloader
                .engine()
                .unwrap()
                .verify(&target, format, &cancelled)
                .unwrap();
            if format == "mp3" {
                assert_eq!(bitrate, Some(128_000));
            }
            assert!(bytes > 1024);
            eprintln!(
                "{format} downloaded via {} and verified by FFprobe ({bytes} bytes)",
                analysis.platform
            );
        }
    }
}
