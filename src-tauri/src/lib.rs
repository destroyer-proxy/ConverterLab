mod downloader;
mod engine_update;
mod network_proxy;
mod providers;
mod queue;
mod storage;

use providers::{ArchiveEntry, Capability, Registry};
use queue::{DownloadRequest, Job, Queue, Request, Source};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use storage::Settings;
use tauri::{AppHandle, DragDropEvent, Manager, State, WebviewEvent};
use tauri_plugin_dialog::DialogExt;

struct Desktop {
    queue: Arc<Queue>,
    startup_paths: Vec<PathBuf>,
    downloader: Arc<downloader::Downloader>,
    analyses: Mutex<HashMap<u64, (String, downloader::MediaInfo)>>,
    next_analysis: std::sync::atomic::AtomicU64,
    updater: Arc<engine_update::Updater>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadStatusResponse {
    #[serde(flatten)]
    status: downloader::DownloadStatus,
    can_rollback: bool,
}

#[derive(Serialize)]
struct DownloadUpdateResponse {
    version: String,
    installed: Option<String>,
    available: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Analyzed {
    id: u64,
    #[serde(flatten)]
    info: downloader::MediaInfo,
}

#[tauri::command]
async fn download_status(desktop: State<'_, Desktop>) -> Result<DownloadStatusResponse, String> {
    let downloader = Arc::clone(&desktop.downloader);
    let updater = Arc::clone(&desktop.updater);
    background(move || {
        Ok(DownloadStatusResponse {
            status: downloader.status(),
            can_rollback: updater.can_rollback(),
        })
    })
    .await
}

#[tauri::command]
async fn check_download_update(
    desktop: State<'_, Desktop>,
) -> Result<DownloadUpdateResponse, String> {
    let downloader = Arc::clone(&desktop.downloader);
    let updater = Arc::clone(&desktop.updater);
    background(move || {
        let found = updater.check(downloader.status().version)?;
        Ok(DownloadUpdateResponse {
            version: found.available,
            installed: found.installed,
            available: found.update_available,
        })
    })
    .await
}

#[tauri::command]
async fn apply_download_update(
    desktop: State<'_, Desktop>,
    version: String,
) -> Result<DownloadStatusResponse, String> {
    let downloader = Arc::clone(&desktop.downloader);
    let updater = Arc::clone(&desktop.updater);
    background(move || {
        let path = updater.apply(&version)?;
        downloader.set_override(Some(path));
        Ok(DownloadStatusResponse {
            status: downloader.status(),
            can_rollback: updater.can_rollback(),
        })
    })
    .await
}

#[tauri::command]
async fn rollback_download_engine(
    desktop: State<'_, Desktop>,
) -> Result<DownloadStatusResponse, String> {
    let downloader = Arc::clone(&desktop.downloader);
    let updater = Arc::clone(&desktop.updater);
    background(move || {
        downloader.set_override(updater.rollback()?);
        Ok(DownloadStatusResponse {
            status: downloader.status(),
            can_rollback: updater.can_rollback(),
        })
    })
    .await
}

#[tauri::command]
async fn analyze_url(desktop: State<'_, Desktop>, url: String) -> Result<Analyzed, String> {
    let downloader = Arc::clone(&desktop.downloader);
    let validated = background(move || {
        let valid = downloader::validated_url(&url)?;
        let info = downloader.analyze(&valid)?;
        Ok((valid, info))
    })
    .await?;
    let id = desktop
        .next_analysis
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut analyses = desktop
        .analyses
        .lock()
        .map_err(|_| "Analysis cache unavailable.")?;
    if analyses.len() >= 200 {
        analyses.clear();
    }
    analyses.insert(id, validated.clone());
    Ok(Analyzed {
        id,
        info: validated.1,
    })
}

#[tauri::command]
async fn enqueue_downloads(
    desktop: State<'_, Desktop>,
    requests: Vec<DownloadRequest>,
) -> Result<Vec<Job>, String> {
    let analyzed = {
        let analyses = desktop
            .analyses
            .lock()
            .map_err(|_| "Analysis cache unavailable.")?;
        requests
            .into_iter()
            .map(|request| {
                let (url, info) = analyses
                    .get(&request.id)
                    .cloned()
                    .ok_or("Analyze the URL again.")?;
                Ok((request, url, info))
            })
            .collect::<Result<Vec<_>, String>>()?
    };
    let queue = Arc::clone(&desktop.queue);
    background(move || queue.enqueue_downloads(analyzed)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    capabilities: Vec<Capability>,
    settings: Settings,
    jobs: Vec<Job>,
    startup_paths: Vec<PathBuf>,
    media_available: bool,
    document_engine: bool,
}

#[tauri::command]
fn bootstrap(desktop: State<'_, Desktop>) -> Bootstrap {
    Bootstrap {
        capabilities: desktop.queue.registry.capabilities.clone(),
        settings: desktop.queue.settings(),
        jobs: desktop.queue.jobs(),
        startup_paths: desktop.startup_paths.clone(),
        media_available: desktop.queue.registry.media_available(),
        document_engine: false,
    }
}

async fn background<T, F>(action: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(action)
        .await
        .map_err(|error| format!("The desktop operation could not finish. {error}"))?
}

#[tauri::command]
async fn choose_inputs(
    app: AppHandle,
    desktop: State<'_, Desktop>,
    folders: bool,
) -> Result<Vec<PathBuf>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || {
        let mut picker = app.dialog().file();
        if let Some(window) = app.get_webview_window("main") {
            picker = picker.set_parent(&window);
        }
        let selected = if folders {
            picker.blocking_pick_folders()
        } else {
            picker.blocking_pick_files()
        };
        let paths: Vec<_> = selected
            .unwrap_or_default()
            .into_iter()
            .take(200)
            .filter_map(|path| path.into_path().ok())
            .collect();
        queue.grant_inputs(&paths);
        Ok(paths)
    })
    .await
}

#[tauri::command]
async fn choose_output(
    app: AppHandle,
    desktop: State<'_, Desktop>,
) -> Result<Option<PathBuf>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || {
        let mut picker = app.dialog().file();
        if let Some(window) = app.get_webview_window("main") {
            picker = picker.set_parent(&window);
        }
        picker
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
            .map(|path| queue.grant_output(&path).map(|_| path))
            .transpose()
    })
    .await
}

