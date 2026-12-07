use super::{Capability, Context, Setting};
use bzip2::{read::MultiBzDecoder, write::BzEncoder};
use flate2::{read::MultiGzDecoder, write::GzEncoder};
use lzma_rust2::{XzOptions, XzReader, XzWriter};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tar::{Archive, Builder, EntryType, Header};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const FORMATS: &[&str] = &["zip", "tar", "tar.gz", "tar.bz2", "tar.xz"];
const ENTRY_LIMIT: usize = 10_000;
const FILE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 4 * 1024 * 1024 * 1024;
const RATIO_FLOOR: u64 = 64 * 1024 * 1024;

pub(crate) fn capabilities() -> Vec<Capability> {
    let mut results = FORMATS
        .iter()
        .map(|&format| {
            let inputs = FORMATS
                .iter()
                .copied()
                .filter(|candidate| *candidate != format)
                .chain(["file", "folder"])
                .collect::<Vec<_>>();
            let compression = match format {
                "tar" => vec![],
                "tar.bz2" => vec![Setting::number("compression", "Compression level", 1, 9, Some(6))],
                "tar.xz" => vec![Setting::number("compression", "Compression level", 0, 6, Some(4))],
                _ => vec![Setting::number("compression", "Compression level", 0, 9, Some(6))],
            };
            Capability::new("archives", &inputs, format, compression,
                "Packages files and folders or repacks archives. Only regular files and directories are accepted.")
        })
        .collect::<Vec<_>>();
    results.push(Capability::new("archives", FORMATS, "folder", vec![],
        "Extracts to a new folder. Links, device entries, encrypted files and unbounded expansion are blocked."));
    results
}

pub(crate) fn convert(ctx: &Context<'_>) -> Result<(), String> {
    let result = (|| {
        if ctx.output == "folder" {
            entries(ctx.source, ctx.input, Some(ctx.destination), ctx.cancelled)?;
        } else if FORMATS.contains(&ctx.input) {
            let parent = ctx
                .destination
                .parent()
                .ok_or_else(|| invalid("Missing output parent"))?;
            let staging = tempfile::Builder::new()
                .prefix("repack-")
                .tempdir_in(parent)?;
            entries(ctx.source, ctx.input, Some(staging.path()), ctx.cancelled)?;
            pack(staging.path(), false, ctx)?;
        } else {
            check_destination(ctx.source, ctx.destination)?;
            pack(ctx.source, true, ctx)?;
        }
        Ok::<_, io::Error>(())
    })();
    result.map_err(|error| error.to_string())
}

pub(crate) fn convert_many(ctx: &Context<'_>, sources: &[PathBuf]) -> Result<(), String> {
    let result = (|| {
        if sources.is_empty() || !FORMATS.contains(&ctx.output) {
            return Err(invalid(
                "Select files or folders and a supported archive format",
            ));
        }
        let mut files = Vec::new();
        let mut budget = TOTAL_LIMIT;
        let mut roots = HashSet::new();
        for source in sources {
            check_destination(source, ctx.destination)?;
            let name = source
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid("Choose a named file or folder"))?;
            if !roots.insert(name.to_uppercase()) {
                return Err(invalid("Selected archive roots have duplicate names"));
            }
            collect_files(source, name, &mut files, &mut budget, ctx.cancelled)?;
        }
        pack_entries(files, ctx)
    })();
    result.map_err(|error| error.to_string())
}

fn check_destination(source: &Path, destination: &Path) -> io::Result<()> {
    if source.is_dir()
        && destination
            .canonicalize()?
            .starts_with(source.canonicalize()?)
    {
        return Err(invalid(
            "Choose an output location outside the folder being archived",
        ));
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct ArchiveEntry {
    path: String,
    directory: bool,
    size: u64,
}

pub(crate) fn inspect(path: &Path, format: &str) -> Result<Vec<ArchiveEntry>, String> {
    entries(path, format, None, &AtomicBool::new(false)).map_err(|error| error.to_string())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn check_cancelled(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Acquire) {
        return Err(io::Error::other("Conversion cancelled"));
    }
    Ok(())
}

fn entry_path(name: &str) -> io::Result<PathBuf> {
    let name = name.trim_end_matches('/');
    let mut path = PathBuf::new();
    if name.len() > 4096 || name.split('/').count() > 64 {
        return Err(invalid("Archive path exceeds the length or depth limit"));
    }
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        let reserved_port = stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || part.encode_utf16().count() > 255
            || part
                .chars()
                .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
            || reserved_port
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
        {
            return Err(invalid(
                "Archive contains an unsafe or non-portable entry path",
            ));
        }
        path.push(part);
    }
    Ok(path)
}

struct Extraction<'a> {
    target: Option<&'a Path>,
    cancelled: &'a AtomicBool,
    report: Vec<ArchiveEntry>,
    names: HashSet<String>,
    spellings: HashMap<String, String>,
    remaining: u64,
}

