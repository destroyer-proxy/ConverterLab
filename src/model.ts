export type Category = 'images' | 'video' | 'audio' | 'documents' | 'archives' | 'data'
export type View = 'home' | 'converter' | 'downloader' | Category | 'queue' | 'history' | 'settings' | 'about'
export type Theme = 'light' | 'dark' | 'system'
export type Language = 'en' | 'tr'
export type Collision = 'rename' | 'skip' | 'overwrite'
export type JobStatus = 'queued' | 'analyzing' | 'downloading' | 'converting' | 'processing' | 'completed' | 'failed' | 'cancelled'
export type JobAction = 'cancel' | 'cancelAll' | 'retry' | 'remove' | 'open' | 'openFolder' | 'clearHistory'
export type OptionValue = number | boolean | string

export interface Source {
  path: string
  name: string
  format: string | null
  bytes: number | null
  error: string | null
  hasAudio?: boolean | null
}

export interface Setting {
  key: string
  label: string
  kind: 'number' | 'toggle' | 'select'
  min?: number | null
  max?: number | null
  choices?: string[] | null
  defaultValue?: OptionValue | null
}

export interface Capability {
  category: Category
  inputs: string[]
  output: string
  note: string
  settings: Setting[]
}

export interface ConversionRequest {
  source: string
  additionalSources?: string[]
  category?: Category
  target: string
  outputDir: string | null
  collision: Collision
  options: Record<string, OptionValue>
}

export interface Job {
  id: number
  source: string
  name: string
  target: string
  status: JobStatus
  progress: number | null
  output: string | null
  error: string | null
  createdAt: number
  finishedAt: number | null
  etaSeconds: number | null
  speedBps?: number | null
  kind?: 'conversion' | 'download'
  retryable: boolean
}

export interface ArchiveEntry { path: string; directory: boolean; size: number }

export interface Settings {
  version: number
  theme: Theme
  language: Language
  outputDir: string | null
  concurrency: number
  metadata: 'remove' | 'preserve'
  historyLimit: number
  collision: Exclude<Collision, 'overwrite'>
  preset: 'original' | 'high' | 'balanced' | 'small' | 'custom'
  hardwareAcceleration: boolean
  downloadDir: string | null
  downloadConcurrency: number
  downloadQuality: string
}

export interface Bootstrap {
  capabilities: Capability[]
  settings: Settings
  jobs: Job[]
  startupPaths: string[]
  mediaAvailable: boolean
  documentEngine: boolean
}

export const defaultSettings: Settings = {
  version: 1, theme: 'system', language: 'en', outputDir: null, concurrency: 2,
  metadata: 'remove', historyLimit: 50, collision: 'rename', preset: 'balanced', hardwareAcceleration: false,
  downloadDir: null, downloadConcurrency: 2, downloadQuality: 'best',
}

export const categories: Category[] = ['images', 'video', 'audio', 'documents', 'archives', 'data']
export const isActive = (job: Job) => job.status !== 'completed' && job.status !== 'failed' && job.status !== 'cancelled'
export const isCategory = (value: View): value is Category => categories.some((category) => category === value)
export const capabilityKey = (capability: Capability) => `${capability.category}:${capability.output}`
export function archiveInputs(capabilities: Capability[]) {
  return capabilities.find((capability) => capability.category === 'archives' && capability.output === 'folder')?.inputs ?? []
}

function inputMatch(capability: Capability, source: Source, archiveTypes: string[]) {
  if (source.format === null || source.error || (capability.category === 'audio' && source.hasAudio === false)) return false
  const format = source.format.toLowerCase()
  if (capability.inputs.includes(format)) return true
  return capability.inputs.includes('file') && format !== 'folder' && !archiveTypes.includes(format)
}

export function availableTargets(capabilities: Capability[], sources: Source[], category?: Category) {
  const archiveTypes = archiveInputs(capabilities)
  return capabilities
    .filter((capability) => !category || capability.category === category)
    .filter((capability) => sources.every((source) => inputMatch(capability, source, archiveTypes)))
}

export function sourceHasTarget(capabilities: Capability[], source: Source, category?: Category) {
  return availableTargets(capabilities, [source], category).length > 0
}

export function collectOptions(capability: Capability, settings: Settings, overrides: Record<string, OptionValue>) {
  const options: Record<string, OptionValue> = {}
  for (const field of capability.settings) {
    const value = overrides[field.key] ?? settingDefault(field, settings)
    if (value !== undefined) options[field.key] = value
  }
  return options
}

export function settingDefault(field: Setting, settings: Settings): OptionValue | undefined {
  if (field.key === 'preset' && field.choices?.includes(settings.preset)) return settings.preset
  if (field.key === 'metadata' && field.choices?.includes(settings.metadata)) return settings.metadata
  if (/^(keep|preserve)[_-]?metadata$/i.test(field.key) && field.kind === 'toggle') return settings.metadata === 'preserve'
  if (/^(hardware|hardwareAcceleration|hardware_acceleration)$/.test(field.key) && field.kind === 'toggle') return settings.hardwareAcceleration
  return field.defaultValue ?? undefined
}

export function mergeSources(previous: Source[], incoming: Source[]) {
  const sources = new Map(previous.map((source) => [source.path, source]))
  for (const source of incoming) sources.set(source.path, source)
  return [...sources.values()]
}

export function validOption(field: Setting, value: OptionValue | undefined) {
  return value === undefined || field.kind !== 'number' || (typeof value === 'number' && Number.isInteger(value)
    && value >= (field.min ?? -Infinity) && value <= (field.max ?? Infinity))
}

export function jobSummary(jobs: Job[]) {
  const ordered = [...jobs].sort((a, b) => (b.finishedAt ?? b.createdAt) - (a.finishedAt ?? a.createdAt) || b.id - a.id)
  return { active: ordered.filter(isActive), history: ordered.filter((job) => !isActive(job)) }
}

export function overallProgress(jobs: Job[]) {
  if (!jobs.length || jobs.some((job) => isActive(job) && job.status !== 'queued' && job.progress === null)) return null
  return jobs.reduce((sum, job) => sum + (isActive(job) ? Math.max(0, Math.min(1, job.progress ?? 0)) : 1), 0) / jobs.length
}

export function formatSize(bytes: number | null, language: Language) {
  if (bytes === null) return ''
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB']
  let value = bytes
  let unit = 0
  while (value >= 1024 && unit < sizes.length - 1) {
    value /= 1024
    unit++
  }
  const number = new Intl.NumberFormat(language, { maximumFractionDigits: unit === 0 ? 0 : 1 }).format(value)
  return `${number} ${sizes[unit]}`
}
