use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use url::Url;

const PYPI: &str = "https://pypi.org/pypi";
const MAX_METADATA: u64 = 4 * 1024 * 1024;
const MAX_WHEEL: u64 = 16 * 1024 * 1024;
const MAX_WHEEL_CONTENTS: u64 = 128 * 1024 * 1024;
const WHEELS: &str = "packages";

pub(crate) struct Updater {
    bundled: PathBuf,
    state: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateInfo {
    pub installed: Option<String>,
    pub available: String,
    pub update_available: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Selection {
    active: Option<String>,
    previous: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version([u16; 3]);

impl Version {
    fn parse(text: &str) -> Result<Self, String> {
        let mut pieces = text.split('.');
        let mut version = [0; 3];
        for field in &mut version {
            let piece = pieces.next().ok_or("Invalid engine version")?;
            if piece.is_empty() || piece.len() > 4 || !piece.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Invalid engine version".into());
            }
            *field = piece.parse().map_err(|_| "Invalid engine version")?;
        }
        if pieces.next().is_some() {
            return Err("Invalid engine version".into());
        }
        Ok(Self(version))
    }
}

#[derive(Deserialize)]
struct Release {
    info: PackageInfo,
    urls: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct PackageInfo {
    name: String,
    version: String,
    requires_dist: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    filename: String,
    packagetype: String,
    digests: Digests,
    url: String,
    size: u64,
    yanked: bool,
}

#[derive(Deserialize)]
struct Digests {
    sha256: String,
}

impl Updater {
    pub(crate) fn new(resource_dir: &Path, state_dir: &Path) -> Self {
        Self {
            bundled: resource_dir.join("download-runtime"),
            state: state_dir.join("downloader-engine"),
        }
    }

    pub(crate) fn check(&self, installed: Option<String>) -> Result<UpdateInfo, String> {
        let client = update_client()?;
        let release = fetch_release(&client, "yt-dlp", None)?;
        let available = Version::parse(&release.info.version)?;
        let _ = wheel_asset(&release, "yt_dlp")?;
        let _ = ejs_for(&release)?;
        let update_available = installed
            .as_deref()
            .and_then(|value| Version::parse(value).ok())
            .is_none_or(|current| available > current);
        Ok(UpdateInfo {
            installed,
            available: release.info.version,
            update_available,
        })
    }

    pub(crate) fn apply(&self, version: &str) -> Result<PathBuf, String> {
        let selected = Version::parse(version)?;
        let client = update_client()?;
        let yt = fetch_release(&client, "yt-dlp", Some(version))?;
        let ejs_version = ejs_for(&yt)?;
        let ejs = fetch_release(&client, "yt-dlp-ejs", Some(ejs_version))?;
        let yt_asset = wheel_asset(&yt, "yt_dlp")?;
        let ejs_asset = wheel_asset(&ejs, "yt_dlp_ejs")?;
        let yt_wheel = fetch_wheel(&client, yt_asset, "yt_dlp", &yt.info.version)?;
        let ejs_wheel = fetch_wheel(&client, ejs_asset, "yt_dlp_ejs", &ejs.info.version)?;

        let _guard = self.lock()?;
        let selection = self.selection();
        if let Some(active) = selection
            .active
            .as_deref()
            .and_then(|name| name.split_once('-').map(|(version, _)| version))
            && Version::parse(active).is_ok_and(|version| version >= selected)
        {
            return Err(
                "This downloader version is already installed or older than the active version."
                    .into(),
            );
        }
        if !self.bundled.join(python_name()).is_file() {
            return Err("The bundled Python runtime is unavailable.".into());
        }
        let versions = self.state.join("versions");
        fs::create_dir_all(&versions).map_err(update_io)?;
        let staging = tempfile::Builder::new()
            .prefix("pending-")
            .tempdir_in(&versions)
            .map_err(update_io)?;
        copy_runtime(&self.bundled, staging.path())?;
        let staged_packages = staging.path().join(WHEELS);
        fs::create_dir(&staged_packages).map_err(update_io)?;
        fs::write(staged_packages.join("yt_dlp.whl"), yt_wheel).map_err(update_io)?;
        fs::write(staged_packages.join("yt_dlp_ejs.whl"), ejs_wheel).map_err(update_io)?;
        copy_wheel_license(
            staged_packages.join("yt_dlp.whl"),
            &staging.path().join("licenses/yt-dlp-LICENSE.txt"),
        )?;
        copy_wheel_license(
            staged_packages.join("yt_dlp_ejs.whl"),
            &staging.path().join("licenses/yt-dlp-ejs-LICENSE.txt"),
        )?;
        healthcheck(staging.path(), selected, Version::parse(ejs_version)?)?;

        let installed = format!("{}-{}", yt.info.version, &yt_asset.digests.sha256[..16]);
        let destination = versions.join(&installed);
        if destination.exists() {
            let existing = self
                .runtime_path(&installed)
                .ok_or("The existing engine update directory is invalid.")?;
            verify_cached_wheel(
                &existing.join(WHEELS).join("yt_dlp.whl"),
                &yt_asset.digests.sha256,
            )?;
            verify_cached_wheel(
                &existing.join(WHEELS).join("yt_dlp_ejs.whl"),
                &ejs_asset.digests.sha256,
            )?;
            healthcheck(&existing, selected, Version::parse(ejs_version)?)?;
        } else {
            fs::rename(staging.path(), &destination).map_err(update_io)?;
        }
        self.save_selection(Selection {
            active: Some(installed),
            previous: selection.active,
        })?;
        self.active()
            .ok_or_else(|| "Updated engine could not be selected.".into())
    }

    pub(crate) fn rollback(&self) -> Result<Option<PathBuf>, String> {
        let _guard = self.lock()?;
        let previous = self
            .selection()
            .previous
            .filter(|name| self.runtime_path(name).is_some());
        self.save_selection(Selection {
            active: previous,
            previous: None,
        })?;
        Ok(self.active())
    }

    pub(crate) fn active(&self) -> Option<PathBuf> {
        self.runtime_path(self.selection().active.as_deref()?)
    }

    pub(crate) fn can_rollback(&self) -> bool {
        self.active().is_some()
    }

    fn runtime_path(&self, name: &str) -> Option<PathBuf> {
        let (version, digest) = name.split_once('-')?;
        Version::parse(version).ok()?;
        if digest.len() != 16 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let base = fs::canonicalize(self.state.join("versions")).ok()?;
        let directory = fs::canonicalize(base.join(name)).ok()?;
        if directory.parent()? != base || !directory.join(python_name()).is_file() {
            return None;
        }
        Some(directory)
    }

    fn lock(&self) -> Result<File, String> {
        fs::create_dir_all(&self.state).map_err(update_io)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.state.join("selection.lock"))
            .map_err(update_io)?;
        fs2::FileExt::lock_exclusive(&file).map_err(update_io)?;
        Ok(file)
    }

    fn selection(&self) -> Selection {
        let parse = || -> Option<Selection> {
            let file = File::open(self.state.join("selection.json")).ok()?;
            serde_json::from_reader(file.take(8192)).ok()
        };
        parse().unwrap_or_default()
    }

    fn save_selection(&self, selection: Selection) -> Result<(), String> {
        let mut file = tempfile::NamedTempFile::new_in(&self.state).map_err(update_io)?;
        serde_json::to_writer(&mut file, &selection)
            .map_err(|_| "Cannot serialize the downloader selection")?;
        file.as_file().sync_all().map_err(update_io)?;
        file.persist(self.state.join("selection.json"))
            .map_err(|failure| update_io(failure.error))?;
        Ok(())
    }
}

fn update_client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .user_agent("ConverterLab engine update")
        .build()
        .map_err(|_| "Cannot start the secure downloader update client".into())
}

fn fetch_bytes(client: &Client, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|error| format!("Cannot retrieve the downloader update from PyPI: {error}"))?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > limit)
    {
        return Err("Unexpected downloader update response".into());
    }
    let mut result = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut result)
        .map_err(update_io)?;
    if result.len() as u64 > limit {
        return Err("The downloader update exceeds the allowed size".into());
    }
    Ok(result)
}

