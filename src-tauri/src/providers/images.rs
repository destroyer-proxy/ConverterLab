use super::{Capability, Context, Setting};
use image::codecs::{avif, gif, jpeg, png, webp};
use image::imageops::FilterType;
use image::{
    AnimationDecoder, DynamicImage, ExtendedColorType, Frame, Frames, ImageDecoder, ImageEncoder,
    ImageFormat, ImageReader, Limits, RgbaImage,
};
use resvg::{tiny_skia, usvg};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_DIMENSION: u32 = 8192;
const MAX_PIXELS: u64 = 32_000_000;
const MAX_INPUT_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SVG_BYTES: u64 = 4 * 1024 * 1024;
const INPUTS: &[&str] = &["png", "jpeg", "webp", "bmp", "tiff", "ico", "gif", "svg"];
const OUTPUTS: &[&str] = &["png", "jpeg", "webp", "bmp", "tiff", "ico", "gif", "avif"];

pub(crate) fn capabilities() -> Vec<Capability> {
    OUTPUTS.iter().map(|&format| {
        let mut settings = vec![
            Setting::number("width", "Width (px)", 1, MAX_DIMENSION as i32, None),
            Setting::number("height", "Height (px)", 1, MAX_DIMENSION as i32, None),
            Setting::toggle("preserveAspect", "Preserve aspect ratio", true),
            Setting::toggle("firstFrame", "Allow the first frame or page only", false),
        ];
        if matches!(format, "jpeg" | "avif") {
            settings.push(Setting::number("quality", "Quality", 1, 100, Some(85)));
        }
        if format == "png" {
            settings.push(Setting::select("compression", "PNG compression", &["fast", "balanced", "best"], "balanced"));
        }
        if matches!(format, "jpeg" | "bmp" | "gif") {
            settings.push(Setting::toggle("flattenTransparency", "Replace transparency with white", false));
        }
        if matches!(format, "jpeg" | "png" | "webp") {
            settings.push(Setting::toggle("preserveMetadata", "Keep readable EXIF and ICC data", false));
        }
        let note = match format {
            "gif" => "Supports animated GIF, APNG and animated WebP inputs. GIF uses a limited palette and binary transparency.",
            "jpeg" => "Static 8-bit output. Transparent pixels require a white background. Supported EXIF and ICC data can be retained.",
            "bmp" => "Static 8-bit BMP. Transparent pixels require a white background.",
            "webp" => "Static, lossless 8-bit WebP. Supported EXIF and ICC data can be retained.",
            "ico" => "Static ICO with one image, up to 256 by 256 pixels. ICO input uses a single representation.",
            "avif" => "Static 8-bit AVIF. This engine provides AVIF encoding.",
            "tiff" => "Static 8-bit TIFF. Multi-page input requires first-page confirmation.",
            _ => "Static 8-bit PNG with alpha support. Supported EXIF and ICC data can be retained.",
        };
        Capability::new("images", INPUTS, format, settings, note)
    }).collect()
}

fn raster(format: &str) -> Option<ImageFormat> {
    Some(match format {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        "tif" | "tiff" => ImageFormat::Tiff,
        "ico" => ImageFormat::Ico,
        "gif" => ImageFormat::Gif,
        _ => return None,
    })
}

pub(crate) fn detect(path: &Path) -> Option<&'static str> {
    let mut header = [0; 64];
    let len = File::open(path).ok()?.read(&mut header).ok()?;
    match image::guess_format(&header[..len]).ok()? {
        ImageFormat::Png => Some("png"),
        ImageFormat::Jpeg => Some("jpeg"),
        ImageFormat::WebP => Some("webp"),
        ImageFormat::Bmp => Some("bmp"),
        ImageFormat::Tiff => Some("tiff"),
        ImageFormat::Ico => Some("ico"),
        ImageFormat::Gif => Some("gif"),
        ImageFormat::Avif => Some("avif"),
        _ => None,
    }
}

fn describe(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits
}

fn dimensions_ok(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err("Image exceeds the dimensions or pixel count limit".into());
    }
    Ok(())
}

fn buffer(path: &Path) -> Result<BufReader<File>, String> {
    File::open(path).map(BufReader::new).map_err(describe)
}

