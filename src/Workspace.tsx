import { useMemo, useState } from 'react'
import { Archive, ArrowRight, CircleAlert, Files, FileUp, Folder, FolderOpen, ListFilter, Plus, SlidersHorizontal, X } from 'lucide-react'
import { Confirmation, Dialog, DirectoryField, PageHeading } from './components'
import { FormatPicker } from './FormatPicker'
import { displayFormat, formatNote, optionChoice, optionLabel } from './i18n'
import type { Translate } from './i18n'
import { archiveInputs, availableTargets, capabilityKey, collectOptions, formatSize, settingDefault, sourceHasTarget, validOption } from './model'
import type { ArchiveEntry, Capability, Category, Collision, ConversionRequest, OptionValue, Setting, Settings, Source } from './model'

const descriptions = {
  images: 'imagesDescription', video: 'videoDescription', audio: 'audioDescription', documents: 'documentsDescription',
  archives: 'archivesDescription', data: 'dataDescription',
} as const

function Options({ fields, options, configured, t, onChange }: {
  fields: Setting[]; options: Record<string, OptionValue>; configured: Settings; t: Translate;
  onChange: (key: string, value: OptionValue | undefined) => void
}) {
  return <div className="format-settings">
    {fields.map((field) => {
      const label = optionLabel(field.key, field.label, configured.language)
      const current = options[field.key] ?? settingDefault(field, configured)
      if (field.kind === 'toggle') return <label className="check-field" key={field.key}>
        <input type="checkbox" checked={current === true} onChange={(event) => onChange(field.key, event.target.checked)} />
        <span>{label}</span>
      </label>
      return <label className="field" key={field.key}><span>{label}</span>
        {field.kind === 'select'
          ? <select value={typeof current === 'string' ? current : ''} onChange={(event) => onChange(field.key, event.target.value)}>
              {field.choices?.map((choice) => <option key={choice} value={choice}>{optionChoice(field.key, choice, configured.language)}</option>)}
            </select>
          : <input type="number" value={typeof current === 'number' ? current : ''} min={field.min ?? undefined} max={field.max ?? undefined} aria-invalid={!validOption(field, current)}
              onChange={(event) => onChange(field.key, Number.isNaN(event.target.valueAsNumber) ? undefined : event.target.valueAsNumber)} />}
      </label>
    })}
    {!fields.length && <p className="helper">{t('noEngineOptions')}</p>}
  </div>
}

function InputList({ sources, capabilities, category, individual, t, settings, choose, clear, remove, focus, inspect, busy, drag }: {
  sources: Source[]; capabilities: Capability[]; category?: Category; individual: string | null;
  t: Translate; settings: Settings; choose: (folders: boolean) => void; clear: () => void; remove: (path: string) => void;
  focus: (path: string | null) => void; inspect: (source: Source) => void; busy: boolean; drag: boolean
}) {
  const archiveTypes = archiveInputs(capabilities)
  if (!sources.length) return <div className={'drop-zone' + (drag ? ' drag-active' : '')}>
    <div className="drop-glyph" aria-hidden="true"><FileUp size={27} strokeWidth={1.8} /></div>
    <h3>{t(drag ? 'sourceDrop' : 'sourceEmpty')}</h3>
    <p>{t('sourceHelp')}</p>
    <div className="drop-actions">
      <button type="button" className="button file-button" onClick={() => choose(false)} disabled={busy}><Plus size={17} />{t('addFiles')}</button>
      <button type="button" className="button subtle" onClick={() => choose(true)} disabled={busy}><FolderOpen size={17} />{t('addFolder')}</button>
    </div>
  </div>
  return <>
    <div className={'input-toolbar' + (drag ? ' drag-active' : '')}>
      <button type="button" className="button file-button" onClick={() => choose(false)} disabled={busy}><Plus size={16} />{t('addMore')}</button>
      <button type="button" className="button subtle" onClick={() => choose(true)} disabled={busy}><FolderOpen size={16} />{t('addFolder')}</button>
      <button type="button" className="text-button clear-inputs" onClick={clear} disabled={busy}>{t('clearFiles')}</button>
    </div>
    <ul className="source-list" aria-label={t('selectedFiles')}>
      {sources.map((source) => {
        const file = source.format
        const isFolder = file === 'folder'
        const isArchive = file !== null && archiveTypes.includes(file)
        const supported = sourceHasTarget(capabilities, source, category)
        const error = source.error ?? (!supported ? t('unsupportedSource') : null)
        return <li className={'source-row' + (individual === source.path ? ' source-focused' : '')} key={source.path}>
          <span className="file-glyph" aria-hidden="true">{isFolder ? <Folder size={17} /> : <Files size={17} />}</span>
          <div className="source-details">
            <strong title={source.path}>{source.name}</strong>
            <span className="source-meta">
              {file && file !== 'file' ? <span className="format-pill">{isFolder ? t('folder') : displayFormat(file, t)}</span>
                : <span>{t('unknown')}</span>}
              {source.bytes !== null && <span>{formatSize(source.bytes, settings.language)}</span>}
            </span>
            {error && <span className="source-error"><CircleAlert size={13} />{error}</span>}
          </div>
          <div className="file-actions">
            {isArchive && !source.error && <button type="button" className="icon-button" aria-label={t('viewArchive')} title={t('viewArchive')}
              disabled={busy} onClick={() => inspect(source)}><Archive size={15} /></button>}
            {sources.length > 1 && supported && <button type="button" className="icon-button" aria-pressed={individual === source.path}
              aria-label={t('convertIndividually')} title={t('convertIndividually')} onClick={() => focus(individual === source.path ? null : source.path)}>
              <SlidersHorizontal size={15} />
            </button>}
            <button type="button" className="icon-button" title={t('removeFile')} aria-label={t('removeFile')}
              disabled={busy} onClick={() => remove(source.path)}><X size={16} /></button>
          </div>
        </li>
      })}
    </ul>
  </>
}