#[tauri::command]
async fn inspect_inputs(
    desktop: State<'_, Desktop>,
    paths: Vec<PathBuf>,
) -> Result<Vec<Source>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || Ok(queue.inspect(paths))).await
}

#[tauri::command]
async fn inspect_archive(
    desktop: State<'_, Desktop>,
    path: PathBuf,
) -> Result<Vec<ArchiveEntry>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || queue.inspect_archive(&path)).await
}

#[tauri::command]
async fn enqueue(desktop: State<'_, Desktop>, requests: Vec<Request>) -> Result<Vec<Job>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || queue.enqueue(requests)).await
}

#[tauri::command]
async fn job_action(
    desktop: State<'_, Desktop>,
    action: String,
    id: Option<u64>,
) -> Result<Vec<Job>, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || queue.action(&action, id)).await
}

#[tauri::command]
async fn save_settings(
    desktop: State<'_, Desktop>,
    settings: Settings,
) -> Result<Settings, String> {
    let queue = Arc::clone(&desktop.queue);
    background(move || queue.save(settings)).await
}

#[tauri::command]
async fn reset_settings(desktop: State<'_, Desktop>) -> Result<Settings, String> {
    save_settings(desktop, Settings::default()).await
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let resource_dir = app.path().resource_dir().ok();
            let portable_dir = std::env::current_exe()
                .ok()
                .and_then(|file| file.parent().map(PathBuf::from))
                .filter(|directory| directory.join("ConverterLab.portable").is_file());
            let store = match portable_dir {
                Some(directory) => directory.join("data").join("settings.json"),
                None => app.path().app_local_data_dir()?.join("settings.json"),
            };
            let root = resource_dir
                .clone()
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
            let updater = Arc::new(engine_update::Updater::new(
                &root,
                store.parent().unwrap_or(std::path::Path::new(".")),
            ));
            let downloader = Arc::new(downloader::Downloader::discover(
                resource_dir.as_deref(),
                store.parent().unwrap_or(std::path::Path::new(".")),
            ));
            downloader.set_override(updater.active());
            let queue = Queue::new(
                Registry::discover(resource_dir.as_deref()),
                store,
                Some(app.handle().clone()),
                Arc::clone(&downloader),
            );
            let startup_paths: Vec<_> = std::env::args_os()
                .skip(1)
                .take(200)
                .map(PathBuf::from)
                .filter(|path| path.is_file() || path.is_dir())
                .collect();
            queue.grant_inputs(&startup_paths);
            app.manage(Desktop {
                queue,
                startup_paths,
                downloader,
                updater,
                analyses: Mutex::new(HashMap::new()),
                next_analysis: std::sync::atomic::AtomicU64::new(1),
            });
            Ok(())
        })
        .on_webview_event(|webview, event| {
            if let WebviewEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event
                && let Some(desktop) = webview.try_state::<Desktop>()
            {
                desktop.queue.grant_inputs(paths);
            }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            choose_inputs,
            choose_output,
            inspect_inputs,
            inspect_archive,
            enqueue,
            job_action,
            save_settings,
            reset_settings,
            download_status,
            analyze_url,
            enqueue_downloads,
            check_download_update,
            apply_download_update,
            rollback_download_engine
        ])
        .run(tauri::generate_context!())
        .expect("ConverterLab could not start");
}
