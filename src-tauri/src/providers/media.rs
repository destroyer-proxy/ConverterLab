use super::{Capability, Context, Setting};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{atomic::AtomicBool, mpsc::sync_channel},
    thread,
    time::{Duration, Instant},
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PROBE_OUTPUT: usize = 256 * 1024;
const MAX_ERROR_OUTPUT: usize = 8 * 1024;
const LOCAL_FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,flv,mpeg,mpegvideo,m4v,gif,mp3,wav,flac,aac,ogg,aiff";

#[derive(Clone)]
pub struct Media {
    engine: Option<Engine>,
}

#[derive(Clone)]
struct Engine {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    encoders: BTreeSet<String>,
    decoders: BTreeSet<String>,
    muxers: BTreeSet<String>,
    demuxers: BTreeSet<String>,
    filters: BTreeSet<String>,
}

struct InputFormat {
    name: &'static str,
    demuxers: &'static [&'static str],
    video: bool,
}

impl InputFormat {
    const fn new(name: &'static str, demuxers: &'static [&'static str], video: bool) -> Self {
        Self {
            name,
            demuxers,
            video,
        }
    }
}

const MOV_DEMUXER: &[&str] = &["mov"];
const MATROSKA_DEMUXER: &[&str] = &["matroska"];
const MPEG_DEMUXERS: &[&str] = &["mpeg", "mpegvideo"];
const INPUTS: &[InputFormat] = &[
    InputFormat::new("mp4", MOV_DEMUXER, true),
    InputFormat::new("mkv", MATROSKA_DEMUXER, true),
    InputFormat::new("avi", &["avi"], true),
    InputFormat::new("mov", MOV_DEMUXER, true),
    InputFormat::new("webm", MATROSKA_DEMUXER, true),
    InputFormat::new("wmv", &["asf"], true),
    InputFormat::new("flv", &["flv"], true),
    InputFormat::new("mpeg", MPEG_DEMUXERS, true),
    InputFormat::new("mpg", MPEG_DEMUXERS, true),
    InputFormat::new("m4v", &["mov", "m4v"], true),
    InputFormat::new("mp3", &["mp3"], false),
    InputFormat::new("wav", &["wav"], false),
    InputFormat::new("flac", &["flac"], false),
    InputFormat::new("aac", &["aac"], false),
    InputFormat::new("ogg", &["ogg"], false),
    InputFormat::new("m4a", MOV_DEMUXER, false),
    InputFormat::new("opus", &["ogg"], false),
    InputFormat::new("aiff", &["aiff"], false),
    InputFormat::new("aif", &["aiff"], false),
];

struct OutputFormat {
    name: &'static str,
    muxer: &'static str,
    video: &'static [&'static str],
    audio: &'static str,
    lossy_audio: bool,
    video_copy: &'static [&'static str],
    audio_copy: &'static [&'static str],
}

impl OutputFormat {
    const fn audio(
        name: &'static str,
        muxer: &'static str,
        encoder: &'static str,
        lossy: bool,
    ) -> Self {
        Self {
            name,
            muxer,
            video: &[],
            audio: encoder,
            lossy_audio: lossy,
            video_copy: &[],
            audio_copy: &[],
        }
    }

    const fn video(
        name: &'static str,
        muxer: &'static str,
        encoders: &'static [&'static str],
        audio: &'static str,
        video_copy: &'static [&'static str],
        audio_copy: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            muxer,
            video: encoders,
            audio,
            lossy_audio: true,
            video_copy,
            audio_copy,
        }
    }
}