export function Workspace({ category, capabilities, sources, settings, busy, drag, t, choose, remove, clear, submit, chooseDirectory, readArchive, mediaAvailable }: {
  category?: Category; capabilities: Capability[]; sources: Source[]; settings: Settings; busy: boolean; drag: boolean;
  t: Translate; choose: (folders: boolean) => void; remove: (path: string) => void; clear: () => void;
  submit: (requests: ConversionRequest[]) => void; chooseDirectory: () => Promise<string | null>;
  readArchive: (source: Source) => Promise<ArchiveEntry[] | null>; mediaAvailable: boolean
}) {
  const [targetKey, setTarget] = useState('')
  const [advanced, setAdvanced] = useState(false)
  const [individual, setIndividual] = useState<string | null>(null)
  const [directoryOverride, setDirectory] = useState<string | null>()
  const [collisionOverride, setCollision] = useState<Collision>()
  const [overrides, setOverrides] = useState<Record<string, Record<string, OptionValue>>>({})
  const [overwrite, setOverwrite] = useState<ConversionRequest[] | null>(null)
  const [archive, setArchive] = useState<{ name: string; entries: ArchiveEntry[] } | null>(null)
  const [pack, setPack] = useState(false)
  const [choosing, setChoosing] = useState(false)
  const [readingArchive, setReadingArchive] = useState(false)
  const source = sources.find((item) => item.path === individual)
  const batch = useMemo(() => source ? [source] : sources.filter((item) => !item.error && item.format !== null), [source, sources])
  const targets = useMemo(() => batch.length ? availableTargets(capabilities, batch, category) : [], [capabilities, batch, category])
  const target = targets.find((item) => capabilityKey(item) === targetKey)
  const archivePacking = target?.category === 'archives' && archiveInputs(capabilities).includes(target.output) && batch.length > 1
  const directory = directoryOverride === undefined ? settings.outputDir : directoryOverride
  const collision = collisionOverride ?? settings.collision
  const overrideKey = (individual ?? '') + '|' + targetKey
  const options = overrides[overrideKey] ?? {}
  const showLimitedMedia = (category === 'audio' || category === 'video') && !mediaAvailable
  const simpleFields = target?.settings.filter((field) => /^(preset|allow.+|firstFrame|animation|flattenTransparency|xmlMapping)$/i.test(field.key)) ?? []
  const invalid = target?.settings.some((field) => !validOption(field, options[field.key])) ?? false
  const tooMany = batch.length > 200

  function settingChanged(key: string, value: OptionValue | undefined) {
    const next = { ...options }
    if (value === undefined) delete next[key]
    else next[key] = value
    setOverrides((previous) => ({ ...previous, [overrideKey]: next }))
  }

  async function browse() {
    setChoosing(true)
    try {
      const next = await chooseDirectory()
      if (next) setDirectory(next)
    } finally {
      setChoosing(false)
    }
  }

  async function inspect(source: Source) {
    setReadingArchive(true)
    try {
      const entries = await readArchive(source)
      if (entries) setArchive({ name: source.name, entries })
    } finally {
      setReadingArchive(false)
    }
  }

  function start() {
    if (!target || !batch.length || invalid || tooMany || busy) return
    const request = { target: target.output, category: target.category, outputDir: directory, collision, options: collectOptions(target, settings, options) }
    const requests = pack && archivePacking
      ? [{ ...request, source: batch[0].path, additionalSources: batch.slice(1).map((item) => item.path) }]
      : batch.map((item) => ({ ...request, source: item.path }))
    if (collision === 'overwrite') setOverwrite(requests)
    else submit(requests)
  }

  function clearFiles() {
    setIndividual(null)
    setTarget('')
    setOverrides({})
    setPack(false)
    clear()
  }

  return <>
    <PageHeading title={t(category ?? 'homeTitle')} description={t(category ? descriptions[category] : 'homeDescription')} />
    {showLimitedMedia && <div className="inline-notice" role="status"><CircleAlert size={17} />{t('mediaUnavailable')}</div>}
    <div className="workspace-grid">
      <section className="panel input-panel" aria-labelledby="inputs-title">
        <div className="panel-heading">
          <div className="panel-title"><Files size={18} /><h2 id="inputs-title">{t('sourceTitle')}</h2></div>
          {sources.length > 0 && <span className="item-count">{sources.length}</span>}
        </div>
        <InputList sources={sources} capabilities={capabilities} category={category} individual={source?.path ?? null} t={t}
          settings={settings} choose={choose} clear={clearFiles} remove={remove} focus={setIndividual} inspect={inspect}
          busy={busy || readingArchive} drag={drag} />
      </section>
      <section className="panel output-panel" aria-labelledby="outputs-title">
        <div className="panel-heading">
          <div className="panel-title"><SlidersHorizontal size={18} /><h2 id="outputs-title">{t('outputTitle')}</h2></div>
          <div className="segmented" aria-label={t('modes')} role="group">
            <button type="button" aria-pressed={!advanced} onClick={() => setAdvanced(false)}>{t('simple')}</button>
            <button type="button" aria-pressed={advanced} onClick={() => setAdvanced(true)}>{t('advanced')}</button>
          </div>
        </div>
        <form className="output-form" onSubmit={(event) => { event.preventDefault(); start() }}>
          {source && <div className="individual-banner"><ListFilter size={15} /><span title={source.path}>{source.name}</span>
            <button type="button" className="icon-button" title={t('cancelSelection')} aria-label={t('cancelSelection')} onClick={() => setIndividual(null)}><X size={16} /></button>
          </div>}
          <div className="target-field">
            <FormatPicker targets={targets} value={target ? targetKey : ''} onChange={setTarget} t={t} />
            <p className="helper">
              {target?.note ? formatNote(target.note, settings.language) : (!sources.length ? t('selectSourceFirst') : !targets.length ? t(sources.length > 1 ? 'noCommonFormat' : 'unsupportedSource') : '')}
            </p>
          </div>
          <div className="field destination"><span>{t('outputDestination')}</span>
            <DirectoryField value={directory} choose={browse} clear={() => setDirectory(null)} t={t} disabled={busy || choosing} />
          </div>
          {archivePacking && <label className="check-field"><input type="checkbox" checked={pack} onChange={(event) => setPack(event.target.checked)} />{t('packTogether')}</label>}
          {(advanced || simpleFields.length > 0) && target && <Options fields={advanced ? target.settings : simpleFields}
            options={options} configured={settings} t={t} onChange={settingChanged} />}
          {advanced && <label className="field"><span>{t('collision')}</span>
            <select value={collision} onChange={(event) => setCollision(event.target.value as Collision)}>
              <option value="rename">{t('rename')}</option><option value="skip">{t('skip')}</option><option value="overwrite">{t('overwrite')}</option>
            </select>
          </label>}
          {(invalid || tooMany) && <p className="helper source-error" role="status">{t(invalid ? 'invalidSettings' : 'batchLimit')}</p>}
          <button type="submit" className="button primary start-button" disabled={!target || busy || invalid || tooMany}>
            <span>{t(source ? 'startSingle' : 'start')}</span><ArrowRight size={18} />
          </button>
        </form>
      </section>
    </div>
    {overwrite && <Confirmation t={t} title={t('confirmOverwrite')} description={t('overwriteDescription')}
      close={() => setOverwrite(null)} submit={() => { setOverwrite(null); submit(overwrite) }} />}
    {archive && <Dialog t={t} title={t('archiveEntries')} onClose={() => setArchive(null)}>
      <p>{archive.name} · {archive.entries.length} {t('items')}</p>
      {archive.entries.length ? <ul className="archive-entries">
        {archive.entries.map((entry) => <li key={entry.path}>
          {entry.directory ? <Folder size={16} /> : <Files size={16} />}
          <span title={entry.path}>{entry.path}</span><small>{entry.directory ? '' : formatSize(entry.size, settings.language)}</small>
        </li>)}
      </ul> : <p className="helper">{t('emptyArchive')}</p>}
    </Dialog>}
  </>
}
