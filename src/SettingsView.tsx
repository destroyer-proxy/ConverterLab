import { useState } from 'react'
import { Contrast, Download, Globe2, HardDrive, RotateCcw, Save, ShieldCheck, SlidersHorizontal, Zap } from 'lucide-react'
import { BrandMark, Confirmation, DirectoryField, PageHeading } from './components'
import { downloadQualities } from './download'
import type { DownloadStatus } from './download'
import { downloadError, translator, type Translate } from './i18n'
import type { Settings } from './model'

const themes: Settings['theme'][] = ['system', 'light', 'dark']
const presets: Settings['preset'][] = ['original', 'high', 'balanced', 'small', 'custom']

export function SettingsView({ initial, pending, save, reset, chooseDirectory }: {
  initial: Settings; pending: boolean; save: (settings: Settings) => void;
  reset: () => void; chooseDirectory: () => Promise<string | null>
}) {
  const [draft, setDraft] = useState(initial)
  const t = translator(draft.language)
  const [confirm, setConfirm] = useState(false)
  const [choosing, setChoosing] = useState(false)
  const dirty = JSON.stringify(draft) !== JSON.stringify(initial)
  const change = <Key extends keyof Settings,>(key: Key, value: Settings[Key]) => setDraft((valueBefore) => ({ ...valueBefore, [key]: value }))

  async function browse(field: 'outputDir' | 'downloadDir') {
    setChoosing(true)
    try {
      const directory = await chooseDirectory()
      if (directory) change(field, directory)
    } finally {
      setChoosing(false)
    }
  }

  return <>
    <PageHeading title={t('settings')} description={t('settingsDescription')} />
    <form className="settings-grid" onSubmit={(event) => { event.preventDefault(); if (dirty) save(draft) }}>
      <section className="panel settings-panel appearance-panel" aria-labelledby="appearance-title">
        <div className="panel-heading"><div className="panel-title"><Contrast size={18} /><h2 id="appearance-title">{t('appearance')}</h2></div></div>
        <div className="settings-fields">
          <label className="field"><span>{t('theme')}</span>
            <select value={draft.theme} onChange={(event) => change('theme', event.target.value as Settings['theme'])}>
              {themes.map((theme) => <option key={theme} value={theme}>{t(theme)}</option>)}
            </select>
          </label>
          <label className="field"><span>{t('language')}</span>
            <select value={draft.language} onChange={(event) => change('language', event.target.value as Settings['language'])}>
              <option value="en" lang="en">English</option><option value="tr" lang="tr">Türkçe</option>
            </select>
          </label>
          <label className="field"><span>{t('historyLimit')}</span>
            <input type="number" value={Number.isNaN(draft.historyLimit) ? '' : draft.historyLimit} required min={0} max={500}
              onChange={(event) => change('historyLimit', event.target.valueAsNumber)} />
            <small>{t('historyLimitHelp')}</small>
          </label>
        </div>
      </section>
      <section className="panel settings-panel conversion-settings-panel" aria-labelledby="default-settings-title">
        <div className="panel-heading"><div className="panel-title"><SlidersHorizontal size={18} /><h2 id="default-settings-title">{t('conversionDefaults')}</h2></div></div>
        <div className="settings-fields">
          <div className="field"><span>{t('outputDestination')}</span>
            <DirectoryField value={draft.outputDir} choose={() => { void browse('outputDir') }} clear={() => change('outputDir', null)} t={t} disabled={choosing || pending} />
          </div>
          <label className="field"><span>{t('collision')}</span>
            <select value={draft.collision} onChange={(event) => change('collision', event.target.value as Settings['collision'])}>
              <option value="rename">{t('rename')}</option><option value="skip">{t('skip')}</option>
            </select>
          </label>
          <label className="field"><span>{t('defaultPreset')}</span>
            <select value={draft.preset} onChange={(event) => change('preset', event.target.value as Settings['preset'])}>
              {presets.map((preset) => <option key={preset} value={preset}>{t(preset)}</option>)}
            </select>
          </label>
          <label className="field"><span>{t('metadata')}</span>
            <select value={draft.metadata} onChange={(event) => change('metadata', event.target.value as Settings['metadata'])}>
              <option value="remove">{t('remove')}</option><option value="preserve">{t('preserve')}</option>
            </select>
            <small>{t('metadataSupported')}</small>
          </label>
          <label className="field"><span>{t('concurrency')}</span>
            <input type="number" value={Number.isNaN(draft.concurrency) ? '' : draft.concurrency} required min={1} max={8}
              onChange={(event) => change('concurrency', event.target.valueAsNumber)} />
            <small>{t('concurrencyHelp')}</small>
          </label>
        </div>
      </section>
      <section className="panel settings-panel download-defaults-panel" aria-labelledby="download-defaults-title">
        <div className="panel-heading"><div className="panel-title"><Download size={18} /><h2 id="download-defaults-title">{t('downloadSettings')}</h2></div></div>
        <div className="settings-fields">
          <div className="field"><span>{t('downloadsFolder')}</span>
            <DirectoryField value={draft.downloadDir} choose={() => { void browse('downloadDir') }} clear={() => change('downloadDir', null)} t={t}
              emptyLabel={t('chooseDownloadFolder')} actionLabel={t('chooseDownloadFolder')} clearLabel={t('clearDownloadFolder')} disabled={choosing || pending} />
          </div>
          <label className="field"><span>{t('downloadQualityDefault')}</span>
            <select value={draft.downloadQuality} onChange={(event) => change('downloadQuality', event.target.value)}>
              {downloadQualities.map((quality) => <option key={quality} value={quality}>{quality === 'best' ? t('bestQuality') : quality + 'p'}</option>)}
            </select>
          </label>
          <label className="field"><span>{t('downloadConcurrency')}</span>
            <input type="number" value={Number.isNaN(draft.downloadConcurrency) ? '' : draft.downloadConcurrency} required min={1} max={4}
              onChange={(event) => change('downloadConcurrency', event.target.valueAsNumber)} />
            <small>{t('downloadConcurrencyHelp')}</small>
          </label>
        </div>
      </section>
      <footer className="settings-actions">
        <button type="button" className="button" onClick={() => setConfirm(true)} disabled={pending}><RotateCcw size={16} />{t('resetSettings')}</button>
        <button type="submit" className="button primary" disabled={!dirty || pending}><Save size={16} />{t('saveSettings')}</button>
      </footer>
    </form>
    {confirm && <Confirmation t={t} title={t('confirmReset')} description={t('resetDescription')} close={() => setConfirm(false)}
      submit={() => { setConfirm(false); reset() }} />}
  </>
}

