use crate::{
    downloader::{DownloadOptions, Downloader, MediaInfo},
    providers::{Context, Registry},
    storage::{Saved, Settings, now_millis},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};

const MAX_BATCH: usize = 200;
const MAX_JOBS: usize = 1200;
const MAX_GRANTED_PATHS: usize = 12_000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Queued,
    Processing,
    Downloading,
    Converting,
    Completed,
    Failed,
    Cancelled,
}

impl Status {
    pub(crate) fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Job {
    id: u64,
    source: PathBuf,
    name: String,
    target: String,
    pub status: Status,
    progress: Option<f64>,
    output: Option<PathBuf>,
    error: Option<String>,
    created_at: u64,
    finished_at: Option<u64>,
    eta_seconds: Option<u64>,
    #[serde(default)]
    retryable: bool,
    #[serde(default = "conversion_kind")]
    kind: String,
    #[serde(default)]
    speed_bps: Option<f64>,
}

fn conversion_kind() -> String {
    "conversion".into()
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DownloadRequest {
    pub id: u64,
    pub format: String,
    pub max_height: Option<u32>,
    pub mp3_bitrate: Option<u16>,
    pub output_dir: Option<PathBuf>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    source: PathBuf,
    #[serde(default)]
    additional_sources: Vec<PathBuf>,
    target: String,
    category: Option<String>,
    output_dir: Option<PathBuf>,
    collision: Collision,
    #[serde(default)]
    options: Map<String, Value>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Collision {
    Rename,
    Overwrite,
    Skip,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Source {
    path: PathBuf,
    name: String,
    format: Option<&'static str>,
    bytes: Option<u64>,
    has_audio: Option<bool>,
    error: Option<String>,
}

#[derive(Clone)]
struct Work {
    request: Request,
    inputs: Vec<PathBuf>,
    format: &'static str,
    category: &'static str,
    destination: PathBuf,
    download: Option<(String, DownloadOptions)>,
}

struct Entry {
    job: Job,
    work: Option<Work>,
    cancelled: Arc<AtomicBool>,
}

struct State {
    settings: Settings,
    jobs: VecDeque<Entry>,
    allowed_inputs: HashSet<PathBuf>,
    allowed_output: HashSet<PathBuf>,
    next_id: u64,
}

pub(crate) struct Queue {
    pub(crate) registry: Registry,
    state: Mutex<State>,
    store: PathBuf,
    app: Option<AppHandle>,
    downloader: Arc<Downloader>,
}

impl Queue {
    pub(crate) fn new(
        registry: Registry,
        store: PathBuf,
        app: Option<AppHandle>,
        downloader: Arc<Downloader>,
    ) -> Arc<Self> {
        let mut saved = Saved::load(&store);
        let mut allowed_output = HashSet::new();
        if let Some(path) = &saved.settings.output_dir {
            if let Ok(directory) = canonical_dir(path) {
                allowed_output.insert(directory.clone());
                saved.settings.output_dir = Some(directory);
            } else {
                saved.settings.output_dir = None;
            }
        }
        if let Some(path) = &saved.settings.download_dir {
            if let Ok(directory) = canonical_dir(path) {
                allowed_output.insert(directory.clone());
                saved.settings.download_dir = Some(directory);
            } else {
                saved.settings.download_dir = None;
            }
        }
        let next_id = saved
            .history
            .iter()
            .map(|job| job.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let jobs = saved
            .history
            .into_iter()
            .map(|mut job| {
                job.retryable = false;
                Entry {
                    job,
                    work: None,
                    cancelled: Arc::default(),
                }
            })
            .collect();
        Arc::new(Self {
            registry,
            store,
            app,
            downloader,
            state: Mutex::new(State {
                settings: saved.settings,
                jobs,
                next_id,
                allowed_output,
                allowed_inputs: HashSet::new(),
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    pub(crate) fn jobs(&self) -> Vec<Job> {
        self.snapshot(&self.lock())
    }

    fn snapshot(&self, state: &State) -> Vec<Job> {
        state.jobs.iter().map(|entry| entry.job.clone()).collect()
    }

    fn emit(&self, state: &State) {
        if let Some(app) = &self.app {
            let _ = app.emit("jobs-changed", self.snapshot(state));
        }
    }

    fn persist(&self, state: &State) -> io::Result<()> {
        let mut history: Vec<_> = state
            .jobs
            .iter()
            .filter(|entry| entry.job.status.is_terminal())
            .map(|entry| entry.job.clone())
            .collect();
        history.sort_by_key(|job| std::cmp::Reverse(job.finished_at));
        history.truncate(state.settings.history_limit);
        Saved {
            settings: state.settings.clone(),
            history,
        }
        .write(&self.store)
    }

    pub(crate) fn save(self: &Arc<Self>, mut settings: Settings) -> Result<Settings, String> {
        settings.validate()?;
        let mut state = self.lock();
        if let Some(path) = &settings.output_dir {
            let directory = canonical_dir(path)?;
            if !state.allowed_output.contains(&directory) {
                return Err("Choose the output folder using the system dialog.".into());
            }
            settings.output_dir = Some(directory);
        }
        if let Some(path) = &settings.download_dir {
            let directory = canonical_dir(path)?;
            if !state.allowed_output.contains(&directory) {
                return Err("Choose the download folder using the system dialog.".into());
            }
            settings.download_dir = Some(directory);
        }
        let old = std::mem::replace(&mut state.settings, settings.clone());
        if let Err(error) = self.persist(&state) {
            state.settings = old;
            return Err(format!("Settings could not be saved. {error}"));
        }
        drop(state);
        self.pump();
        Ok(settings)
    }

    pub(crate) fn grant_inputs(&self, paths: &[PathBuf]) {
        let resolved: Vec<_> = paths
            .iter()
            .take(MAX_BATCH)
            .filter_map(|path| fs::canonicalize(path).ok())
            .collect();
        let mut state = self.lock();
        if state.allowed_inputs.len() + resolved.len() > MAX_GRANTED_PATHS {
            state.allowed_inputs.clear();
        }
        state.allowed_inputs.extend(resolved);
    }

    pub(crate) fn grant_output(&self, path: &Path) -> Result<PathBuf, String> {
        let directory = canonical_dir(path)?;
        self.lock().allowed_output.insert(directory.clone());
        Ok(directory)
    }

    fn allowed_input(&self, path: &Path) -> Result<PathBuf, String> {
        let path =
            fs::canonicalize(path).map_err(|error| format!("Cannot access the source. {error}"))?;
        if !self.lock().allowed_inputs.contains(&path) {
            return Err(
                "Select the file using the system dialog or drop it onto ConverterLab.".into(),
            );
        }
        Ok(path)
    }

    pub(crate) fn inspect(&self, paths: Vec<PathBuf>) -> Vec<Source> {
        paths
            .into_iter()
            .take(MAX_BATCH)
            .map(|path| {
                let name = display_name(&path);
                match self.allowed_input(&path) {
                    Ok(source) => {
                        let bytes = fs::metadata(&source)
                            .ok()
                            .filter(fs::Metadata::is_file)
                            .map(|meta| meta.len());
                        let (format, has_audio) = self.registry.detect(&source);
                        let format = format.or(bytes.map(|_| "file"));
                        let error = format
                            .is_none()
                            .then(|| "This source is not a file or folder.".into());
                        Source {
                            path,
                            name,
                            format,
                            bytes,
                            has_audio,
                            error,
                        }
                    }
                    Err(error) => Source {
                        path,
                        name,
                        format: None,
                        bytes: None,
                        has_audio: None,
                        error: Some(error),
                    },
                }
            })
            .collect()
    }

    pub(crate) fn inspect_archive(
        &self,
        path: &Path,
    ) -> Result<Vec<crate::providers::ArchiveEntry>, String> {
        let path = self.allowed_input(path)?;
        let format = self.registry.detect(&path).0.unwrap_or("file");
        self.registry.inspect_archive(&path, format)
    }

    fn make_work(&self, mut request: Request, settings: &Settings) -> Result<Work, String> {
        if request.additional_sources.len() >= MAX_BATCH {
            return Err("An archive can contain up to 200 selected roots.".into());
        }
        let source = self.allowed_input(&request.source)?;
        let mut inputs = vec![source.clone()];
        for path in &request.additional_sources {
            inputs.push(self.allowed_input(path)?);
        }
        let (actual, has_audio) = self.registry.detect(&source);
        let actual = actual.unwrap_or("file");
        let format = if inputs.len() > 1 {
            if !matches!(
                request.target.as_str(),
                "zip" | "tar" | "tar.gz" | "tar.bz2" | "tar.xz"
            ) {
                return Err("Choose a container archive for multiple sources.".into());
            }
            "file"
        } else {
            actual
        };
        let capability = self
            .registry
            .capability_for(format, &request.target, request.category.as_deref())
            .or_else(|| {
                (format != "folder" && source.is_file())
                    .then(|| {
                        self.registry.capability_for(
                            "file",
                            &request.target,
                            request.category.as_deref(),
                        )
                    })
                    .flatten()
            })
            .ok_or_else(|| {
                format!(
                    "Conversion from {format} to {} is unavailable.",
                    request.target
                )
            })?;
        if capability.category == "audio" && has_audio == Some(false) {
            return Err("This source has no audio track.".into());
        }
        for (key, value) in &request.options {
            let setting = capability
                .settings
                .iter()
                .find(|setting| setting.contains(key))
                .ok_or_else(|| {
                    format!("The selected format does not support the setting {key}.")
                })?;
            setting.validate(value)?;
        }
        for (key, value) in [
            ("preset", Value::from(settings.preset.clone())),
            (
                "preserveMetadata",
                Value::from(settings.metadata == "preserve"),
            ),
        ] {
            if capability
                .settings
                .iter()
                .any(|setting| setting.contains(key))
            {
                request.options.entry(key).or_insert(value);
            }
        }
        let destination = if let Some(path) = &request.output_dir {
            let directory = canonical_dir(path)?;
            if !self.lock().allowed_output.contains(&directory) {
                return Err("Choose the output folder using the system dialog.".into());
            }
            directory
        } else {
            source
                .parent()
                .ok_or("The source has no parent directory. Choose an output folder.")?
                .to_path_buf()
        };
        if inputs
            .iter()
            .any(|path| path.is_dir() && destination.starts_with(path))
        {
            return Err("Choose an output folder outside the input folder.".into());
        }
        Ok(Work {
            request,
            inputs,
            format,
            category: capability.category,
            destination,
            download: None,
        })
    }

    pub(crate) fn enqueue_downloads(
        self: &Arc<Self>,
        requests: Vec<(DownloadRequest, String, MediaInfo)>,
    ) -> Result<Vec<Job>, String> {
        if requests.is_empty() || requests.len() > MAX_BATCH {
            return Err("Select between 1 and 200 downloads.".into());
        }
        let settings = self.settings();
        let mut entries = Vec::new();
        for (request, url, info) in requests {
            if !info.formats.contains(&request.format) {
                return Err("The selected output format is unavailable for this source.".into());
            }
            if request
                .max_height
                .is_some_and(|height| !info.resolutions.contains(&height))
            {
                return Err("The selected resolution is unavailable for this source.".into());
            }
            if request
                .mp3_bitrate
                .is_some_and(|rate| ![128, 192, 256, 320].contains(&rate))
            {
                return Err("Invalid MP3 bitrate.".into());
            }
            let directory = request
                .output_dir
                .or_else(|| settings.download_dir.clone())
                .ok_or("Choose a download folder.")?;
            let directory = canonical_dir(&directory)?;
            if !self.lock().allowed_output.contains(&directory) {
                return Err("Choose the download folder using the system dialog.".into());
            }
            let safe_name: String = info
                .title
                .chars()
                .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
                .take(100)
                .collect();
            let safe_name = safe_name.trim_matches([' ', '.']);
            let safe_name = if safe_name.is_empty() {
                "media"
            } else {
                safe_name
            };
            let source = PathBuf::from(safe_name);
            let options = DownloadOptions {
                format: request.format.clone(),
                max_height: request.max_height,
                mp3_bitrate: request.mp3_bitrate,
            };
            let work = Work {
                request: Request {
                    source: source.clone(),
                    additional_sources: vec![],
                    target: request.format,
                    category: None,
                    output_dir: Some(directory.clone()),
                    collision: Collision::Rename,
                    options: Map::new(),
                },
                inputs: vec![source.clone()],
                format: "download",
                category: "download",
                destination: directory,
                download: Some((url, options)),
            };
            entries.push((work, source));
        }
        let mut state = self.lock();
        if state
            .jobs
            .iter()
            .filter(|entry| !entry.job.status.is_terminal())
            .count()
            + entries.len()
            > MAX_JOBS
        {
            return Err("The queue is full.".into());
        }
        for (work, source) in entries.into_iter().rev() {
            let id = state.next_id;
            state.next_id = state
                .next_id
                .checked_add(1)
                .ok_or("Job identifiers exhausted.")?;
            state.jobs.push_front(Entry {
                job: Job {
                    id,
                    name: display_name(&source),
                    source,
                    target: work.request.target.clone(),
                    status: Status::Queued,
                    progress: None,
                    output: None,
                    error: None,
                    created_at: now_millis(),
                    finished_at: None,
                    eta_seconds: None,
                    retryable: false,
                    kind: "download".into(),
                    speed_bps: None,
                },
                work: Some(work),
                cancelled: Arc::default(),
            });
        }
        self.emit(&state);
        drop(state);
        self.pump();
        Ok(self.jobs())
    }

    pub(crate) fn enqueue(self: &Arc<Self>, requests: Vec<Request>) -> Result<Vec<Job>, String> {
        if requests.is_empty() || requests.len() > MAX_BATCH {
            return Err("Select between 1 and 200 conversions.".into());
        }
        let settings = self.settings();
        let work: Vec<_> = requests
            .into_iter()
            .map(|request| self.make_work(request, &settings))
            .collect::<Result<_, _>>()?;
        let mut state = self.lock();
        if state
            .jobs
            .iter()
            .filter(|entry| !entry.job.status.is_terminal())
            .count()
            + work.len()
            > MAX_JOBS
        {
            return Err("The queue is full. Wait for a conversion to finish.".into());
        }
        while state.jobs.len() + work.len() > MAX_JOBS {
            let Some(position) = state
                .jobs
                .iter()
                .rposition(|entry| entry.job.status.is_terminal())
            else {
                break;
            };
            state.jobs.remove(position);
        }
        for work in work.into_iter().rev() {
            let id = state.next_id;
            state.next_id = state
                .next_id
                .checked_add(1)
                .ok_or("The queue has exhausted its job identifiers.")?;
            let source = work.request.source.clone();
            let name = if work.inputs.len() == 1 {
                display_name(&source)
            } else {
                format!("{} sources", work.inputs.len())
            };
            state.jobs.push_front(Entry {
                job: Job {
                    id,
                    source,
                    name,
                    target: work.request.target.clone(),
                    status: Status::Queued,
                    progress: None,
                    output: None,
                    error: None,
                    created_at: now_millis(),
                    finished_at: None,
                    eta_seconds: None,
                    retryable: false,
                    kind: "conversion".into(),
                    speed_bps: None,
                },
                work: Some(work),
                cancelled: Arc::default(),
            });
        }
        self.emit(&state);
        drop(state);
        self.pump();
        Ok(self.jobs())
    }

    fn pump(self: &Arc<Self>) {
        let dispatch = {
            let mut state = self.lock();
            let mut conversion_slots = state.settings.concurrency.saturating_sub(
                state
                    .jobs
                    .iter()
                    .filter(|entry| entry.job.status == Status::Processing)
                    .count(),
            );
            let mut download_slots = state.settings.download_concurrency.saturating_sub(
                state
                    .jobs
                    .iter()
                    .filter(|entry| {
                        matches!(entry.job.status, Status::Downloading | Status::Converting)
                    })
                    .count(),
            );
            let dispatch: Vec<_> = state
                .jobs
                .iter_mut()
                .rev()
                .filter(|entry| entry.job.status == Status::Queued)
                .filter_map(|entry| {
                    if entry.job.kind == "download" {
                        if download_slots == 0 {
                            return None;
                        }
                        download_slots -= 1;
                        entry.job.status = Status::Downloading;
                    } else {
                        if conversion_slots == 0 {
                            return None;
                        }
                        conversion_slots -= 1;
                        entry.job.status = Status::Processing;
                    }
                    Some((
                        entry.job.id,
                        entry.work.clone()?,
                        Arc::clone(&entry.cancelled),
                    ))
                })
                .collect();
            if !dispatch.is_empty() {
                self.emit(&state);
            }
            dispatch
        };
        for (id, work, cancelled) in dispatch {
            let queue = Arc::clone(self);
            let start = std::thread::Builder::new()
                .name(format!("conversion-{id}"))
                .spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        queue.prepare(id, &work, &cancelled)
                    }))
                    .unwrap_or_else(|_| Err("The conversion engine stopped unexpectedly.".into()));
                    queue.finish(id, result);
                });
            if let Err(error) = start {
                self.finish(
                    id,
                    Err(format!("Cannot start the conversion worker. {error}")),
                );
            }
        }
    }

    fn prepare(&self, id: u64, work: &Work, cancelled: &AtomicBool) -> Result<Prepared, String> {
        let disk = fs2::available_space(&work.destination).ok();
        if disk.is_some_and(|bytes| bytes < 16 * 1024 * 1024) {
            return Err("The output drive has less than 16 MiB of free space.".into());
        }
        let temporary = if work.request.target == "folder" {
            Prepared::Folder(
                tempfile::Builder::new()
                    .prefix(".converterlab-")
                    .tempdir_in(&work.destination)
                    .map_err(display_io)?,
            )
        } else {
            Prepared::File(
                tempfile::Builder::new()
                    .prefix(".converterlab-")
                    .suffix(&format!(".{}", work.request.target))
                    .tempfile_in(&work.destination)
                    .map_err(display_io)?,
            )
        };
        let started = Instant::now();
        let last = std::cell::Cell::new(None::<Instant>);
        let report = |fraction| {
            let now = Instant::now();
            if last
                .get()
                .is_some_and(|time| now.duration_since(time) < Duration::from_millis(200))
            {
                return;
            }
            last.set(Some(now));
            let mut state = self.lock();
            if let Some(entry) = state.jobs.iter_mut().find(|entry| entry.job.id == id) {
                if entry
                    .job
                    .progress
                    .is_some_and(|previous| previous >= fraction)
                {
                    return;
                }
                entry.job.progress = Some(fraction);
                let elapsed = started.elapsed().as_secs_f64();
                entry.job.eta_seconds = (fraction >= 0.05 && elapsed >= 2.0)
                    .then(|| (elapsed * (1.0 - fraction) / fraction).round() as u64);
                self.emit(&state);
            }
        };
        if let Some((url, options)) = &work.download {
            let report_download = |progress: crate::downloader::Progress| {
                let mut state = self.lock();
                if let Some(entry) = state.jobs.iter_mut().find(|entry| entry.job.id == id) {
                    entry.job.status = if progress.converting {
                        Status::Converting
                    } else {
                        Status::Downloading
                    };
                    entry.job.progress = progress
                        .fraction
                        .filter(|fraction| fraction.is_finite())
                        .map(|fraction| fraction.clamp(0.0, 0.99));
                    entry.job.speed_bps = progress
                        .bytes_per_second
                        .filter(|value| value.is_finite() && *value >= 0.0);
                    entry.job.eta_seconds = progress
                        .eta_seconds
                        .filter(|value| value.is_finite() && *value >= 0.0)
                        .map(|value| value as u64);
                    self.emit(&state);
                }
            };
            self.downloader.download(
                url,
                options,
                temporary.path(),
                cancelled,
                &report_download,
            )?;
            if cancelled.load(Ordering::Acquire) {
                return Err("Conversion cancelled.".into());
            }
            return Ok(temporary);
        }
        let context = Context {
            source: &work.inputs[0],
            destination: temporary.path(),
            input: work.format,
            output: &work.request.target,
            options: &work.request.options,
            cancelled,
            report: &report,
        };
        context.check_cancelled()?;
        if work.inputs.len() > 1 {
            self.registry.archive_many(&context, &work.inputs)?;
        } else {
            self.registry.convert(work.category, &context)?;
        }
        context.check_cancelled()?;
        if let Prepared::File(file) = &temporary {
            file.as_file().sync_all().map_err(display_io)?;
        }
        Ok(temporary)
    }

    fn finish(self: &Arc<Self>, id: u64, result: Result<Prepared, String>) {
        let mut state = self.lock();
        let Some(index) = state.jobs.iter().position(|entry| entry.job.id == id) else {
            return;
        };
        let cancelled = state.jobs[index].cancelled.load(Ordering::Acquire);
        let final_result = if cancelled {
            drop(result);
            None
        } else {
            Some(result.and_then(|file| {
                let work = state.jobs[index]
                    .work
                    .as_ref()
                    .ok_or("Request is missing.")?;
                file.commit(work, |path| {
                    is_protected(path, &state.allowed_inputs, &state.jobs)
                })
            }))
        };
        let entry = &mut state.jobs[index];
        match final_result {
            None => entry.job.status = Status::Cancelled,
            Some(Ok(path)) => {
                entry.job.output = Some(path);
                entry.job.status = Status::Completed;
                entry.job.progress = Some(1.0);
                entry.work = None;
            }
            Some(Err(message)) => {
                entry.job.status = Status::Failed;
                entry.job.error = Some(message);
            }
        }
        entry.job.eta_seconds = None;
        entry.job.speed_bps = None;
        entry.job.finished_at = Some(now_millis());
        entry.job.retryable = entry.work.is_some();
        if let Err(error) = self.persist(&state) {
            eprintln!("ConverterLab could not save local history: {error}");
        }
        self.emit(&state);
        drop(state);
        self.pump();
    }

    pub(crate) fn action(
        self: &Arc<Self>,
        action: &str,
        id: Option<u64>,
    ) -> Result<Vec<Job>, String> {
        let mut state = self.lock();
        if action == "clearHistory" {
            let backup = std::mem::take(&mut state.jobs);
            let (running, finished): (VecDeque<_>, VecDeque<_>) = backup
                .into_iter()
                .partition(|entry| !entry.job.status.is_terminal());
            state.jobs = running;
            if let Err(error) = self.persist(&state) {
                state.jobs.extend(finished);
                return Err(format!("History could not be cleared. {error}"));
            }
        } else if action == "cancelAll" {
            state.jobs.iter_mut().for_each(cancel_entry);
            self.persist(&state).map_err(display_io)?;
        } else {
            let index = state
                .jobs
                .iter()
                .position(|entry| Some(entry.job.id) == id)
                .ok_or("The job no longer exists.")?;
            let entry = &mut state.jobs[index];
            match action {
                "cancel" => {
                    cancel_entry(entry);
                    self.persist(&state).map_err(display_io)?;
                }
                "retry" if entry.job.retryable && entry.work.is_some() => {
                    entry.cancelled = Arc::default();
                    entry.job.status = Status::Queued;
                    entry.job.progress = None;
                    entry.job.error = None;
                    entry.job.finished_at = None;
                    entry.job.retryable = false;
                    self.persist(&state).map_err(display_io)?;
                }
                "remove" if entry.job.status == Status::Queued => {
                    state.jobs.remove(index);
                }
                "open" | "openFolder" if entry.job.status == Status::Completed => {
                    let output = entry.job.output.as_ref().ok_or("The job has no output.")?;
                    let mut location = output.clone();
                    if action == "openFolder" && !location.is_dir() {
                        location.pop();
                    }
                    if !location.exists() {
                        return Err("The output has moved or been removed.".into());
                    }
                    drop(state);
                    open::that_detached(location).map_err(display_io)?;
                    return Ok(self.jobs());
                }
                _ => return Err("This action is unavailable for the current job state.".into()),
            }
        }
        self.emit(&state);
        drop(state);
        self.pump();
        Ok(self.jobs())
    }
}

fn cancel_entry(entry: &mut Entry) {
    if entry.job.status.is_terminal() {
        return;
    }
    entry.cancelled.store(true, Ordering::Release);
    if entry.job.status == Status::Queued {
        entry.job.status = Status::Cancelled;
        entry.job.finished_at = Some(now_millis());
        entry.job.retryable = entry.work.is_some();
    }
}

enum Prepared {
    File(tempfile::NamedTempFile),
    Folder(tempfile::TempDir),
}

impl Prepared {
    fn path(&self) -> &Path {
        match self {
            Self::File(file) => file.path(),
            Self::Folder(folder) => folder.path(),
        }
    }

    fn commit(mut self, work: &Work, protected: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
        let stem = if work.inputs.len() > 1 {
            "bundle".into()
        } else {
            output_stem(&work.inputs[0], work.format)
        };
        let suffix = if work.request.target == "folder" {
            String::new()
        } else {
            format!(".{}", work.request.target)
        };
        for index in 0..10_000 {
            let name = if index == 0 {
                format!("{stem}{suffix}")
            } else {
                format!("{stem} ({index}){suffix}")
            };
            let target = work.destination.join(name);
            if protected(&target) {
                if work.request.collision == Collision::Rename {
                    continue;
                }
                return Err(
                    "The destination is a selected source file. Choose a new name or folder."
                        .into(),
                );
            }
            let occupied = fs::symlink_metadata(&target).is_ok();
            if occupied && work.request.collision != Collision::Overwrite {
                if work.request.collision == Collision::Rename {
                    continue;
                }
                return Err(
                    "The destination already exists. The original destination was kept.".into(),
                );
            }
            match self {
                Self::File(file) if work.request.collision == Collision::Overwrite => {
                    if occupied
                        && fs::symlink_metadata(&target)
                            .is_ok_and(|meta| !meta.file_type().is_file())
                    {
                        return Err("Only an existing regular file can be replaced.".into());
                    }
                    file.persist(&target).map_err(display_io)?;
                    return Ok(target);
                }
                Self::File(file) => match file.persist_noclobber(&target) {
                    Ok(_) => return Ok(target),
                    Err(error)
                        if error.error.kind() == io::ErrorKind::AlreadyExists
                            && work.request.collision == Collision::Rename =>
                    {
                        self = Self::File(error.file);
                    }
                    Err(error) => return Err(display_io(error)),
                },
                Self::Folder(ref folder) => {
                    if occupied {
                        return Err("Extraction cannot replace an existing directory.".into());
                    }
                    match fs::rename(folder.path(), &target) {
                        Ok(()) => return Ok(target),
                        Err(error)
                            if error.kind() == io::ErrorKind::AlreadyExists
                                && work.request.collision == Collision::Rename => {}
                        Err(error) => return Err(display_io(error)),
                    }
                }
            }
        }
        Err("No unique destination was available.".into())
    }
}

fn is_protected(path: &Path, inputs: &HashSet<PathBuf>, jobs: &VecDeque<Entry>) -> bool {
    fs::canonicalize(path).is_ok_and(|target| {
        inputs.contains(&target)
            || jobs.iter().any(|entry| {
                entry
                    .work
                    .as_ref()
                    .is_some_and(|work| work.inputs.contains(&target))
            })
    })
}

fn output_stem(path: &Path, format: &str) -> String {
    let name = display_name(path);
    if path.is_dir() {
        return name;
    }
    if matches!(format, "tar.gz" | "tar.bz2" | "tar.xz") && name.len() > format.len() + 1 {
        return name[..name.len() - format.len() - 1].to_owned();
    }
    path.file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("converted")
        .to_owned()
}

fn canonical_dir(path: &Path) -> Result<PathBuf, String> {
    let path = fs::canonicalize(path).map_err(display_io)?;
    if path.is_dir() {
        Ok(path)
    } else {
        Err("Choose an existing folder.".into())
    }
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn display_io(error: impl std::fmt::Display) -> String {
    format!("File operation failed. {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(source: PathBuf, collision: Collision) -> Request {
        Request {
            source,
            additional_sources: Vec::new(),
            target: "json".into(),
            category: None,
            output_dir: None,
            collision,
            options: Map::new(),
        }
    }

    fn queue(directory: &Path) -> Arc<Queue> {
        Queue::new(
            Registry::discover(None),
            directory.join("settings.json"),
            None,
            Arc::new(Downloader::discover(None, directory)),
        )
    }

    fn wait(queue: &Queue) -> Vec<Job> {
        let limit = Instant::now() + Duration::from_secs(15);
        loop {
            let state = queue.jobs();
            if state.iter().all(|job| job.status.is_terminal()) {
                return state;
            }
            assert!(Instant::now() < limit, "jobs did not settle");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn concurrent_batch_keeps_unicode_original_and_duplicate_names() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("ölçü.json");
        fs::write(&source, r#"{"n":42}"#).unwrap();
        let queue = queue(directory.path());
        queue.grant_inputs(std::slice::from_ref(&source));
        let requests = vec![request(source.clone(), Collision::Rename); 2];
        queue.enqueue(requests).unwrap();
        let jobs = wait(&queue);
        assert_eq!(jobs.len(), 2);
        let outputs: HashSet<_> = jobs
            .iter()
            .map(|job| {
                assert_eq!(job.status, Status::Completed, "{:?}", job.error);
                let result = job.output.clone().unwrap();
                let parsed: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
                assert_eq!(parsed["n"], 42);
                result
            })
            .collect();
        assert_eq!(outputs.len(), 2);
        assert_eq!(fs::read_to_string(&source).unwrap(), r#"{"n":42}"#);
        assert_eq!(Saved::load(&queue.store).history.len(), 2);
    }

    #[test]
    fn overwrite_never_replaces_a_source_and_corrupt_output_is_removed() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("raw.json");
        fs::write(&source, "[]").unwrap();
        let corrupt = directory.path().join("corrupt.json");
        fs::write(&corrupt, "]").unwrap();
        let queue = queue(directory.path());
        queue.grant_inputs(&[source.clone(), corrupt.clone()]);
        queue
            .enqueue(vec![
                request(source.clone(), Collision::Overwrite),
                request(corrupt, Collision::Rename),
            ])
            .unwrap();
        let jobs = wait(&queue);
        assert!(
            jobs.iter()
                .all(|job| job.status == Status::Failed && job.retryable && job.output.is_none())
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "[]");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 3);
    }

    #[test]
    fn grants_and_registry_reject_unsupported_requests() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sample.json");
        fs::write(&source, "{}").unwrap();
        let queue = queue(directory.path());
        assert!(
            queue
                .enqueue(vec![request(source.clone(), Collision::Rename)])
                .is_err()
        );
        queue.grant_inputs(std::slice::from_ref(&source));
        let mut unsupported = request(source, Collision::Rename);
        unsupported.target = "image-not-registered".into();
        assert!(queue.enqueue(vec![unsupported]).is_err());
        assert!(queue.jobs().is_empty());
        assert!(queue.registry.capability_for("png", "jpeg", None).is_some());
        assert!(queue.registry.capability_for("png", "svg", None).is_none());
    }

    #[test]
    fn cancellation_before_finalization_discards_a_prepared_file() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sample.json");
        fs::write(&source, "{}").unwrap();
        let queue = queue(directory.path());
        queue.grant_inputs(std::slice::from_ref(&source));
        let work = queue
            .make_work(
                request(source.clone(), Collision::Rename),
                &queue.settings(),
            )
            .unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut state = queue.lock();
        state.jobs.push_back(Entry {
            job: Job {
                id: 8,
                source,
                name: "sample.json".into(),
                target: "json".into(),
                status: Status::Processing,
                progress: None,
                output: None,
                error: None,
                created_at: now_millis(),
                finished_at: None,
                eta_seconds: None,
                retryable: false,
                kind: "conversion".into(),
                speed_bps: None,
            },
            work: Some(work.clone()),
            cancelled: Arc::clone(&cancelled),
        });
        drop(state);
        let prepared = queue.prepare(8, &work, &cancelled).unwrap();
        let temporary = prepared.path().to_path_buf();
        let result = queue.action("cancel", Some(8)).unwrap();
        assert_eq!(result[0].status, Status::Processing);
        queue.finish(8, Ok(prepared));
        let job = &queue.jobs()[0];
        assert_eq!(job.status, Status::Cancelled);
        assert!(job.output.is_none());
        assert!(!temporary.exists());
    }
}
