import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import type { ArchiveEntry, Bootstrap, ConversionRequest, Job, JobAction, Settings, Source } from './model'
import type { DownloadRequest, DownloadStatus, DownloadUpdate, MediaInfo } from './download'

export const desktopAvailable = isTauri()
export const bootstrap = () => invoke<Bootstrap>('bootstrap')
export const inspectInputs = (paths: string[]) => invoke<Source[]>('inspect_inputs', { paths })
export const inspectArchive = (path: string) => invoke<ArchiveEntry[]>('inspect_archive', { path })
export const enqueue = (requests: ConversionRequest[]) => invoke<Job[]>('enqueue', { requests })
export const jobAction = (action: JobAction, id?: number) => invoke<Job[]>('job_action', { action, id })
export const saveSettings = (settings: Settings) => invoke<Settings>('save_settings', { settings })
export const resetSettings = () => invoke<Settings>('reset_settings')
export const downloadStatus = () => invoke<DownloadStatus>('download_status')
export const analyzeUrl = (url: string) => invoke<MediaInfo>('analyze_url', { url })
export const enqueueDownloads = (requests: DownloadRequest[]) => invoke<Job[]>('enqueue_downloads', { requests })
export const checkDownloadUpdate = () => invoke<DownloadUpdate>('check_download_update')
export const applyDownloadUpdate = (version: string) => invoke<DownloadStatus>('apply_download_update', { version })
export const rollbackDownloadEngine = () => invoke<DownloadStatus>('rollback_download_engine')
export const onJobsChanged = (callback: (jobs: Job[]) => void) => listen<Job[]>('jobs-changed', (event) => callback(event.payload))
export const onDrop = (callback: (paths: string[]) => void, drag: (active: boolean) => void) => (
  getCurrentWebview().onDragDropEvent(({ payload }) => {
    drag(payload.type === 'enter' || payload.type === 'over')
    if (payload.type === 'drop') callback(payload.paths)
  })
)

export const selectPaths = (folders: boolean) => invoke<string[]>('choose_inputs', { folders })
export const selectOutputDirectory = () => invoke<string | null>('choose_output')