const MP4_ENCODERS: &[&str] = &["libopenh264", "mpeg4"];
const MP4_VIDEO_COPY: &[&str] = &["h264", "hevc", "mpeg4", "av1"];
const WEB_VIDEO_COPY: &[&str] = &["vp8", "vp9", "av1"];
const WEB_AUDIO_COPY: &[&str] = &["opus", "vorbis"];
const OUTPUTS: &[OutputFormat] = &[
    OutputFormat::video(
        "mp4",
        "mp4",
        MP4_ENCODERS,
        "aac",
        MP4_VIDEO_COPY,
        &["aac", "mp3", "alac"],
    ),
    OutputFormat::video(
        "m4v",
        "mp4",
        MP4_ENCODERS,
        "aac",
        MP4_VIDEO_COPY,
        &["aac", "mp3", "alac"],
    ),
    OutputFormat::video(
        "mkv",
        "matroska",
        &["libopenh264", "mpeg4", "libvpx-vp9"],
        "aac",
        &[
            "h264",
            "hevc",
            "mpeg4",
            "av1",
            "vp8",
            "vp9",
            "mpeg2video",
            "ffv1",
        ],
        &["aac", "mp3", "opus", "vorbis", "flac", "ac3", "pcm_s16le"],
    ),
    OutputFormat::video(
        "avi",
        "avi",
        &["mpeg4", "mpeg2video"],
        "pcm_s16le",
        &["mpeg4", "mpeg2video"],
        &["pcm_s16le", "mp3"],
    ),
    OutputFormat::video(
        "mov",
        "mov",
        MP4_ENCODERS,
        "aac",
        MP4_VIDEO_COPY,
        &["aac", "alac", "pcm_s16le", "pcm_s16be"],
    ),
    OutputFormat::video(
        "webm",
        "webm",
        &["libvpx-vp9", "libvpx"],
        "libopus",
        WEB_VIDEO_COPY,
        WEB_AUDIO_COPY,
    ),
    OutputFormat::video("wmv", "asf", &["wmv2"], "wmav2", &["wmv2"], &["wmav2"]),
    OutputFormat::video("flv", "flv", &["flv"], "aac", &["flv1"], &["aac", "mp3"]),
    OutputFormat::video(
        "mpeg",
        "vob",
        &["mpeg2video"],
        "mp2",
        &["mpeg2video"],
        &["mp2", "ac3"],
    ),
    OutputFormat::video("gif", "gif", &["gif"], "", &[], &[]),
    OutputFormat::audio("mp3", "mp3", "libmp3lame", true),
    OutputFormat::audio("wav", "wav", "pcm_s24le", false),
    OutputFormat::audio("flac", "flac", "flac", false),
    OutputFormat::audio("aac", "adts", "aac", true),
    OutputFormat::audio("ogg", "ogg", "libvorbis", true),
    OutputFormat::audio("m4a", "ipod", "aac", true),
    OutputFormat::audio("opus", "opus", "libopus", true),
    OutputFormat::audio("aiff", "aiff", "pcm_s24be", false),
];

#[derive(Deserialize)]
struct Inspection {
    streams: Vec<Stream>,
    format: ProbedFormat,
}

#[derive(Deserialize)]
struct ProbedFormat {
    format_name: String,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Stream {
    index: u32,
    codec_type: String,
    #[serde(default)]
    codec_name: String,
    #[serde(default)]
    disposition: Disposition,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
}

#[derive(Default, Deserialize)]
struct Disposition {
    #[serde(default)]
    attached_pic: u8,
}

impl Inspection {
    fn video(&self) -> Option<&Stream> {
        self.streams
            .iter()
            .find(|stream| stream.codec_type == "video" && stream.disposition.attached_pic == 0)
    }

    fn audio(&self) -> Option<&Stream> {
        self.streams
            .iter()
            .find(|stream| stream.codec_type == "audio")
    }

    fn duration(&self) -> Option<f64> {
        self.format
            .duration
            .as_deref()?
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s > 0.0)
    }
}

impl Media {
    pub fn discover(resource_dir: Option<&Path>) -> Self {
        let mut paths = Vec::new();
        if let Some(resource_dir) = resource_dir {
            paths.push(resource_dir.join("media-runtime"));
        }
        if let Ok(executable) = std::env::current_exe()
            && let Some(parent) = executable.parent()
        {
            paths.push(parent.join("media-runtime"));
        }
        #[cfg(any(debug_assertions, test))]
        paths.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("media-runtime"));
        let engine = paths.into_iter().find_map(Engine::open);
        Self { engine }
    }

    pub fn available(&self) -> bool {
        self.engine.is_some()
    }

    pub fn capabilities(&self) -> Vec<Capability> {
        self.engine
            .as_ref()
            .map_or_else(Vec::new, Engine::capabilities)
    }

    pub fn detect_with_audio(&self, path: &Path) -> Option<(&'static str, bool)> {
        let input = find_input(path.extension()?.to_str()?)?;
        let engine = self.engine.as_ref()?;
        let inspected = engine.inspect(path, None).ok()?;
        engine.validate_input(input, &inspected).ok()?;
        let has_audio = inspected
            .audio()
            .is_some_and(|stream| engine.require_decoder(stream).is_ok());
        Some((input.name, has_audio))
    }

    pub fn convert(&self, ctx: &Context<'_>) -> Result<(), String> {
        self.engine
            .as_ref()
            .ok_or_else(|| "The local FFmpeg and FFprobe runtime is unavailable.".to_owned())?
            .convert(ctx)
    }
}

