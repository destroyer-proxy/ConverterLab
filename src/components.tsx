import { useEffect, useId, useRef } from 'react'
import type { ReactNode } from 'react'
import { ArrowLeftRight, Check, CircleAlert, Clock3, Download, FolderOpen, LoaderCircle, Search, X } from 'lucide-react'
import type { Translate } from './i18n'
import type { JobStatus } from './model'

export function BrandMark({ large = false }: { large?: boolean }) {
  return <span className={large ? 'brand-mark brand-mark-large' : 'brand-mark'} aria-hidden="true">
    <ArrowLeftRight size={large ? 30 : 20} strokeWidth={2.35} />
  </span>
}

export function PageHeading({ title, description, children }: { title: string; description?: string; children?: ReactNode }) {
  return <header className="page-heading">
    <div><h1>{title}</h1>{description && <p>{description}</p>}</div>
    {children && <div className="heading-actions">{children}</div>}
  </header>
}

export function EmptyState({ icon, title, description }: { icon: ReactNode; title: string; description?: string }) {
  return <div className="empty-state">
    <span className="empty-icon" aria-hidden="true">{icon}</span>
    <strong>{title}</strong>
    {description && <span>{description}</span>}
  </div>
}

export function Dialog({ title, children, footer, onClose, t }: {
  title: string; children: ReactNode; footer?: ReactNode; onClose: () => void; t: Translate
}) {
  const ref = useRef<HTMLDialogElement>(null)
  const id = useId()
  useEffect(() => {
    const dialog = ref.current
    dialog?.showModal()
    return () => { dialog?.close() }
  }, [])
  return <dialog ref={ref} className="dialog" aria-labelledby={id} onCancel={onClose}>
    <header className="dialog-header">
      <h2 id={id}>{title}</h2>
      <button type="button" className="icon-button" title={t('close')} aria-label={t('close')} onClick={onClose}><X size={17} /></button>
    </header>
    <div className="dialog-body">{children}</div>
    {footer && <footer className="dialog-footer">{footer}</footer>}
  </dialog>
}

export function Confirmation({ title, description, t, close, submit }: {
  title: string; description: string; t: Translate; close: () => void; submit: () => void
}) {
  return <Dialog t={t} title={title} onClose={close} footer={<>
    <button type="button" className="button" onClick={close} autoFocus>{t('cancel')}</button>
    <button type="button" className="button danger" onClick={submit}>{t('confirm')}</button>
  </>}>
    <p>{description}</p>
  </Dialog>
}

export function DirectoryField({ value, choose, clear, t, disabled, emptyLabel, actionLabel, clearLabel, hideClear }: {
  value: string | null; choose: () => void; clear: () => void; t: Translate; disabled?: boolean;
  emptyLabel?: string; actionLabel?: string; clearLabel?: string; hideClear?: boolean
}) {
  const id = useId()
  const action = actionLabel ?? t('chooseOutput')
  const empty = emptyLabel ?? t('sourceFolder')
  const clearTitle = clearLabel ?? t('useSourceFolder')
  return <div className="directory-field">
    <button type="button" className="directory-path" onClick={choose} disabled={disabled} title={value ?? action} aria-label={action} aria-describedby={id}>
      <FolderOpen size={17} aria-hidden="true" />
      <span id={id}>{value ?? empty}</span>
      {(value || action !== empty) && <span className="browse-text">{action}</span>}
    </button>
    {value && !hideClear && <button type="button" className="icon-button" onClick={clear} title={clearTitle} aria-label={clearTitle} disabled={disabled}>
      <X size={15} />
    </button>}
  </div>
}

export function Status({ status, t }: { status: JobStatus; t: Translate }) {
  const Icon = {
    queued: Clock3, analyzing: Search, processing: LoaderCircle, downloading: Download, converting: LoaderCircle,
    completed: Check, failed: CircleAlert, cancelled: X,
  }[status]
  return <span className={'status status-' + status}><Icon size={13} aria-hidden="true" />{t(status)}</span>
}

export function Progress({ value, label }: { value: number | null; label: string }) {
  return value === null
    ? <progress className="progress indeterminate" aria-label={label} />
    : <progress className="progress" max={1} value={value} aria-label={label} />
}