fn options_dimensions(ctx: &Context<'_>, width: u32, height: u32) -> Result<(u32, u32), String> {
    let wanted_width = ctx.number("width");
    let wanted_height = ctx.number("height");
    let preserve = ctx
        .options
        .get("preserveAspect")
        .and_then(|value| value.as_bool())
        .unwrap_or(true);
    let scale = match (wanted_width, wanted_height) {
        (Some(w), Some(h)) if preserve => {
            Some((f64::from(w) / f64::from(width)).min(f64::from(h) / f64::from(height)))
        }
        (Some(w), None) if preserve => Some(f64::from(w) / f64::from(width)),
        (None, Some(h)) if preserve => Some(f64::from(h) / f64::from(height)),
        _ => None,
    };
    let (w, h) = scale.map_or_else(
        || {
            (
                wanted_width.unwrap_or(width),
                wanted_height.unwrap_or(height),
            )
        },
        |scale| {
            (
                (f64::from(width) * scale).round().max(1.0) as u32,
                (f64::from(height) * scale).round().max(1.0) as u32,
            )
        },
    );
    dimensions_ok(w, h)?;
    if ctx.output == "ico" && (w > 256 || h > 256) {
        return Err(
            "ICO requires a width and height of 256 pixels or less. Set the resize dimensions."
                .into(),
        );
    }
    Ok((w, h))
}

fn prepare(image: DynamicImage, ctx: &Context<'_>) -> Result<RgbaImage, String> {
    let (w, h) = options_dimensions(ctx, image.width(), image.height())?;
    let image = if (w, h) == (image.width(), image.height()) {
        image
    } else {
        image.resize_exact(w, h, FilterType::Lanczos3)
    };
    let mut pixels = image.into_rgba8();
    apply_alpha(&mut pixels, ctx)?;
    Ok(pixels)
}

fn apply_alpha(image: &mut RgbaImage, ctx: &Context<'_>) -> Result<(), String> {
    if ctx.flag("flattenTransparency") && matches!(ctx.output, "jpeg" | "bmp" | "gif") {
        for pixel in image.pixels_mut() {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
            }
            pixel[3] = 255;
        }
    } else if matches!(ctx.output, "jpeg" | "bmp") && image.pixels().any(|pixel| pixel[3] != 255) {
        return Err("The target cannot retain transparency. Enable a white background or select an alpha-capable target.".into());
    } else if ctx.output == "gif" && image.pixels().any(|pixel| !matches!(pixel[3], 0 | 255)) {
        return Err("GIF supports fully transparent or opaque pixels. Enable a white background or choose PNG or WebP for partial transparency.".into());
    }
    Ok(())
}