impl Engine {
    fn open(path: PathBuf) -> Option<Self> {
        let ffmpeg = path.join(executable_name("ffmpeg"));
        let ffprobe = path.join(executable_name("ffprobe"));
        if !ffmpeg.is_file() || !ffprobe.is_file() {
            return None;
        }
        capture(&ffprobe, &["-version".into()], None, "FFprobe").ok()?;
        let encoders = list_components(&ffmpeg, "-encoders", None, true)?;
        let decoders = list_components(&ffmpeg, "-decoders", None, true)?;
        let muxers = list_components(&ffmpeg, "-muxers", Some('E'), false)?;
        let demuxers = list_components(&ffmpeg, "-demuxers", Some('D'), false)?;
        let filters = list_components(&ffmpeg, "-filters", None, false)?;
        Some(Self {
            ffmpeg,
            ffprobe,
            encoders,
            decoders,
            muxers,
            demuxers,
            filters,
        })
    }

    fn capabilities(&self) -> Vec<Capability> {
        OUTPUTS.iter().filter_map(|output| {
            if !self.can_encode(output) { return None; }
            let is_video = !output.video.is_empty();
            let inputs: Vec<_> = INPUTS.iter().filter(|input| {
                (!is_video || input.video)
                    && input.demuxers.iter().any(|name| self.demuxers.contains(*name))
            }).map(|input| input.name).collect();

            let mut settings = Vec::new();
            if is_video {
                settings.extend([
                    Setting::select("preset", "Preset", &["original", "high", "balanced", "small", "custom"], "balanced"),
                    Setting::number("width", "Width (px)", 2, 4096, None),
                    Setting::number("height", "Height (px)", 2, 4096, None),
                ]);
                if output.name == "mpeg" {
                    settings.push(Setting::select("mpegFps", "Frame rate (FPS)", &["original", "25", "24", "30", "50", "60"], "original"));
                } else {
                    settings.push(Setting::number("fps", "Frame rate (FPS)", 1, 120, None));
                }
            }
            if is_video && output.name != "gif" {
                let codecs = self.codecs(output);
                if codecs.len() > 1 {
                    settings.push(Setting::select("codec", "Video codec", &codecs, codecs[0]));
                }
                settings.extend([
                    Setting::number("quality", "Video quality", 1, 100, None),
                    Setting::number("videoBitrate", "Video bitrate (kb/s)", 100, 100_000, None),
                    Setting::toggle("mute", "Remove audio", false),
                ]);
            }
            if !is_video {
                if output.name == "ogg" {
                    settings.push(Setting::number("audioQuality", "Vorbis quality", 0, 10, None));
                } else if output.lossy_audio {
                    let (min, max) = audio_bitrate_range(output.name);
                    settings.push(Setting::number("audioBitrate", "Audio bitrate (kb/s)", min as i32, max as i32, None));
                }
                let rates = if output.name == "opus" { &["original", "8000", "12000", "16000", "24000", "48000"][..] }
                else if output.name == "mp3" { &["original", "16000", "22050", "24000", "32000", "44100", "48000"][..] }
                else { &["original", "16000", "22050", "24000", "32000", "44100", "48000", "88200", "96000"][..] };
                settings.push(Setting::select("sampleRate", "Sample rate (Hz)", rates, "original"));
                settings.push(Setting::select("channels", "Channels", &["original", "mono", "stereo"], "original"));
            }
            if !matches!(output.name, "gif" | "aac") {
                settings.push(Setting::toggle("preserveMetadata", "Preserve supported metadata", false));
            }
            let note = match output.name {
                "gif" => "Animated GIF with palette optimization. Audio is omitted.",
                "wav" | "flac" | "aiff" => "Lossless encoding cannot recover detail lost in the source. Video inputs must contain an audio track.",
                _ if !is_video => "Video inputs must contain an audio track. The first audio track is used.",
                _ => "Uses the first video and audio tracks. Original quality copies compatible streams when no video adjustments are requested.",
            };
            Some(Capability::new(if is_video { "video" } else { "audio" }, &inputs, output.name, settings, note))
        }).collect()
    }

