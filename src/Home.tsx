import { useState } from 'react'
import { ArrowRight, Download, FileUp, Files, FolderOpen, Link2 } from 'lucide-react'
import { PageHeading } from './components'
import type { Translate } from './i18n'

export function Home({ t, drop, disabled, filePicker, converter, downloader }: {
  t: Translate; drop: boolean; disabled: boolean; filePicker: (folders: boolean) => void;
  converter: () => void; downloader: (url?: string) => void
}) {
  const [url, setUrl] = useState('')
  return <>
    <PageHeading title={t('welcome')} description={t('tagline')} />
    <div className="home-tools">
      <section className={'panel home-tool home-convert' + (drop ? ' drag-active' : '')}>
        <header><span className="home-glyph"><FileUp size={23} /></span><h2>{t('homeFiles')}</h2></header>
        <p>{t(drop ? 'sourceDrop' : 'sourceHelp')}</p>
        <div className="home-actions">
          <button type="button" className="button primary" onClick={converter}>{t('homeFiles')} <ArrowRight size={16} /></button>
          <button type="button" className="button" onClick={() => filePicker(false)} disabled={disabled}><Files size={16} /> {t('addFiles')}</button>
          <button type="button" className="button" onClick={() => filePicker(true)} disabled={disabled}><FolderOpen size={16} /> {t('addFolder')}</button>
        </div>
      </section>
      <section className="panel home-tool home-download">
        <header><span className="home-glyph"><Download size={23} /></span><h2>{t('homeMedia')}</h2></header>
        <p>{t('homeMediaHelp')}</p>
        <form className="quick-media" onSubmit={(event) => { event.preventDefault(); downloader(url.trim() || undefined) }}>
          <label className="quick-input">
            <Link2 size={16} aria-hidden="true" />
            <span className="visually-hidden">{t('quickUrl')}</span>
            <input value={url} placeholder={t('urlPlaceholder')} inputMode="url" maxLength={4096}
              onChange={(event) => setUrl(event.target.value)} />
          </label>
          <button type="submit" className="button primary">{t('homeMedia')} <ArrowRight size={16} /></button>
        </form>
      </section>
    </div>
  </>
}