impl Extraction<'_> {
    fn add(
        &mut self,
        name: &str,
        directory: bool,
        size: u64,
        reader: &mut impl Read,
    ) -> io::Result<()> {
        check_cancelled(self.cancelled)?;
        let path = entry_path(name)?;
        let name = name.trim_end_matches('/');
        if self.report.len() >= ENTRY_LIMIT || size > FILE_LIMIT || size > self.remaining {
            return Err(invalid(
                "Archive exceeds the entry count or expansion limit",
            ));
        }
        self.remaining -= size;
        if !self.names.insert(name.to_uppercase()) {
            return Err(invalid(
                "Archive contains duplicate or case-colliding paths",
            ));
        }
        for (index, _) in name
            .match_indices('/')
            .chain(std::iter::once((name.len(), "")))
        {
            let prefix = &name[..index];
            let spelling = self
                .spellings
                .entry(prefix.to_uppercase())
                .or_insert_with(|| prefix.to_owned());
            if spelling != prefix {
                return Err(invalid("Archive contains case-colliding directory names"));
            }
        }
        if let Some(root) = self.target {
            let destination = root.join(path);
            if directory {
                fs::create_dir_all(destination)?;
            } else {
                let parent = destination
                    .parent()
                    .ok_or_else(|| invalid("Invalid member path"))?;
                fs::create_dir_all(parent)?;
                let mut output = BufWriter::new(
                    OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(destination)?,
                );
                let mut bounded = CancellableReader {
                    reader,
                    cancelled: self.cancelled,
                    limit: size,
                };
                let copied = io::copy(&mut bounded, &mut output)?;
                if copied != size {
                    return Err(invalid("Archive entry length differs from its header"));
                }
                output.flush()?;
            }
        }
        self.report.push(ArchiveEntry {
            path: name.to_owned(),
            directory,
            size,
        });
        Ok(())
    }
}

struct CancellableReader<'a, R> {
    reader: R,
    cancelled: &'a AtomicBool,
    limit: u64,
}

impl<R: Read> Read for CancellableReader<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        check_cancelled(self.cancelled)?;
        if output.is_empty() {
            return Ok(0);
        }
        if self.limit == 0 {
            return match self.reader.read(&mut [0])? {
                0 => Ok(0),
                _ => Err(invalid("Archive stream exceeds its size limit")),
            };
        }
        let count = output.len().min(self.limit.min(64 * 1024) as usize);
        let read = self.reader.read(&mut output[..count])?;
        self.limit -= read as u64;
        Ok(read)
    }
}