    fn codecs(&self, output: &OutputFormat) -> Vec<&'static str> {
        output
            .video
            .iter()
            .copied()
            .filter(|name| self.encoders.contains(*name))
            .collect()
    }

    fn can_encode(&self, output: &OutputFormat) -> bool {
        self.muxers.contains(output.muxer)
            && (output.audio.is_empty() || self.encoders.contains(output.audio))
            && (output.video.is_empty() || !self.codecs(output).is_empty())
            && (output.video.is_empty() || self.filters.contains("scale"))
            && (output.name != "gif"
                || ["palettegen", "paletteuse", "split"]
                    .iter()
                    .all(|name| self.filters.contains(*name)))
    }

    fn inspect(&self, path: &Path, cancelled: Option<&AtomicBool>) -> Result<Inspection, String> {
        let source = local_file(path)?;
        let mut args = os_args(&["-hide_banner", "-v", "error"]);
        add_probe_limits(&mut args);
        args.extend(os_args(&["-show_entries", "format=format_name,duration:stream=index,codec_name,codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic", "-of", "json", "-i"]));
        args.push(source.into_os_string());
        let bytes = capture(&self.ffprobe, &args, cancelled, "FFprobe")?;
        serde_json::from_slice(&bytes)
            .map_err(|_| "FFprobe could not read the media properties.".to_owned())
    }

    fn validate_input(&self, format: &InputFormat, info: &Inspection) -> Result<(), String> {
        if !info
            .format
            .format_name
            .split(',')
            .any(|name| format.demuxers.contains(&name))
        {
            return Err("The media content does not match the selected input format.".to_owned());
        }
        let stream = if format.video {
            info.video()
        } else {
            info.audio()
        }
        .ok_or_else(|| "The expected video or audio stream is missing.".to_owned())?;
        self.require_decoder(stream)
    }

    fn require_decoder(&self, stream: &Stream) -> Result<(), String> {
        let recognized = self.decoders.contains(&stream.codec_name)
            || match stream.codec_name.as_str() {
                "av1" => self.decoders.contains("libdav1d"),
                "flv1" => self.decoders.contains("flv"),
                "vp8" => self.decoders.contains("libvpx"),
                "vp9" => self.decoders.contains("libvpx-vp9"),
                "mp3" => self.decoders.contains("mp3float"),
                _ => false,
            };
        if recognized {
            Ok(())
        } else {
            Err(format!(
                "The local FFmpeg build cannot decode {}.",
                stream.codec_name
            ))
        }
    }

    fn convert(&self, ctx: &Context<'_>) -> Result<(), String> {
        ctx.check_cancelled()?;
        let output = OUTPUTS
            .iter()
            .find(|target| target.name == ctx.output && self.can_encode(target))
            .ok_or_else(|| {
                "This output format is unavailable in the local FFmpeg build.".to_owned()
            })?;
        let input =
            find_input(ctx.input).ok_or_else(|| "Unsupported media input format.".to_owned())?;
        let source = local_file(ctx.source)?;
        let info = self.inspect(&source, Some(ctx.cancelled))?;
        self.validate_input(input, &info)?;
        let mut args = os_args(&[
            "-hide_banner",
            "-loglevel",
            "error",
            "-xerror",
            "-nostdin",
            "-nostats",
            "-y",
            "-progress",
            "pipe:1",
            "-filter_threads",
            "2",
            "-filter_complex_threads",
            "2",
        ]);
        add_probe_limits(&mut args);
        args.extend(os_args(&["-threads", "2", "-i"]));
        args.push(source.into_os_string());
        if output.video.is_empty() {
            let stream = info
                .audio()
                .ok_or_else(|| "The selected file has no audio track to convert.".to_owned())?;
            self.require_decoder(stream)?;
            args.extend(os_args(&[
                "-map",
                &format!("0:{}", stream.index),
                "-vn",
                "-c:a",
                output.audio,
            ]));
            add_audio_options(ctx, output, &mut args)?;
        } else {
            self.add_video_options(ctx, &info, output, &mut args)?;
        }
        if !ctx.flag("preserveMetadata") || matches!(output.name, "gif" | "aac") {
            args.extend(os_args(&[
                "-map_metadata",
                "-1",
                "-map_metadata:s",
                "-1",
                "-map_chapters",
                "-1",
            ]));
        }
        if matches!(output.name, "mp4" | "m4v" | "mov" | "m4a") {
            args.extend(os_args(&["-movflags", "+faststart"]));
        }
        args.extend(os_args(&["-threads", "2", "-f", output.muxer]));
        args.push(local_file(ctx.destination)?.into_os_string());
        let duration = info.duration();
        let (progress_tx, progress_rx) = sync_channel(1);
        let (status, errors, ()) = run_child(
            &self.ffmpeg,
            &args,
            Some(ctx.cancelled),
            None,
            move |stdout| {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                while reader.read_line(&mut line)? > 0 {
                    if let Some((current, duration)) = line
                        .trim_end()
                        .strip_prefix("out_time_us=")
                        .and_then(|text| text.parse::<f64>().ok())
                        .zip(duration)
                    {
                        let _ = progress_tx
                            .try_send((current / 1_000_000.0 / duration).clamp(0.0, 0.99));
                    }
                    line.clear();
                }
                Ok(())
            },
            || {
                if let Ok(fraction) = progress_rx.try_recv() {
                    ctx.progress(fraction);
                }
            },
        )?;
        ensure_success(status, &errors, "FFmpeg")?;
        let verified = self.inspect(ctx.destination, Some(ctx.cancelled))?;
        let expected_stream = if output.video.is_empty() {
            verified.audio()
        } else {
            verified.video()
        };
        if expected_stream.is_none() {
            return Err("FFprobe could not verify the converted media stream.".to_owned());
        }
        Ok(())
    }

    fn add_video_options(
        &self,
        ctx: &Context<'_>,
        inspected: &Inspection,
        output: &OutputFormat,
        args: &mut Vec<OsString>,
    ) -> Result<(), String> {
        let video = inspected
            .video()
            .ok_or_else(|| "The selected file has no video track.".to_owned())?;
        let preset = ctx.choice("preset").unwrap_or("balanced");
        let width = bounded_number(ctx, "width", 2, 4096)?;
        let height = bounded_number(ctx, "height", 2, 4096)?;
        let fps = if output.name == "mpeg" {
            ctx.choice("mpegFps").and_then(|value| value.parse().ok())
        } else {
            bounded_number(ctx, "fps", 1, 120)?
        };
        let quality = bounded_number(ctx, "quality", 1, 100)?;
        let bitrate = bounded_number(ctx, "videoBitrate", 100, 100_000)?;
        if output.name == "gif" {
            let fps = fps.unwrap_or(match preset {
                "high" => 20,
                "small" => 8,
                _ => 12,
            });
            let scale = scale_filter(
                width.or(if height.is_none() { Some(640) } else { None }),
                height,
            );
            let filter = format!(
                "[0:{}]fps={fps},{scale}:flags=lanczos,split[v1][v2];[v1]palettegen[p];[v2][p]paletteuse[out]",
                video.index
            );
            args.extend(os_args(&[
                "-filter_complex",
                &filter,
                "-map",
                "[out]",
                "-an",
                "-loop",
                "0",
            ]));
            return Ok(());
        }

        let codec_choices = self.codecs(output);
        let selected_codec = ctx.choice("codec").unwrap_or(codec_choices[0]);
        if !codec_choices.contains(&selected_codec) {
            return Err(
                "The selected video codec is unavailable for this output format.".to_owned(),
            );
        }
        args.extend(os_args(&["-map", &format!("0:{}", video.index)]));
        let copy_video = preset == "original"
            && width.is_none()
            && height.is_none()
            && fps.is_none()
            && bitrate.is_none()
            && quality.is_none()
            && ctx
                .choice("codec")
                .is_none_or(|codec| codec == codec_choices[0])
            && output.video_copy.contains(&video.codec_name.as_str());
        if copy_video {
            args.extend(os_args(&["-c:v", "copy"]));
        } else {
            args.extend(os_args(&[
                "-c:v",
                selected_codec,
                "-pix_fmt",
                "yuv420p",
                "-vf",
                &scale_filter(width, height),
            ]));
            let fps = if output.name == "mpeg" {
                Some(fps.unwrap_or(25))
            } else {
                fps
            };
            if let Some(value) = fps {
                args.extend(os_args(&["-r", &value.to_string()]));
            }
            let quality = quality.unwrap_or(match preset {
                "high" | "original" => 88,
                "small" => 38,
                _ => 66,
            });
            if let Some(bitrate) = bitrate {
                args.extend(os_args(&["-b:v", &format!("{bitrate}k")]));
            } else if selected_codec == "libopenh264" {
                let estimated = h264_bitrate(video, width, height, fps, quality);
                args.extend(os_args(&["-b:v", &format!("{estimated}k")]));
            } else if selected_codec == "libvpx-vp9" {
                let crf = 55 - quality * 43 / 100;
                args.extend(os_args(&[
                    "-crf",
                    &crf.to_string(),
                    "-b:v",
                    "0",
                    "-deadline",
                    "good",
                    "-cpu-used",
                    "4",
                ]));
            } else if selected_codec == "libvpx" {
                let crf = 55 - quality * 43 / 100;
                let estimated = h264_bitrate(video, width, height, fps, quality);
                args.extend(os_args(&[
                    "-crf",
                    &crf.to_string(),
                    "-b:v",
                    &format!("{estimated}k"),
                    "-deadline",
                    "good",
                    "-cpu-used",
                    "4",
                ]));
            } else {
                let quantizer = 23 - quality * 21 / 100;
                args.extend(os_args(&["-q:v", &quantizer.to_string()]));
            }
        }
        if let Some(audio) = inspected.audio().filter(|_| !ctx.flag("mute")) {
            args.extend(os_args(&["-map", &format!("0:{}", audio.index)]));
            if preset == "original" && output.audio_copy.contains(&audio.codec_name.as_str()) {
                args.extend(os_args(&["-c:a", "copy"]));
            } else {
                self.require_decoder(audio)?;
                args.extend(os_args(&["-c:a", output.audio]));
                if output.audio != "pcm_s16le" {
                    let bitrate = match preset {
                        "high" | "original" => "192k",
                        "small" => "96k",
                        _ => "128k",
                    };
                    args.extend(os_args(&["-b:a", bitrate]));
                }
                if matches!(output.name, "wmv" | "mpeg" | "flv" | "webm") {
                    args.extend(os_args(&[
                        "-ac",
                        "2",
                        "-ar",
                        if output.name == "flv" || output.name == "wmv" {
                            "44100"
                        } else {
                            "48000"
                        },
                    ]));
                }
            }
        } else {
            args.push("-an".into());
        }
        Ok(())
    }
}