pub(crate) fn convert(ctx: &Context<'_>) -> Result<(), String> {
    ctx.check_cancelled()?;
    if ctx.source.metadata().map_err(describe)?.len() > MAX_INPUT_BYTES {
        return Err("Image input exceeds 128 MiB".into());
    }
    if ctx.input == "svg" {
        let image = render_svg(ctx)?;
        return write_static(&image, Metadata::default(), ctx);
    }
    if ctx.input == "gif" {
        let mut decoder = gif::GifDecoder::new(buffer(ctx.source)?).map_err(describe)?;
        configure_animation(&mut decoder)?;
        let repeat = gif_repeat(ctx.source)?;
        return convert_animation(decoder.into_frames(), repeat, ctx);
    }
    if ctx.input == "png" {
        let decoder =
            png::PngDecoder::with_limits(buffer(ctx.source)?, limits()).map_err(describe)?;
        if decoder.is_apng().map_err(describe)? {
            dimensions_ok(decoder.dimensions().0, decoder.dimensions().1)?;
            let decoder = decoder.apng().map_err(describe)?;
            let repeat = repeat(decoder.loop_count())?;
            return convert_animation(decoder.into_frames(), Some(repeat), ctx);
        }
    }
    if ctx.input == "webp" {
        let mut decoder = webp::WebPDecoder::new(buffer(ctx.source)?).map_err(describe)?;
        if decoder.has_animation() {
            configure_animation(&mut decoder)?;
            let repeat = repeat(decoder.loop_count())?;
            return convert_animation(decoder.into_frames(), Some(repeat), ctx);
        }
    }
    if ctx.input == "tiff" && !ctx.flag("firstFrame") {
        let decoder = tiff::decoder::Decoder::new(buffer(ctx.source)?).map_err(describe)?;
        if decoder.more_images() {
            return Err("Multi-page TIFF requires first-page confirmation".into());
        }
    }
    let format = raster(ctx.input).ok_or("Unsupported image source")?;
    let mut reader = ImageReader::with_format(buffer(ctx.source)?, format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(describe)?;
    let (width, height) = decoder.dimensions();
    dimensions_ok(width, height)?;
    let orientation = decoder.orientation().map_err(describe)?;
    let metadata = if ctx.flag("preserveMetadata") && matches!(ctx.output, "png" | "jpeg" | "webp")
    {
        Metadata {
            icc: decoder.icc_profile().map_err(describe)?,
            exif: decoder.exif_metadata().map_err(describe)?,
        }
    } else {
        Metadata::default()
    };
    let mut image = DynamicImage::from_decoder(decoder).map_err(describe)?;
    if metadata.exif.is_none() {
        image.apply_orientation(orientation);
    }
    let image = prepare(image, ctx)?;
    write_static(&image, metadata, ctx)
}

fn configure_animation(decoder: &mut impl ImageDecoder) -> Result<(), String> {
    let (width, height) = decoder.dimensions();
    dimensions_ok(width, height)?;
    decoder.set_limits(limits()).map_err(describe)
}

fn repeat(count: image::metadata::LoopCount) -> Result<gif::Repeat, String> {
    use image::metadata::LoopCount;
    match count {
        LoopCount::Infinite => Ok(gif::Repeat::Infinite),
        LoopCount::Finite(value) => {
            let count = u16::try_from(value.get())
                .map_err(|_| "Animation loop count exceeds the GIF format limit")?;
            // The GIF extension counts repeats after the first playback.
            Ok(gif::Repeat::Finite(count.saturating_sub(1)))
        }
    }
}

fn gif_repeat(path: &Path) -> Result<Option<gif::Repeat>, String> {
    // Read the original looping extension so a GIF without one stays non-looping.
    let mut reader = buffer(path)?;
    let mut header = [0; 13];
    reader.read_exact(&mut header).map_err(describe)?;
    if header[10] & 0x80 != 0 {
        let mut palette = [0; 768];
        let size = 3 << ((header[10] & 7) + 1);
        reader.read_exact(&mut palette[..size]).map_err(describe)?;
    }
    let mut byte = [0];
    loop {
        reader.read_exact(&mut byte).map_err(describe)?;
        if byte[0] != 0x21 {
            return Ok(None);
        }
        reader.read_exact(&mut byte).map_err(describe)?;
        let is_application = byte[0] == 0xff;
        let mut looping = false;
        let mut first = true;
        loop {
            reader.read_exact(&mut byte).map_err(describe)?;
            let count = usize::from(byte[0]);
            if count == 0 {
                break;
            }
            let mut data = [0; 255];
            reader.read_exact(&mut data[..count]).map_err(describe)?;
            if first && is_application {
                looping = matches!(&data[..count], b"NETSCAPE2.0" | b"ANIMEXTS1.0");
            } else if looping && count == 3 && data[0] == 1 {
                let value = u16::from_le_bytes([data[1], data[2]]);
                return Ok(Some(if value == 0 {
                    gif::Repeat::Infinite
                } else {
                    gif::Repeat::Finite(value)
                }));
            }
            first = false;
        }
    }
}

fn convert_animation(
    mut frames: Frames<'_>,
    looping: Option<gif::Repeat>,
    ctx: &Context<'_>,
) -> Result<(), String> {
    let first = frames
        .next()
        .ok_or("Image has no readable frames")?
        .map_err(describe)?;
    if ctx.output != "gif" || ctx.flag("firstFrame") {
        if !ctx.flag("firstFrame") && frames.next().transpose().map_err(describe)?.is_some() {
            return Err(
                "Select animated GIF output or confirm keeping the first frame only".into(),
            );
        }
        let image = prepare(DynamicImage::ImageRgba8(first.into_buffer()), ctx)?;
        return write_static(&image, Metadata::default(), ctx);
    }
    let mut writer = BufWriter::new(File::create(ctx.destination).map_err(describe)?);
    {
        let mut encoder = gif::GifEncoder::new_with_speed(&mut writer, 15);
        if let Some(looping) = looping
            && !matches!(looping, gif::Repeat::Finite(0))
        {
            encoder.set_repeat(looping).map_err(describe)?;
        }
        let mut pixels = 0u64;
        for (index, frame) in std::iter::once(Ok(first)).chain(frames).enumerate() {
            ctx.check_cancelled()?;
            let frame = frame.map_err(describe)?;
            let delay = frame.delay();
            let image = prepare(DynamicImage::ImageRgba8(frame.into_buffer()), ctx)?;
            pixels += u64::from(image.width()) * u64::from(image.height());
            if index >= 1000 || pixels > 250_000_000 {
                return Err("Animation exceeds the frame count or pixel budget".into());
            }
            encoder
                .encode_frame(Frame::from_parts(image, 0, 0, delay))
                .map_err(describe)?;
        }
    }
    writer.flush().map_err(describe)
}

fn render_svg(ctx: &Context<'_>) -> Result<RgbaImage, String> {
    let mut bytes = Vec::new();
    buffer(ctx.source)?
        .take(MAX_SVG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(describe)?;
    if bytes.len() as u64 > MAX_SVG_BYTES || bytes.starts_with(&[0x1f, 0x8b]) {
        return Err("SVG must be plain XML and at most 4 MiB".into());
    }
    let image_reference = AtomicBool::new(false);
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| {
        image_reference.store(true, Ordering::Relaxed);
        None
    });
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| {
        image_reference.store(true, Ordering::Relaxed);
        None
    });
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_data(&bytes, &options).map_err(describe)?;
    if image_reference.load(Ordering::Relaxed) {
        return Err("SVG rasterization accepts vector elements and text. Linked or embedded images are unsupported.".into());
    }
    let size = tree.size();
    let (w, h) = options_dimensions(
        ctx,
        size.width().round().max(1.0) as u32,
        size.height().round().max(1.0) as u32,
    )?;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("Could not allocate SVG raster")?;
    let transform =
        tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let mut image =
        RgbaImage::from_raw(w, h, pixmap.take_demultiplied()).ok_or("Invalid SVG pixel data")?;
    apply_alpha(&mut image, ctx)?;
    Ok(image)
}