fn fetch_release(client: &Client, project: &str, version: Option<&str>) -> Result<Release, String> {
    let url = if let Some(version) = version {
        Version::parse(version)?;
        format!("{PYPI}/{project}/{version}/json")
    } else {
        format!("{PYPI}/{project}/json")
    };
    let bytes = fetch_bytes(client, &url, MAX_METADATA)?;
    let release: Release =
        serde_json::from_slice(&bytes).map_err(|_| "Malformed downloader release metadata")?;
    let returned = Version::parse(&release.info.version)?;
    if release.info.name != project
        || version.is_some_and(|version| Version::parse(version) != Ok(returned))
    {
        return Err("PyPI returned an unexpected downloader package or version".into());
    }
    Ok(release)
}

fn ejs_for(release: &Release) -> Result<&str, String> {
    for requirement in release.info.requires_dist.iter().flatten() {
        if let Some(version) = requirement
            .split(';')
            .next()
            .and_then(|text| text.trim().strip_prefix("yt-dlp-ejs=="))
        {
            Version::parse(version)?;
            return Ok(version);
        }
    }
    Err("The update does not specify a compatible EJS version.".into())
}

fn trusted_host(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some("files.pythonhosted.org")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none()
            && url.path().starts_with("/packages/")
    })
}

fn wheel_asset<'a>(release: &'a Release, package: &str) -> Result<&'a ReleaseAsset, String> {
    let name = format!("{package}-{}-py3-none-any.whl", release.info.version);
    release
        .urls
        .iter()
        .find(|asset| {
            asset.filename == name
                && asset.packagetype == "bdist_wheel"
                && !asset.yanked
                && asset.size > 0
                && asset.size <= MAX_WHEEL
                && asset.digests.sha256.len() == 64
                && asset
                    .digests
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                && trusted_host(&asset.url)
                && asset.url.ends_with(&format!("/{name}"))
        })
        .ok_or_else(|| "No verified wheel is available for this downloader release".into())
}

