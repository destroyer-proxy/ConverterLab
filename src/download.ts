export interface DownloadStatus {
  available: boolean
  version: string | null
  error: string | null
  canRollback?: boolean
}

export interface DownloadUpdate {
  version: string
  installed: string | null
  available: boolean
}

export interface MediaInfo {
  id: number
  title: string
  platform: string
  durationSeconds: number | null
  resolutions: number[]
  formatResolutions?: Record<string, number[]>
  codecs: string[]
  estimatedBytes: number | null
  formats: string[]
  thumbnail: string | null
}

export interface DownloadRequest {
  id: number
  format: string
  maxHeight: number | null
  mp3Bitrate: number | null
  outputDir: string | null
}

export type MediaMode = 'video' | 'audio'
export const downloadQualities = ['best', '2160', '1440', '1080', '720', '480', '360']
export const mp3Bitrates = [128, 192, 256, 320]
const audioFormats = new Set(['mp3', 'm4a', 'wav', 'flac', 'opus', 'aac', 'ogg', 'aiff'])

export function mediaUrls(text: string) {
  const entries = []
  const invalid: number[] = []
  const known = new Set<string>()
  let duplicates = 0
  for (const [index, raw] of text.split(/\r?\n/).entries()) {
    if (!raw.trim()) continue
    try {
      const url = new URL(raw.trim())
      if (!/^https?:\/\//i.test(raw.trim()) || !['https:', 'http:'].includes(url.protocol) || url.username || url.password) {
        invalid.push(index + 1)
        continue
      }
      url.hash = ''
      if (known.has(url.href)) { duplicates++; continue }
      known.add(url.href)
      entries.push({ url: url.href, line: index + 1 })
    } catch {
      invalid.push(index + 1)
    }
  }
  return { entries, invalid, duplicates }
}

export function mediaMode(format: string, info: MediaInfo): MediaMode {
  return audioFormats.has(format.toLowerCase()) || (format.toLowerCase() === 'original' && !info.resolutions.length) ? 'audio' : 'video'
}

export function sourceHeights(info: MediaInfo, format?: string) {
  const resolutions = format ? info.formatResolutions?.[format] ?? info.resolutions : info.resolutions
  return [...new Set(resolutions.filter((height) => Number.isSafeInteger(height) && height > 0))].sort((a, b) => b - a)
}

export function initialHeight(info: MediaInfo, preferred: string, format?: string) {
  if (preferred === 'best') return null
  const heights = sourceHeights(info, format)
  return heights.find((height) => height <= Number(preferred)) ?? heights.at(-1) ?? null
}

export function localPreview(value: string | null) {
  return value && value.length <= 300_000 && /^data:image\/(png|jpe?g|webp|gif);base64,[A-Za-z0-9+/=]+$/.test(value) ? value : null
}

export function mediaDuration(seconds: number | null) {
  if (seconds === null || !Number.isFinite(seconds) || seconds < 0) return null
  const rounded = Math.round(seconds)
  const hours = Math.floor(rounded / 3600)
  const minutes = Math.floor(rounded % 3600 / 60)
  const remainder = String(rounded % 60).padStart(2, '0')
  return hours ? hours + ':' + String(minutes).padStart(2, '0') + ':' + remainder : minutes + ':' + remainder
}
