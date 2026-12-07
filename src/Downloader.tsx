import { useCallback, useEffect, useRef, useState } from 'react'
import { AudioLines, CircleAlert, Clipboard, Clapperboard, Download, Link2, LoaderCircle, Search, ShieldCheck } from 'lucide-react'
import * as backend from './backend'
import { DirectoryField, PageHeading } from './components'
import { EnginePanel } from './EnginePanel'
import { initialHeight, localPreview, mediaDuration, mediaMode, mediaUrls, mp3Bitrates, sourceHeights } from './download'
import type { DownloadRequest, DownloadStatus, MediaInfo, MediaMode } from './download'
import { downloadError } from './i18n'
import type { Translate } from './i18n'
import { formatSize } from './model'
import type { Settings } from './model'

interface Selection {
  selected: boolean
  mode: MediaMode
  format: string
  height: number | null
  bitrate: number
}

interface Result {
  line: number
  media?: MediaInfo
  selection?: Selection
  error?: string
}

function newSelection(media: MediaInfo, settings: Settings): Selection {
  const format = ['mp4', 'mp3'].find((preferred) => media.formats.includes(preferred)) ?? media.formats[0] ?? ''
  return { selected: Boolean(format), mode: mediaMode(format, media), format, height: initialHeight(media, settings.downloadQuality, format), bitrate: 192 }
}

function MediaCard({ media, selection, line, t, settings, change }: {
  media: MediaInfo; selection: Selection; line: number; t: Translate; settings: Settings; change: (next: Selection) => void
}) {
  const preview = localPreview(media.thumbnail)
  const duration = mediaDuration(media.durationSeconds)
  const modes = [...new Set(media.formats.map((format) => mediaMode(format, media)))]
  const formats = media.formats.filter((format) => mediaMode(format, media) === selection.mode)
  const heights = sourceHeights(media, selection.format)
  const isVideo = selection.mode === 'video'
  const videoHeight = isVideo && heights.length > 0
  function selectFormat(format: string, mode = selection.mode) {
    const limit = selection.height === null ? 'best' : String(selection.height)
    change({ ...selection, format, mode, height: initialHeight(media, limit, format) })
  }
  return <li className={'media-result' + (!selection.selected ? ' media-unselected' : '')}>
    <div className="media-summary">
      <label className="media-checkbox"><input type="checkbox" checked={selection.selected} disabled={!media.formats.length}
        aria-label={t('download') + ' ' + media.title} onChange={(event) => change({ ...selection, selected: event.target.checked })} /></label>
      {preview ? <img className="media-thumbnail" alt="" src={preview} /> : <span className="media-glyph" aria-hidden="true">
        {heights.length ? <Clapperboard size={23} /> : <AudioLines size={23} />}</span>}
      <div className="media-info">
        <strong>{media.title}</strong>
        <div className="media-metadata">
          <span title={t('sourcePlatform')}>{media.platform}</span>
          {duration && <span title={t('mediaDuration')}>{duration}</span>}
          {media.estimatedBytes !== null && <span title={t('sourceEstimate')}>≈ {formatSize(media.estimatedBytes, settings.language)}</span>}
          <span className="media-available">{t('availableSource')}</span>
        </div>
        {media.codecs.length > 0 && <p className="helper codec-summary" title={t('mediaCodecs') + ' · ' + media.codecs.join(' · ')}>{media.codecs.join(' · ')}</p>}
      </div>
      <span className="media-line">#{line}</span>
    </div>
    {selection.selected && media.formats.length > 0 && <div className="media-choices">
      <label className="field"><span>{t('outputMode')}</span>
        <select value={selection.mode} onChange={(event) => {
          const mode = event.target.value as MediaMode
          const format = media.formats.find((candidate) => mediaMode(candidate, media) === mode) ?? ''
          selectFormat(format, mode)
        }}>{modes.map((mode) => <option value={mode} key={mode}>{t(mode)}</option>)}</select>
      </label>
      <label className="field"><span>{t('outputFormat')}</span>
        <select value={selection.format} onChange={(event) => selectFormat(event.target.value)}>
          {formats.map((format) => <option value={format} key={format}>{format === 'original' ? t('originalFormat') : format.toUpperCase()}</option>)}
        </select>
      </label>
      {videoHeight && <label className="field"><span>{t('videoQuality')}</span>
        <select value={selection.height ?? ''} onChange={(event) => change({ ...selection, height: event.target.value ? Number(event.target.value) : null })}>
          <option value="">{t('bestQuality')}</option>
          {heights.map((height) => <option value={height} key={height}>{height}p{height === 2160 ? ' · 4K' : ''}</option>)}
        </select>
      </label>}
      {selection.format === 'mp3' && <label className="field"><span>{t('audioQuality')}</span>
        <select value={selection.bitrate} onChange={(event) => change({ ...selection, bitrate: Number(event.target.value) })}>
          {mp3Bitrates.map((bitrate) => <option value={bitrate} key={bitrate}>{bitrate} {t('qualityUnits')}</option>)}
        </select>
      </label>}
      {selection.format === 'mp3' && <p className="helper media-bitrate-note">{t('mp3Note')}</p>}
    </div>}
    {!media.formats.length && <p className="helper media-result-note">{t('noMediaOutput')}</p>}
  </li>
}