fn find_input(name: &str) -> Option<&'static InputFormat> {
    INPUTS
        .iter()
        .find(|format| format.name.eq_ignore_ascii_case(name))
}

fn add_probe_limits(args: &mut Vec<OsString>) {
    args.extend(os_args(&[
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        LOCAL_FORMATS,
        "-max_alloc",
        "268435456",
        "-probesize",
        "8388608",
        "-analyzeduration",
        "5000000",
    ]));
}

fn audio_bitrate_range(format: &str) -> (u32, u32) {
    match format {
        "mp3" => (32, 320),
        "opus" => (16, 256),
        _ => (32, 320),
    }
}

fn add_audio_options(
    ctx: &Context<'_>,
    output: &OutputFormat,
    args: &mut Vec<OsString>,
) -> Result<(), String> {
    if output.name == "ogg" {
        let quality = bounded_number(ctx, "audioQuality", 0, 10)?.unwrap_or(4);
        args.extend(os_args(&["-q:a", &quality.to_string()]));
    } else if output.lossy_audio {
        let (min, max) = audio_bitrate_range(output.name);
        let bitrate = bounded_number(ctx, "audioBitrate", min, max)?.unwrap_or(128);
        args.extend(os_args(&["-b:a", &format!("{bitrate}k")]));
    }
    let rate = ctx.choice("sampleRate").unwrap_or("original");
    if rate != "original" {
        if !matches!(
            rate,
            "8000"
                | "12000"
                | "16000"
                | "22050"
                | "24000"
                | "32000"
                | "44100"
                | "48000"
                | "88200"
                | "96000"
        ) {
            return Err("Unsupported sample rate.".to_owned());
        }
        args.extend(os_args(&["-ar", rate]));
    }
    let channels = match ctx.choice("channels").unwrap_or("original") {
        "original" => None,
        "mono" => Some("1"),
        "stereo" => Some("2"),
        _ => return Err("Unsupported channel layout.".to_owned()),
    };
    if let Some(channels) = channels {
        args.extend(os_args(&["-ac", channels]));
    }
    Ok(())
}