fn fetch_wheel(
    client: &Client,
    asset: &ReleaseAsset,
    package: &str,
    version: &str,
) -> Result<Vec<u8>, String> {
    let bytes = fetch_bytes(client, &asset.url, asset.size)?;
    if bytes.len() as u64 != asset.size
        || !matches_digest(Sha256::digest(&bytes).as_ref(), &asset.digests.sha256)
    {
        return Err("Downloader wheel integrity verification failed".into());
    }
    let mut archive =
        zip::ZipArchive::new(io::Cursor::new(&bytes)).map_err(|_| "Invalid downloader wheel")?;
    let dist = format!("{package}-{version}.dist-info/");
    let data = format!("{package}-{version}.data/");
    let top = format!("{package}/");
    let mut total = 0u64;
    if archive.len() > 8000 {
        return Err("Downloader wheel contains too many files".into());
    }
    for index in 0..archive.len() {
        let item = archive
            .by_index(index)
            .map_err(|_| "Cannot read downloader wheel")?;
        let name = item.name();
        total = total.saturating_add(item.size());
        if total > MAX_WHEEL_CONTENTS
            || !(name.starts_with(&dist) || name.starts_with(&data) || name.starts_with(&top))
            || item.enclosed_name().is_none()
            || name.contains(['\\', ':'])
            || name.split('/').any(|part| part == "..")
        {
            return Err("Downloader wheel contains an unexpected file entry".into());
        }
    }
    for name in [
        format!("{dist}METADATA"),
        format!("{top}__init__.py"),
        format!("{dist}licenses/LICENSE"),
    ] {
        archive
            .by_name(&name)
            .map_err(|_| "Downloader wheel is missing required files")?;
    }
    drop(archive);
    Ok(bytes)
}

fn verify_cached_wheel(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(update_io)?.take(MAX_WHEEL + 1);
    let mut digest = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer).map_err(update_io)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    if matches_digest(digest.finalize().as_ref(), expected) {
        Ok(())
    } else {
        Err("Cached downloader wheel integrity verification failed".into())
    }
}

fn matches_digest(bytes: &[u8], expected: &str) -> bool {
    const HEX: &[u8] = b"0123456789abcdef";
    let (pairs, remainder) = expected.as_bytes().as_chunks::<2>();
    remainder.is_empty()
        && bytes.len() == pairs.len()
        && bytes.iter().zip(pairs).all(|(byte, pair)| {
            HEX[(byte >> 4) as usize] == pair[0].to_ascii_lowercase()
                && HEX[(byte & 15) as usize] == pair[1].to_ascii_lowercase()
        })
}

fn copy_wheel_license(path: PathBuf, destination: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(File::open(path).map_err(update_io)?)
        .map_err(|_| "Invalid downloader wheel")?;
    let path = archive
        .file_names()
        .find(|name| name.ends_with(".dist-info/licenses/LICENSE"))
        .ok_or("Missing downloader wheel license")?
        .to_owned();
    let mut source = archive
        .by_name(&path)
        .map_err(|_| "Cannot read downloader wheel license")?
        .take(1024 * 1024);
    let mut output = File::create(destination).map_err(update_io)?;
    io::copy(&mut source, &mut output).map_err(update_io)?;
    Ok(())
}