export function Downloader({ value, setValue, trigger, settings, engine, setEngine, t, submit, chooseDirectory, pending }: {
  value: string; setValue: (value: string) => void; trigger: number; settings: Settings;
  engine: DownloadStatus | null; setEngine: (status: DownloadStatus) => void; t: Translate;
  submit: (requests: DownloadRequest[]) => Promise<boolean>;
  chooseDirectory: () => Promise<string | null>; pending: boolean
}) {
  const consumedTrigger = useRef(0)
  const urlInput = useRef<HTMLTextAreaElement>(null)
  const [results, setResults] = useState<Result[]>([])
  const [analyzed, setAnalyzed] = useState('')
  const [busy, setBusy] = useState(false)
  const [choosing, setChoosing] = useState(false)
  const [pasteError, setPasteError] = useState(false)
  const [tooMany, setTooMany] = useState(false)
  const [duplicateCount, setDuplicateCount] = useState(0)
  const [override, setOverride] = useState<string>()
  const directory = override ?? settings.downloadDir
  const ready = engine?.available && !busy && !pending
  const selected = results.filter((entry) => entry.media && entry.selection?.format && entry.selection.selected)

  const analyze = useCallback(async (text: string) => {
    const { entries, invalid, duplicates } = mediaUrls(text)
    setTooMany(entries.length > 20)
    setDuplicateCount(duplicates)
    if (entries.length > 20) return
    const invalidRows = invalid.map((line) => ({ line, error: t('rejectedUrls') + ' ' + line }))
    setResults([...invalidRows, ...entries.map(({ line }) => ({ line }))].sort((a, b) => a.line - b.line))
    setAnalyzed(text)
    if (!entries.length) return
    setBusy(true)
    let index = 0
    async function work() {
      for (let row = entries[index++]; row; row = entries[index++]) {
        let result: Result
        try {
          const media = await backend.analyzeUrl(row.url)
          result = { line: row.line, media, selection: newSelection(media, settings) }
        } catch (error) {
          result = { line: row.line, error: downloadError(error instanceof Error ? error.message : String(error), t) }
        }
        setResults((previous) => previous.map((item) => (item.line === result.line ? result : item)))
      }
    }
    try {
      await Promise.all([work(), work()])
    } finally {
      setBusy(false)
    }
  }, [settings, t])

  useEffect(() => {
    if (trigger > consumedTrigger.current && ready) {
      consumedTrigger.current = trigger
      void analyze(value)
    }
  }, [analyze, ready, trigger, value])

  async function paste() {
    try {
      const text = await navigator.clipboard.readText()
      if (text.trim()) setValue([value.trimEnd(), text.trim()].filter(Boolean).join('\n'))
      setPasteError(false)
    } catch {
      setPasteError(true)
      urlInput.current?.focus()
    }
  }

  async function browse() {
    setChoosing(true)
    try {
      const path = await chooseDirectory()
      if (path) setOverride(path)
    } finally {
      setChoosing(false)
    }
  }

  async function download() {
    if (!ready || analyzed !== value || !directory || !selected.length) return
    const requests = selected.flatMap(({ media, selection }) => media && selection ? [{
      id: media.id,
      format: selection.format,
      maxHeight: selection.mode === 'video' ? selection.height : null,
      mp3Bitrate: selection.format === 'mp3' ? selection.bitrate : null,
      outputDir: directory,
    }] : [])
    if (await submit(requests)) {
      setResults((previous) => previous.map((row) => row.selection ? {
        ...row, selection: { ...row.selection, selected: false },
      } : row))
    }
  }

  function update(line: number, selection: Selection) {
    setResults((previous) => previous.map((row) => row.line === line ? { ...row, selection } : row))
  }

  const resultsVisible = analyzed === value && results.length > 0
  return <>
    <PageHeading title={t('downloadTitle')} description={t('downloadDescription')} />
    <div className="workspace-grid downloader-grid">
      <section className="panel" aria-labelledby="urls-title">
        <div className="panel-heading"><div className="panel-title"><Link2 size={18} /><h2 id="urls-title">{t('urlLabel')}</h2></div></div>
        <form className="download-fields" onSubmit={(event) => { event.preventDefault(); if (ready) void analyze(value) }}>
          <label className="field"><span className="visually-hidden">{t('urlLabel')}</span>
            <textarea ref={urlInput} rows={4} value={value} placeholder={t('urlPlaceholder')} maxLength={32768}
              disabled={busy} onChange={(event) => { setValue(event.target.value); setTooMany(false); setPasteError(false) }} />
            <small>{t('urlHelp')}</small>
          </label>
          {pasteError && <p className="source-error" role="alert">{t('pasteError')}</p>}
          {tooMany && <p className="source-error" role="alert">{t('invalidClipCount')}</p>}
          <div className="engine-actions">
            <button type="button" className="button" onClick={paste} disabled={busy}><Clipboard size={16} />{t('paste')}</button>
            <button type="submit" className="button primary" disabled={!ready || !value.trim()}>
              {busy ? <LoaderCircle size={16} className="spin" /> : <Search size={16} />}{t(busy ? 'analyzing' : 'analyze')}
            </button>
          </div>
        </form>
      </section>
      <section className="panel" aria-labelledby="download-settings-title">
        <div className="panel-heading"><div className="panel-title"><Download size={18} /><h2 id="download-settings-title">{t('downloadSettings')}</h2></div></div>
        <div className="download-fields">
          <div className="field"><span>{t('downloadsFolder')}</span>
            <DirectoryField value={directory} choose={browse} clear={() => setOverride(undefined)} t={t} disabled={!backend.desktopAvailable || choosing || pending}
              emptyLabel={t('chooseDownloadFolder')} actionLabel={t('chooseDownloadFolder')} clearLabel={t('clearDownloadFolder')}
              hideClear={directory === settings.downloadDir} />
          </div>
          <p className="download-permission"><ShieldCheck size={16} /><span>{t('downloadPermission')}</span></p>
          <button type="button" className="button primary start-button" onClick={download} disabled={!ready || !directory || !resultsVisible || !selected.length}>
            <span>{t('download')}{resultsVisible && selected.length ? ' · ' + selected.length : ''}</span><Download size={17} />
          </button>
          {!directory && resultsVisible && selected.length > 0 && <p className="helper">{t('destinationRequired')}</p>}
        </div>
      </section>
    </div>
    {resultsVisible && <section className="panel media-results-panel" aria-labelledby="media-results-title">
      <div className="panel-heading"><div className="panel-title"><Clapperboard size={18} /><h2 id="media-results-title">{t('mediaResults')}</h2></div>
        <div className="analysis-summary helper" role="status">
          <span>{t('analyzedCount')} {results.filter((row) => row.media || row.error).length}/{results.length}</span>
          {duplicateCount > 0 && <span>{t('skippedDuplicates')} · {duplicateCount}</span>}
        </div>
      </div>
      <ul className="media-results">
        {results.map(({ line, media, selection, error }) => media && selection
          ? <MediaCard key={line} media={media} selection={selection} line={line} t={t} settings={settings} change={(next) => update(line, next)} />
          : <li className="media-problem" key={line}>
            {error ? <CircleAlert size={17} /> : <LoaderCircle size={17} className="spin" />}
            <span role={error ? 'alert' : undefined}>{error ?? t('analyzing')}</span><span className="media-line">#{line}</span>
          </li>)}
      </ul>
    </section>}
    <EnginePanel status={engine} t={t} setStatus={setEngine} />
  </>
}