fn bounded_number(ctx: &Context<'_>, key: &str, min: u32, max: u32) -> Result<Option<u32>, String> {
    match ctx.number(key) {
        Some(value) if !(min..=max).contains(&value) => {
            Err(format!("{key} must be between {min} and {max}."))
        }
        value => Ok(value),
    }
}

fn scale_filter(width: Option<u32>, height: Option<u32>) -> String {
    match (width, height) {
        (Some(w), Some(h)) => {
            format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2")
        }
        (Some(w), None) => format!("scale={}:-2", w / 2 * 2),
        (None, Some(h)) => format!("scale=-2:{}", h / 2 * 2),
        (None, None) => "scale=ceil(iw/2)*2:ceil(ih/2)*2".to_owned(),
    }
}

fn h264_bitrate(
    video: &Stream,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<u32>,
    quality: u32,
) -> u32 {
    let source_width = f64::from(video.width.unwrap_or(1280).max(1));
    let source_height = f64::from(video.height.unwrap_or(720).max(1));
    let scale = match (width, height) {
        (Some(w), Some(h)) => (f64::from(w) / source_width).min(f64::from(h) / source_height),
        (Some(w), None) => f64::from(w) / source_width,
        (None, Some(h)) => f64::from(h) / source_height,
        (None, None) => 1.0,
    };
    let input_rate = video
        .avg_frame_rate
        .as_deref()
        .and_then(|rate| {
            let (n, d) = rate.split_once('/')?;
            let (n, d) = (n.parse::<f64>().ok()?, d.parse::<f64>().ok()?);
            (n > 0.0 && d > 0.0).then_some(n / d)
        })
        .unwrap_or(30.0)
        .clamp(1.0, 120.0);
    let fps = fps.map_or(input_rate, f64::from);
    let density = 0.022 + f64::from(quality) * 0.0018;
    (source_width * source_height * scale * scale * fps * density / 1000.0)
        .round()
        .clamp(100.0, 100_000.0) as u32
}