fn copy_runtime(source: &Path, destination: &Path) -> Result<(), String> {
    for item in fs::read_dir(source).map_err(update_io)? {
        let item = item.map_err(update_io)?;
        let name = item.file_name();
        if name == WHEELS {
            continue;
        }
        let path = destination.join(name);
        let kind = item.file_type().map_err(update_io)?;
        if kind.is_dir() {
            fs::create_dir(&path).map_err(update_io)?;
            copy_runtime(&item.path(), &path)?;
        } else if kind.is_file() {
            fs::copy(item.path(), path).map_err(update_io)?;
        } else {
            return Err("Bundled downloader runtime contains an unsupported file entry".into());
        }
    }
    Ok(())
}

fn healthcheck(path: &Path, yt: Version, ejs: Version) -> Result<(), String> {
    let code = "from importlib.metadata import version; from importlib.resources import files; from yt_dlp.version import __version__; assert files('yt_dlp_ejs').joinpath('yt').is_dir(); print(__version__); print(version('yt-dlp-ejs'))";
    let mut command = Command::new(path.join(python_name()));
    command
        .args(["-I", "-c", code])
        .current_dir(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(update_io)?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                thread::sleep(Duration::from_millis(30))
            }
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.err().map_or_else(
                    || "Downloader update health check timed out".into(),
                    update_io,
                ));
            }
        }
    };
    let mut output = String::new();
    child
        .stdout
        .take()
        .ok_or("Missing health check output")?
        .take(512)
        .read_to_string(&mut output)
        .map_err(update_io)?;
    let mut lines = output.lines();
    if status.success()
        && lines.next().and_then(|value| Version::parse(value).ok()) == Some(yt)
        && lines.next().and_then(|value| Version::parse(value).ok()) == Some(ejs)
    {
        return Ok(());
    }
    Err("The updated downloader runtime failed its version check".into())
}

fn python_name() -> String {
    format!("python{}", std::env::consts::EXE_SUFFIX)
}

fn update_io(error: io::Error) -> String {
    format!("Downloader update I/O failed: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_three_numeric_fields_and_rejects_path_text() {
        assert_eq!(Version::parse("2026.12.6"), Version::parse("2026.12.06"));
        assert!(Version::parse("2026.12.6").unwrap() > Version::parse("2026.9.15").unwrap());
        assert!(Version::parse("../2026.12.6").is_err());
        assert!(Version::parse("2026.12.6rc1").is_err());
    }

    #[test]
    fn wheel_source_must_be_exact_https_artifact_host() {
        assert!(trusted_host(
            "https://files.pythonhosted.org/packages/example.whl"
        ));
        for url in [
            "http://files.pythonhosted.org/packages/example.whl",
            "https://files.pythonhosted.org.evil.example/packages/example.whl",
            "https://test@files.pythonhosted.org/packages/example.whl",
            "https://files.pythonhosted.org:444/packages/example.whl",
            "https://files.pythonhosted.org/example.whl",
        ] {
            assert!(!trusted_host(url));
        }
    }

    #[test]
    fn pointer_requires_a_valid_cache_entry_and_can_rollback_to_bundled() {
        let temporary = tempfile::tempdir().unwrap();
        let updater = Updater::new(temporary.path(), temporary.path());
        let _guard = updater.lock().unwrap();
        let id = "2026.12.6-0123456789abcdef";
        let runtime = updater.state.join("versions").join(id);
        fs::create_dir_all(&runtime).unwrap();
        updater
            .save_selection(Selection {
                active: Some(id.into()),
                previous: None,
            })
            .unwrap();
        assert!(!updater.can_rollback());
        fs::write(runtime.join(python_name()), []).unwrap();
        assert!(updater.can_rollback());
        assert_eq!(updater.active(), Some(fs::canonicalize(&runtime).unwrap()));
        drop(_guard);
        assert!(updater.rollback().unwrap().is_none());
        assert!(!updater.can_rollback());
        assert!(updater.runtime_path("../versions").is_none());
    }

    #[test]
    #[ignore = "contacts the official PyPI service and requires the prepared downloader runtime"]
    fn official_release_stages_healthy_runtime_and_rolls_back() {
        let resources = Path::new(env!("CARGO_MANIFEST_DIR"));
        let state = tempfile::tempdir().unwrap();
        let updater = Updater::new(resources, state.path());
        let release = updater.check(Some("2000.1.2".into())).unwrap();
        assert!(release.update_available);
        let directory = updater.apply("2026.12.6").unwrap();
        assert_eq!(updater.active(), Some(directory));
        assert!(updater.rollback().unwrap().is_none());
        assert!(updater.active().is_none());
    }
}
