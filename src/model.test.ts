import assert from 'node:assert/strict'
import { test } from 'node:test'
import { availableTargets, collectOptions, defaultSettings, jobSummary, mergeSources, overallProgress, validOption } from './model.ts'
import type { Capability, Job, Source } from './model.ts'
import { displayFormat, downloadError, translator } from './i18n.ts'
import { initialHeight, localPreview, mediaDuration, mediaMode, mediaUrls, sourceHeights } from './download.ts'
import type { MediaInfo } from './download.ts'

const capabilities: Capability[] = [
  { category: 'images', inputs: ['jpeg', 'gif'], output: 'png', note: '', settings: [] },
  { category: 'images', inputs: ['jpeg', 'png', 'gif'], output: 'gif', note: '', settings: [] },
  { category: 'video', inputs: ['mp4', 'gif'], output: 'gif', note: '', settings: [] },
  { category: 'audio', inputs: ['mp4'], output: 'flac', note: '', settings: [] },
  { category: 'archives', inputs: ['folder', 'file', 'tar'], output: 'zip', note: '', settings: [] },
  { category: 'archives', inputs: ['zip', 'tar'], output: 'folder', note: '', settings: [] },
]

function source(format: string, path = 'C:\\Example\\image.' + format): Source {
  return { format, path, bytes: 123, name: path.split('\\').at(-1) ?? '', error: null }
}

test('batch exposes only common capability entries and keeps identical target names distinct', () => {
  const targets = availableTargets(capabilities, [source('jpeg'), source('png')])
  assert.deepEqual(targets.map(({ category, output }) => [category, output]), [['images', 'gif'], ['archives', 'zip']])
  assert.deepEqual(availableTargets(capabilities, [source('gif')]).filter(({ output }) => output === 'gif').map(({ category }) => category),
    ['images', 'video'])
})

test('archive selections can contain regular files and folders while existing archives use exact paths', () => {
  assert.deepEqual(availableTargets(capabilities, [source('file'), source('folder')], 'archives').map(({ output }) => output), ['zip'])
  assert.deepEqual(availableTargets(capabilities, [source('zip')], 'archives').map(({ output }) => output), ['folder'])
})

test('audio extraction is hidden when the input has no audio stream', () => {
  assert.equal(availableTargets(capabilities, [{ ...source('mp4'), hasAudio: true }], 'audio').length, 1)
  assert.equal(availableTargets(capabilities, [{ ...source('mp4'), hasAudio: false }], 'audio').length, 0)
})

test('duplicate picked paths update metadata without dropping distinct Unicode names', () => {
  const input = source('jpeg', 'C:\\Örnek\\İnci.jpg')
  const distinct = source('jpeg', 'C:\\Örnek\\inci.jpg')
  const updated = mergeSources([input], [distinct, { ...input, bytes: 900 }])
  assert.equal(updated.length, 2)
  assert.deepEqual(updated.map(({ bytes }) => bytes), [900, 123])
})

test('conversion options respect the registry, ranges, and persisted defaults', () => {
  const capability: Capability = { ...capabilities[0], settings: [
    { label: 'Quality', key: 'quality', kind: 'number', min: 1, max: 100, defaultValue: 85 },
    { label: 'Metadata', key: 'preserveMetadata', kind: 'toggle' },
  ] }
  assert.deepEqual(collectOptions(capability, { ...defaultSettings, metadata: 'preserve' }, { unregistered: true, quality: 90 }),
    { quality: 90, preserveMetadata: true })
  assert.equal(validOption(capability.settings[0], 100), true)
  assert.equal(validOption(capability.settings[0], 102), false)
  assert.equal(validOption(capability.settings[0], 54.6), false)
})

function job(id: number, status: Job['status'], progress: number | null): Job {
  return { id, name: 'sample', source: 'source', target: 'png', status, progress,
    output: null, error: null, createdAt: id, finishedAt: status === 'completed' ? id : null, etaSeconds: null, retryable: false }
}

test('queue reports indeterminate progress and separates terminal jobs from active work', () => {
  const jobs = [job(1, 'completed', 1), job(2, 'processing', .5), job(3, 'queued', null)]
  const summary = jobSummary(jobs)
  assert.deepEqual(summary.active.map(({ id }) => id), [3, 2])
  assert.deepEqual(summary.history.map(({ id }) => id), [1])
  assert.equal(overallProgress(jobs), .5)
  assert.equal(overallProgress([job(4, 'processing', null)]), null)
})

test('format labels localize the extraction operation', () => {
  assert.equal(displayFormat('folder', translator('tr')), 'Klasöre çıkar')
  assert.equal(displayFormat('tar.gz', translator('en')), 'TAR.GZ')
})

test('batch URLs accept one HTTP(S) URL per line, deduplicate links, and preserve URL queries', () => {
  const result = mediaUrls('https://MEDIA.example.test/watch?v=7&tag=8\n  https://media.example.test/watch?v=7&tag=8#start \nfile:///sample\nhttps://user:pass@example.test/\n\nhttp://media.example.test/new')
  assert.deepEqual(result.entries, [
    { line: 1, url: 'https://media.example.test/watch?v=7&tag=8' },
    { line: 6, url: 'http://media.example.test/new' },
  ])
  assert.deepEqual(result.invalid, [3, 4])
  assert.equal(result.duplicates, 1)
})

test('download quality offers only reported heights and never adds an upscale target', () => {
  const media: MediaInfo = { id: 1, title: 'Sample', platform: 'Fixture', durationSeconds: null,
    resolutions: [480, 1080, 720, 480, 0, -1, NaN], codecs: [], estimatedBytes: null, formats: ['mp4', 'mp3'], thumbnail: null }
  assert.deepEqual(sourceHeights(media), [1080, 720, 480])
  assert.equal(initialHeight(media, '1440'), 1080)
  assert.equal(initialHeight(media, 'best'), null)
  assert.equal(initialHeight(media, '360'), 480)
  assert.deepEqual(sourceHeights({ ...media, formatResolutions: { mp4: [720, 480] } }, 'mp4'), [720, 480])
  assert.equal(mediaMode('mp3', media), 'audio')
  assert.equal(mediaMode('original', { ...media, resolutions: [] }), 'audio')
})

test('media previews accept only embedded raster images and unknown duration is omitted', () => {
  assert.equal(localPreview('https://media.example.test/thumb.jpg'), null)
  assert.equal(localPreview('data:image/svg+xml;base64,YQ=='), null)
  assert.equal(localPreview('data:image/png;base64,YQ=='), 'data:image/png;base64,YQ==')
  assert.equal(mediaDuration(null), null)
  assert.equal(mediaDuration(3_602), '1:00:02')
})

test('analysis and download progress are active in the unified queue', () => {
  const first = { ...job(1, 'analyzing', null), kind: 'download' as const }
  const second = { ...job(2, 'downloading', .25), kind: 'download' as const }
  const third = job(3, 'converting', .75)
  assert.equal(jobSummary([first, second, third]).active.length, 3)
  assert.equal(overallProgress([first, second, third]), null)
  assert.equal(overallProgress([second, third]), .5)
})

test('closed media errors are localized with specific user feedback', () => {
  const tr = translator('tr')
  assert.equal(downloadError('This media is restricted in your region', tr), 'Bu medya bölgenizde kısıtlı.')
  assert.equal(downloadError('The media host resolves to a restricted network address.', tr), tr('downloadErrorNetwork'))
  assert.equal(downloadError('Unknown error', tr), 'Unknown error')
})