fn list_components(
    path: &Path,
    flag: &str,
    required: Option<char>,
    codec: bool,
) -> Option<BTreeSet<String>> {
    let bytes = capture(path, &os_args(&["-hide_banner", flag]), None, "FFmpeg").ok()?;
    let components = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let flags = words.next()?;
            let name = words.next()?;
            if name == "="
                || (codec && (flags.len() != 6 || !flags.starts_with(['V', 'A', 'S'])))
                || required.is_some_and(|ch| !flags.contains(ch))
            {
                return None;
            }
            Some(name.split(',').map(str::to_owned))
        })
        .flatten()
        .collect();
    Some(components)
}

fn executable_name(name: &str) -> OsString {
    format!("{name}{}", std::env::consts::EXE_SUFFIX).into()
}

fn local_file(path: &Path) -> Result<PathBuf, String> {
    let file = std::fs::canonicalize(path)
        .map_err(|e| format!("Cannot open the local media file: {e}"))?;
    if !file.is_file() {
        return Err("The input must be a regular media file.".to_owned());
    }
    Ok(file)
}

fn os_args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn capture(
    path: &Path,
    args: &[OsString],
    cancelled: Option<&AtomicBool>,
    name: &str,
) -> Result<Vec<u8>, String> {
    let (status, error, stdout) = run_child(
        path,
        args,
        cancelled,
        Some(PROBE_TIMEOUT),
        |stdout| read_bounded(stdout, MAX_PROBE_OUTPUT),
        || {},
    )?;
    ensure_success(status, &error, name)?;
    Ok(stdout)
}

fn ensure_success(status: ExitStatus, error: &[u8], name: &str) -> Result<(), String> {
    if status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(error);
    let detail = detail.trim();
    Err(if detail.is_empty() {
        format!("{name} failed with {status}.")
    } else {
        format!("{name}: {detail}")
    })
}

fn read_bounded(mut reader: impl Read, maximum: usize) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let len = reader.read(&mut chunk)?;
        if len == 0 {
            return Ok(result);
        }
        let keep = len.min(maximum.saturating_sub(result.len()));
        result.extend_from_slice(&chunk[..keep]);
    }
}

