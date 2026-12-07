import { useState } from 'react'
import { Check, CircleAlert, Download, LoaderCircle, RefreshCw, RotateCcw } from 'lucide-react'
import * as backend from './backend'
import { Confirmation } from './components'
import type { DownloadStatus, DownloadUpdate } from './download'
import type { Translate } from './i18n'

export function EnginePanel({ status, t, setStatus }: { status: DownloadStatus | null; t: Translate; setStatus: (status: DownloadStatus) => void }) {
  const [update, setUpdate] = useState<DownloadUpdate | null>(null)
  const [confirmation, setConfirmation] = useState<'update' | 'rollback' | null>(null)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)

  async function action(operation: 'check' | 'update' | 'rollback') {
    setBusy(true)
    setFailure(null)
    try {
      if (operation === 'check') {
        setUpdate(await backend.checkDownloadUpdate())
      } else if (operation === 'rollback') {
        setStatus(await backend.rollbackDownloadEngine())
        setUpdate(null)
      } else if (update?.available) {
        setStatus(await backend.applyDownloadUpdate(update.version))
        setUpdate(null)
      }
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error))
    } finally {
      setBusy(false)
    }
  }

  return <section className="panel engine-panel">
    <header className="panel-heading">
      <div className="panel-title"><RefreshCw size={17} /><h2>{t('engineTitle')}</h2></div>
      <span className={'engine-status' + (!status?.available ? ' engine-inactive' : '')}>{status ? t(status.available ? 'engineReady' : 'engineMissing') : t('loading')}</span>
    </header>
    <div className="engine-body">
      {status?.version && <p>yt-dlp <strong>{status.version}</strong></p>}
      {status?.error && <p className="source-error"><CircleAlert size={15} />{status.error}</p>}
      {failure && <p className="source-error" role="alert"><CircleAlert size={15} />{failure}</p>}
      {update && <p className="helper" role="status">{update.available ? t('engineVersionAvailable') + ' ' + update.version : t('engineUpToDate')}</p>}
      <div className="engine-actions">
        <button type="button" className="button" disabled={!status || busy} onClick={() => { void action('check') }}>
          {busy ? <LoaderCircle size={15} className="spin" /> : <Check size={15} />} {t('engineCheck')}
        </button>
        {update?.available && <button type="button" className="button file-button" disabled={busy} onClick={() => setConfirmation('update')}><Download size={15} />{t('engineUpdate')}</button>}
        {status?.canRollback && <button type="button" className="button" disabled={busy} onClick={() => setConfirmation('rollback')}><RotateCcw size={15} />{t('engineRollback')}</button>}
      </div>
    </div>
    {confirmation && <Confirmation t={t} title={t(confirmation === 'update' ? 'engineUpdateConfirm' : 'engineRollbackConfirm')}
      description={t(confirmation === 'update' ? 'engineUpdateDescription' : 'engineRollbackDescription')}
      close={() => setConfirmation(null)} submit={() => { setConfirmation(null); void action(confirmation) }} />}
  </section>
}