fn entries(
    source: &Path,
    format: &str,
    target: Option<&Path>,
    cancelled: &AtomicBool,
) -> io::Result<Vec<ArchiveEntry>> {
    let file = File::open(source)?;
    let compressed_size = file.metadata()?.len();
    let mut limit = compressed_size
        .saturating_mul(400)
        .clamp(RATIO_FLOOR, TOTAL_LIMIT);
    if let Some(target) = target {
        const DISK_RESERVE: u64 = 64 * 1024 * 1024;
        let available = fs2::available_space(target)?;
        if available <= DISK_RESERVE {
            return Err(invalid("The output drive has less than 64 MiB available"));
        }
        limit = limit.min(available - DISK_RESERVE);
    }
    let mut extract = Extraction {
        target,
        cancelled,
        report: vec![],
        names: HashSet::new(),
        spellings: HashMap::new(),
        remaining: limit,
    };
    if format == "zip" {
        let mut archive = ZipArchive::new(BufReader::new(file))?;
        if archive.len() > ENTRY_LIMIT {
            return Err(invalid("Archive exceeds the entry count limit"));
        }
        for index in 0..archive.len() {
            let mut item = archive.by_index(index)?;
            let kind = item.unix_mode().unwrap_or_default() & 0o170000;
            if !matches!(kind, 0 | 0o040000 | 0o100000) {
                return Err(invalid("Archive contains a link or special entry"));
            }
            let name = item.name().to_owned();
            let directory = item.is_dir();
            let size = item.size();
            extract.add(&name, directory, size, &mut item)?;
        }
    } else {
        let input = BufReader::new(file);
        let decoder: Box<dyn Read> = match format {
            "tar" => Box::new(input),
            "tar.gz" => Box::new(MultiGzDecoder::new(input)),
            "tar.bz2" => Box::new(MultiBzDecoder::new(input)),
            "tar.xz" => Box::new(XzReader::new_mem_limit(input, true, 72 * 1024)),
            _ => return Err(invalid("Unsupported archive format")),
        };
        let mut reader = CancellableReader {
            reader: decoder,
            cancelled,
            limit: limit.saturating_add(32 * 1024 * 1024),
        };
        let mut first_block = [0; 512];
        reader.read_exact(&mut first_block)?;
        let mut archive = Archive::new(first_block.as_slice().chain(&mut reader));
        let mut long_name = None;
        for item in archive.entries()?.raw(true) {
            let mut item = item?;
            let kind = item.header().entry_type();
            let size = item.size();
            if kind.is_gnu_longname() && long_name.is_none() && size <= 4097 {
                let mut bytes = Vec::with_capacity(size as usize);
                item.read_to_end(&mut bytes)?;
                if bytes.last() == Some(&0) {
                    bytes.pop();
                }
                long_name = Some(
                    String::from_utf8(bytes)
                        .map_err(|_| invalid("Archive entry name is not UTF-8"))?,
                );
                continue;
            }
            if !kind.is_file() && !kind.is_dir() {
                return Err(invalid(
                    "Archive contains an unsupported entry type or extension",
                ));
            }
            let bytes = item.path_bytes();
            let name = long_name.take().map(Ok).unwrap_or_else(|| {
                std::str::from_utf8(&bytes)
                    .map(str::to_owned)
                    .map_err(|_| invalid("Archive entry name is not UTF-8"))
            })?;
            if kind.is_dir() && matches!(name.as_str(), "." | "./") && size == 0 {
                continue;
            }
            let name = name.strip_prefix("./").unwrap_or(&name);
            extract.add(name, kind.is_dir(), size, &mut item)?;
        }
        if long_name.is_some() {
            return Err(invalid(
                "Archive ends before the entry for a long file name",
            ));
        }
        // Consume compressor checksums; TAR permits trailing zero padding.
        let mut tail = [0; 8192];
        loop {
            let count = reader.read(&mut tail)?;
            if count == 0 {
                break;
            }
            if tail[..count].iter().any(|byte| *byte != 0) {
                return Err(invalid("Unexpected data after the end of the TAR archive"));
            }
        }
    }
    Ok(extract.report)
}