export function AboutView({ mediaAvailable, documentEngine, downloadEngine, t }: {
  mediaAvailable: boolean; documentEngine: boolean; downloadEngine: DownloadStatus | null; t: Translate
}) {
  return <>
    <PageHeading title={t('about')} />
    <div className="about-grid">
      <section className="panel about-brand">
        <BrandMark large />
        <div><h2>ConverterLab</h2><p>{t('aboutDescription')}</p><p className="about-signature">Created by Can</p></div>
        <dl><div><dt>{t('version')}</dt><dd>0.9.1</dd></div><div><dt>{t('license')}</dt><dd>MIT</dd></div></dl>
      </section>
      <section className="panel" aria-labelledby="engines">
        <div className="panel-heading"><div className="panel-title"><Zap size={18} /><h2 id="engines">{t('engines')}</h2></div></div>
        <ul className="engine-list">
          <li><HardDrive size={18} /><div><strong>{t('nativeEngine')}</strong><p>{t('nativeNotes')}</p></div><span className="engine-status">{t('nativeAvailable')}</span></li>
          <li><SlidersHorizontal size={18} /><div><strong>{t('mediaEngine')}</strong>{!mediaAvailable && <p>{t('mediaUnavailable')}</p>}</div>
            <span className={'engine-status' + (!mediaAvailable ? ' engine-inactive' : '')}>{t(mediaAvailable ? 'available' : 'unavailable')}</span></li>
          <li><Globe2 size={18} /><div><strong>{t('officeEngine')}</strong>{!documentEngine && <p>{t('officeUnavailable')}</p>}</div>
            <span className={'engine-status' + (!documentEngine ? ' engine-inactive' : '')}>{t(documentEngine ? 'available' : 'unavailable')}</span></li>
          <li><Download size={18} /><div><strong>yt-dlp</strong>{downloadEngine?.error && <p>{downloadError(downloadEngine.error, t)}</p>}</div>
            <span className={'engine-status' + (!downloadEngine?.available ? ' engine-inactive' : '')}>
              {downloadEngine?.version ?? t(downloadEngine ? 'unavailable' : 'loading')}
            </span></li>
        </ul>
      </section>
      <section className="panel" aria-labelledby="privacy-title">
        <div className="panel-heading"><div className="panel-title"><ShieldCheck size={18} /><h2 id="privacy-title">{t('privacyTitle')}</h2></div></div>
        <p className="panel-copy">{t('privacyDescription')}</p>
      </section>
    </div>
  </>
}