fn run_child<T: Send>(
    path: &Path,
    args: &[OsString],
    cancelled: Option<&AtomicBool>,
    limit: Option<Duration>,
    read_stdout: impl FnOnce(std::process::ChildStdout) -> io::Result<T> + Send,
    mut on_poll: impl FnMut(),
) -> Result<(ExitStatus, Vec<u8>, T), String> {
    use std::sync::atomic::Ordering::Relaxed;
    if cancelled.is_some_and(|flag| flag.load(Relaxed)) {
        return Err("Conversion cancelled.".to_owned());
    }
    let mut command = Command::new(path);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env_remove("FFREPORT");
    if let Some(parent) = path.parent() {
        command.current_dir(parent);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start the local media engine: {e}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let start = Instant::now();
    thread::scope(|scope| {
        let output = scope.spawn(move || read_stdout(stdout));
        let errors = scope.spawn(move || read_bounded(stderr, MAX_ERROR_OUTPUT));
        let status = loop {
            on_poll();
            let failure = if cancelled.is_some_and(|flag| flag.load(Relaxed)) {
                Some("Conversion cancelled.")
            } else if limit.is_some_and(|timeout| start.elapsed() >= timeout) {
                Some("The local media inspection timed out.")
            } else {
                None
            };
            if let Some(failure) = failure {
                let _ = child.kill();
                let _ = child.wait();
                break Err(failure.to_owned());
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(Duration::from_millis(35)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!(
                        "Could not wait for the local media engine: {error}"
                    ));
                }
            }
        }?;
        let errors = errors
            .join()
            .map_err(|_| "Failed to collect media diagnostics.")?
            .map_err(|e| e.to_string())?;
        let stdout = output
            .join()
            .map_err(|_| "Failed to collect media progress.")?
            .map_err(|e| e.to_string())?;
        Ok((status, errors, stdout))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, codecs::gif::GifDecoder};
    use serde_json::{Map, Value};
    use std::{fs, fs::File};

    fn runtime() -> Engine {
        Media::discover(None)
            .engine
            .expect("Run scripts/prepare-media.ps1 before running media tests.")
    }

    fn make_fixture(directory: &Path) -> PathBuf {
        let output = directory.join("örnek çığ.mp4");
        fs::write(&output, include_bytes!("../../tests/fixtures/media-av.mp4")).unwrap();
        output
    }

    #[test]
    fn advertised_video_and_audio_outputs_reopen_independently() {
        let engine = runtime();
        let directory = tempfile::tempdir().unwrap();
        let source = make_fixture(directory.path());
        let capabilities = engine.capabilities();
        assert_eq!(capabilities.len(), OUTPUTS.len());
        for capability in capabilities {
            assert!(capability.inputs.contains(&"mp4"));
            let output_file = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
            let context = Context {
                source: &source,
                destination: output_file.path(),
                input: "mp4",
                output: capability.output,
                options: &Map::new(),
                cancelled: &AtomicBool::new(false),
                report: &|_| {},
            };
            engine
                .convert(&context)
                .unwrap_or_else(|error| panic!("{}: {error}", capability.output));
            assert!(output_file.as_file().metadata().unwrap().len() > 0);
            let probed_name = directory
                .path()
                .join(format!("validated.{}", capability.output));
            fs::copy(output_file.path(), &probed_name).unwrap();
            if capability.output == "gif" {
                let decoder =
                    GifDecoder::new(BufReader::new(File::open(&probed_name).unwrap())).unwrap();
                let frames = decoder.into_frames().collect_frames().unwrap();
                assert!(frames.len() > 1);
                continue;
            }
            let result = engine.inspect(&probed_name, None).unwrap();
            assert!(result.duration().is_some());
            engine
                .validate_input(find_input(capability.output).unwrap(), &result)
                .unwrap_or_else(|error| panic!("{}: {error}", capability.output));
        }
    }

    #[test]
    fn original_stream_copy_mute_and_corrupt_input() {
        let engine = runtime();
        let directory = tempfile::tempdir().unwrap();
        let source = make_fixture(directory.path());
        let output_file = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        let options = Map::from_iter([
            ("preset".to_owned(), Value::from("original")),
            ("mute".to_owned(), Value::from(true)),
        ]);
        let context = Context {
            source: &source,
            destination: output_file.path(),
            input: "mp4",
            output: "mkv",
            options: &options,
            cancelled: &AtomicBool::new(false),
            report: &|_| {},
        };
        engine.convert(&context).unwrap();
        let result = engine.inspect(output_file.path(), None).unwrap();
        assert_eq!(result.video().unwrap().codec_name, "mpeg4");
        assert!(result.audio().is_none());
        let bad = directory.path().join("corrupt.mp4");
        fs::write(&bad, b"not media").unwrap();
        let media = Media {
            engine: Some(engine),
        };
        assert!(media.detect_with_audio(&bad).is_none());
        assert!(
            media
                .convert(&Context {
                    source: &bad,
                    ..context
                })
                .is_err()
        );
    }

    #[test]
    fn cancelled_request_creates_no_media_bytes() {
        let engine = runtime();
        let directory = tempfile::tempdir().unwrap();
        let source = make_fixture(directory.path());
        let output = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        let result = engine.convert(&Context {
            source: &source,
            destination: output.path(),
            input: "mp4",
            output: "opus",
            options: &Map::new(),
            cancelled: &AtomicBool::new(true),
            report: &|_| {},
        });
        assert_eq!(result.unwrap_err(), "Conversion cancelled.");
        assert_eq!(output.as_file().metadata().unwrap().len(), 0);
    }

    #[test]
    fn cancellation_terminates_a_running_ffmpeg_process() {
        use std::sync::atomic::Ordering;

        let engine = runtime();
        let directory = tempfile::tempdir().unwrap();
        let source = make_fixture(directory.path());
        let destination = directory.path().join("cancelled.aac");
        let mut args = os_args(&[
            "-hide_banner",
            "-v",
            "error",
            "-re",
            "-stream_loop",
            "-1",
            "-i",
        ]);
        args.push(source.into_os_string());
        args.extend(os_args(&["-vn", "-c:a", "aac", "-f", "adts"]));
        args.push(destination.into_os_string());
        let cancelled = AtomicBool::new(false);
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(250));
                cancelled.store(true, Ordering::Release);
            });
            let error = capture(&engine.ffmpeg, &args, Some(&cancelled), "FFmpeg").unwrap_err();
            assert_eq!(error, "Conversion cancelled.");
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