#[derive(Default)]
struct Metadata {
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
}

fn encode(encoder: impl ImageEncoder, image: &RgbaImage, metadata: Metadata) -> Result<(), String> {
    encode_pixels(
        encoder,
        image.as_raw(),
        image.width(),
        image.height(),
        ExtendedColorType::Rgba8,
        metadata,
    )
}

fn encode_pixels(
    mut encoder: impl ImageEncoder,
    pixels: &[u8],
    w: u32,
    h: u32,
    color: ExtendedColorType,
    metadata: Metadata,
) -> Result<(), String> {
    if let Some(icc) = metadata.icc {
        encoder.set_icc_profile(icc).map_err(describe)?;
    }
    if let Some(exif) = metadata.exif {
        encoder.set_exif_metadata(exif).map_err(describe)?;
    }
    encoder.write_image(pixels, w, h, color).map_err(describe)
}

fn write_static(image: &RgbaImage, metadata: Metadata, ctx: &Context<'_>) -> Result<(), String> {
    ctx.check_cancelled()?;
    let mut out = BufWriter::new(File::create(ctx.destination).map_err(describe)?);
    let quality = ctx.number("quality").unwrap_or(85).clamp(1, 100) as u8;
    match ctx.output {
        "png" => {
            let compression = match ctx.choice("compression") {
                Some("fast") => png::CompressionType::Fast,
                Some("best") => png::CompressionType::Best,
                _ => png::CompressionType::Default,
            };
            encode(
                png::PngEncoder::new_with_quality(&mut out, compression, png::FilterType::Adaptive),
                image,
                metadata,
            )?;
        }
        "jpeg" => {
            let rgb = image
                .pixels()
                .flat_map(|pixel| pixel.0.into_iter().take(3))
                .collect::<Vec<_>>();
            encode_pixels(
                jpeg::JpegEncoder::new_with_quality(&mut out, quality),
                &rgb,
                image.width(),
                image.height(),
                ExtendedColorType::Rgb8,
                metadata,
            )?;
        }
        "webp" => encode(webp::WebPEncoder::new_lossless(&mut out), image, metadata)?,
        "avif" => encode(
            avif::AvifEncoder::new_with_speed_quality(&mut out, 8, quality)
                .with_num_threads(Some(2)),
            image,
            metadata,
        )?,
        "bmp" => {
            let rgb = image
                .pixels()
                .flat_map(|pixel| pixel.0.into_iter().take(3))
                .collect::<Vec<_>>();
            encode_pixels(
                image::codecs::bmp::BmpEncoder::new(&mut out),
                &rgb,
                image.width(),
                image.height(),
                ExtendedColorType::Rgb8,
                metadata,
            )?;
        }
        "tiff" => encode(
            image::codecs::tiff::TiffEncoder::new(&mut out),
            image,
            metadata,
        )?,
        "ico" => encode(
            image::codecs::ico::IcoEncoder::new(&mut out),
            image,
            metadata,
        )?,
        "gif" => encode(
            gif::GifEncoder::new_with_speed(&mut out, 15),
            image,
            metadata,
        )?,
        _ => return Err("Unsupported image target".into()),
    }
    out.flush().map_err(describe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Rgba};
    use serde_json::json;

    #[test]
    fn encoders_write_decodable_images_and_resize() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("çiçek.png");
        RgbaImage::from_pixel(30, 20, Rgba([19, 198, 158, 255]))
            .save(&input)
            .unwrap();
        let public_options = json!({ "width": 15 });
        for &target in OUTPUTS {
            let output = directory.path().join(format!("converted.{target}"));
            let context = Context {
                source: &input,
                destination: &output,
                input: "png",
                output: target,
                options: public_options.as_object().unwrap(),
                cancelled: &AtomicBool::new(false),
                report: &|_| {},
            };
            convert(&context).unwrap_or_else(|error| panic!("{target}: {error}"));
            assert_eq!(detect(&output), Some(target));
            if target != "avif" {
                let decoded = image::open(&output).unwrap().into_rgba8();
                assert_eq!(decoded.dimensions(), (15, 10));
                let pixel = decoded.get_pixel(1, 1);
                assert!(pixel[1] > 160 && pixel[3] == 255);
            }
        }
    }

    #[test]
    fn animation_and_transparency_require_explicit_static_choice() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("motion.gif");
        let static_path = directory.path().join("flat.png");
        let animated_path = directory.path().join("resized.gif");
        let mut encoder = gif::GifEncoder::new(File::create(&source).unwrap());
        encoder.set_repeat(gif::Repeat::Finite(2)).unwrap();
        let frame = |color| {
            Frame::from_parts(
                RgbaImage::from_pixel(20, 20, Rgba(color)),
                0,
                0,
                Delay::from_numer_denom_ms(140, 1),
            )
        };
        encoder.encode_frame(frame([255, 0, 0, 255])).unwrap();
        encoder.encode_frame(frame([0, 0, 0, 0])).unwrap();
        drop(encoder);
        let no_options = serde_json::Map::new();
        let ctx = Context {
            source: &source,
            destination: &static_path,
            input: "gif",
            output: "png",
            options: &no_options,
            cancelled: &AtomicBool::new(false),
            report: &|_| {},
        };
        assert!(convert(&ctx).unwrap_err().contains("first frame"));
        convert(&Context {
            destination: &animated_path,
            output: "gif",
            ..ctx
        })
        .unwrap();
        assert!(matches!(
            gif_repeat(&animated_path).unwrap(),
            Some(gif::Repeat::Finite(2))
        ));
        let decoder = gif::GifDecoder::new(buffer(&animated_path).unwrap()).unwrap();
        let frames = decoder.into_frames().collect_frames().unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].buffer().get_pixel(0, 0)[3], 0);
        let confirmed = json!({ "firstFrame": true });
        convert(&Context {
            options: confirmed.as_object().unwrap(),
            ..ctx
        })
        .unwrap();
    }

    #[test]
    fn svg_rasterization_preserves_transparent_canvas() {
        let directory = tempfile::tempdir().unwrap();
        let svg = directory.path().join("art.svg");
        let png = directory.path().join("art.png");
        std::fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect x="2" y="2" width="6" height="6" fill="red"/></svg>"#).unwrap();
        let options = serde_json::Map::new();
        convert(&Context {
            source: &svg,
            destination: &png,
            input: "svg",
            output: "png",
            options: &options,
            cancelled: &AtomicBool::new(false),
            report: &|_| {},
        })
        .unwrap();
        let output = image::open(png).unwrap().into_rgba8();
        assert_eq!(output.get_pixel(0, 0)[3], 0);
        assert_eq!(*output.get_pixel(5, 5), Rgba([255, 0, 0, 255]));
    }
}