struct FileEntry {
    source: PathBuf,
    name: String,
    directory: bool,
    size: u64,
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn collect_files(
    source: &Path,
    name: &str,
    files: &mut Vec<FileEntry>,
    budget: &mut u64,
    cancelled: &AtomicBool,
) -> io::Result<()> {
    check_cancelled(cancelled)?;
    let meta = fs::symlink_metadata(source)?;
    if is_link(&meta) || !(meta.is_dir() || meta.is_file()) {
        return Err(invalid(
            "Archive creation accepts only regular files and directories",
        ));
    }
    if !name.is_empty() {
        entry_path(name)?;
        let size = if meta.is_file() { meta.len() } else { 0 };
        if files.len() >= ENTRY_LIMIT || size > FILE_LIMIT || size > *budget {
            return Err(invalid(
                "Archive creation exceeds the entry count or size limit",
            ));
        }
        *budget -= size;
        files.push(FileEntry {
            source: source.to_owned(),
            name: name.to_owned(),
            directory: meta.is_dir(),
            size,
        });
    }
    if meta.is_dir() {
        for child in fs::read_dir(source)? {
            let child = child?;
            let child_name = child
                .file_name()
                .into_string()
                .map_err(|_| invalid("File name is not valid Unicode"))?;
            let new_name = if name.is_empty() {
                child_name
            } else {
                format!("{name}/{child_name}")
            };
            collect_files(&child.path(), &new_name, files, budget, cancelled)?;
        }
    }
    Ok(())
}

fn pack(source: &Path, include_root: bool, ctx: &Context<'_>) -> io::Result<()> {
    let name = if include_root {
        source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Choose a named file or folder"))?
    } else {
        ""
    };
    let mut files = Vec::new();
    let mut budget = TOTAL_LIMIT;
    collect_files(source, name, &mut files, &mut budget, ctx.cancelled)?;
    pack_entries(files, ctx)
}

fn pack_entries(mut files: Vec<FileEntry>, ctx: &Context<'_>) -> io::Result<()> {
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let writer = BufWriter::new(File::create(ctx.destination)?);
    let level = ctx
        .number("compression")
        .unwrap_or(if ctx.output == "tar.xz" { 4 } else { 6 });
    match ctx.output {
        "zip" => write_zip(writer, &files, level.min(9), ctx)?,
        "tar" => {
            write_tar(writer, &files, ctx)?.flush()?;
        }
        "tar.gz" => {
            let encoder = GzEncoder::new(writer, flate2::Compression::new(level.min(9)));
            write_tar(encoder, &files, ctx)?.finish()?.flush()?;
        }
        "tar.bz2" => {
            let encoder = BzEncoder::new(writer, bzip2::Compression::new(level.clamp(1, 9)));
            write_tar(encoder, &files, ctx)?.finish()?.flush()?;
        }
        "tar.xz" => {
            let encoder = XzWriter::new(writer, XzOptions::with_preset(level.min(6)))?;
            write_tar(encoder, &files, ctx)?.finish()?.flush()?;
        }
        _ => return Err(invalid("Unsupported archive target")),
    }
    Ok(())
}

fn write_zip(
    writer: BufWriter<File>,
    files: &[FileEntry],
    level: u32,
    ctx: &Context<'_>,
) -> io::Result<()> {
    let mut archive = ZipWriter::new(writer);
    let method = if level == 0 {
        CompressionMethod::Stored
    } else {
        CompressionMethod::Deflated
    };
    for (index, entry) in files.iter().enumerate() {
        check_cancelled(ctx.cancelled)?;
        if entry.directory {
            archive.add_directory(format!("{}/", entry.name), SimpleFileOptions::default())?;
        } else {
            let options = SimpleFileOptions::default()
                .compression_method(method)
                .compression_level((level != 0).then_some(i64::from(level)));
            archive.start_file(&entry.name, options)?;
            let mut reader = CancellableReader {
                reader: File::open(&entry.source)?,
                cancelled: ctx.cancelled,
                limit: entry.size,
            };
            if io::copy(&mut reader, &mut archive)? != entry.size {
                return Err(invalid("Source size changed while creating the archive"));
            }
        }
        ctx.progress((index + 1) as f64 / files.len() as f64);
    }
    archive.finish()?.flush()
}

fn write_tar<W: Write>(writer: W, files: &[FileEntry], ctx: &Context<'_>) -> io::Result<W> {
    let mut archive = Builder::new(writer);
    for (index, entry) in files.iter().enumerate() {
        check_cancelled(ctx.cancelled)?;
        let mut header = Header::new_gnu();
        header.set_size(entry.size);
        if entry.directory {
            header.set_mode(0o755);
            header.set_entry_type(EntryType::Directory);
            archive.append_data(&mut header, &entry.name, io::empty())?;
        } else {
            header.set_mode(0o644);
            header.set_entry_type(EntryType::Regular);
            let mut reader = CancellableReader {
                reader: File::open(&entry.source)?,
                cancelled: ctx.cancelled,
                limit: entry.size,
            };
            archive.append_data(&mut header, &entry.name, &mut reader)?;
            if reader.limit != 0 {
                return Err(invalid("Source size changed while creating the archive"));
            }
        }
        ctx.progress((index + 1) as f64 / files.len() as f64);
    }
    archive.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_portable_path_traversal_and_windows_aliases() {
        for name in [
            "../escape",
            "parent/../../escape",
            "/abs",
            "C:/abs",
            "file:stream",
            "a\\b",
            "nul.txt",
            "LPT²",
            "bad. ",
        ] {
            assert!(entry_path(name).is_err(), "{name}");
        }
        assert_eq!(
            entry_path("klasör/çığ.txt").unwrap(),
            Path::new("klasör/çığ.txt")
        );
    }

    #[test]
    fn archives_round_trip_with_unicode_and_empty_folders() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("klasör");
        let nested = source.join("boş");
        fs::create_dir_all(&nested).unwrap();
        fs::write(source.join("çıktı.txt"), "Çalışıyor!").unwrap();
        let options = serde_json::Map::new();
        let cancelled = AtomicBool::new(false);
        for (i, format) in FORMATS.iter().enumerate() {
            let archive = temp.path().join(format!("test.{format}"));
            File::create(&archive).unwrap();
            let output = temp.path().join(format!("extracted-{i}"));
            fs::create_dir(&output).unwrap();
            let context = Context {
                source: &source,
                destination: &archive,
                input: "folder",
                output: format,
                options: &options,
                cancelled: &cancelled,
                report: &|_| {},
            };
            convert(&context).unwrap();
            assert_eq!(inspect(&archive, format).unwrap().len(), 3);
            let context = Context {
                source: &archive,
                destination: &output,
                input: format,
                output: "folder",
                ..context
            };
            convert(&context).unwrap();
            assert_eq!(
                fs::read_to_string(output.join("klasör/çıktı.txt")).unwrap(),
                "Çalışıyor!"
            );
            assert!(output.join("klasör/boş").is_dir());
        }
    }
}
