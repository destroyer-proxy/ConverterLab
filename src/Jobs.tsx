import { ArrowDownToLine, ArrowRight, Clock3, File, FolderOpen, ListOrdered, RotateCcw, Trash2, X } from 'lucide-react'
import { EmptyState, PageHeading, Progress, Status } from './components'
import { displayFormat, downloadError } from './i18n'
import type { Translate } from './i18n'
import { formatSize, isActive, overallProgress } from './model'
import type { Job, JobAction, Language } from './model'

type Actions = (action: JobAction, id?: number) => void

function eta(seconds: number, t: Translate) {
  if (seconds < 60) return Math.max(1, Math.ceil(seconds)) + ' ' + t('secondsRemaining')
  return Math.ceil(seconds / 60) + ' ' + t('minutesRemaining')
}

function JobButtons({ job, action, t, disabled }: { job: Job; action: Actions; t: Translate; disabled: boolean }) {
  const commands = []
  if (isActive(job)) commands.push({ name: 'cancel' as const, icon: X, label: t('cancelJob') })
  if (job.status === 'queued') commands.push({ name: 'remove' as const, icon: Trash2, label: t('removeJob') })
  if (job.retryable) commands.push({ name: 'retry' as const, icon: RotateCcw, label: t('retry') })
  if (job.status === 'completed' && job.output) {
    commands.push({ name: 'open' as const, icon: ArrowDownToLine, label: t('openFile') })
    commands.push({ name: 'openFolder' as const, icon: FolderOpen, label: t('openFolder') })
  }
  return <div className="job-actions" aria-label={t('actions')}>
    {commands.map(({ name, icon: Icon, label }) => <button type="button" className="icon-button"
      title={label} aria-label={label} key={name} onClick={() => action(name, job.id)} disabled={disabled}>
      <Icon size={16} aria-hidden="true" />
    </button>)}
  </div>
}

export function JobList({ jobs, action, t, lang, pending }: { jobs: Job[]; action: Actions; t: Translate; lang: Language; pending: boolean }) {
  return <ul className="job-list">
    {jobs.map((job) => {
      const inProgress = isActive(job) && job.status !== 'queued'
      const date = job.finishedAt === null ? null : new Intl.DateTimeFormat(lang, { dateStyle: 'medium', timeStyle: 'short' }).format(job.finishedAt)
      return <li className="job-row" key={job.id}>
        <span className="file-glyph" aria-hidden="true"><File size={18} /></span>
        <div className="job-main">
          <strong title={job.source}>{job.name}</strong>
          <div className="job-meta"><span className="format-pill">{displayFormat(job.target, t)}</span>
            <span>{t(job.kind === 'download' ? 'downloadKind' : 'conversionKind')}</span>
            {date && <time dateTime={new Date(job.finishedAt!).toISOString()}>{date}</time>}
            {job.etaSeconds !== null && inProgress && <span>{eta(job.etaSeconds, t)}</span>}
            {job.speedBps != null && job.speedBps > 0 && inProgress &&
              <span title={t('downloadSpeed')}>{formatSize(job.speedBps, lang)}/{t('speedUnit')}</span>}
            {job.progress !== null && inProgress && <span>{Math.floor(job.progress * 100)}%</span>}
          </div>
          {inProgress && <Progress value={job.progress} label={t('processing') + ' ' + job.name} />}
          {job.error && <p className="job-error">{job.kind === 'download' ? downloadError(job.error, t) : job.error}</p>}
        </div>
        <Status status={job.status} t={t} />
        <JobButtons job={job} action={action} t={t} disabled={pending} />
      </li>
    })}
  </ul>
}

export function RecentJobs({ jobs, action, t, lang, pending, showHistory, showQueue, mode = 'conversions', showActive = true }: {
  jobs: Job[]; action: Actions; t: Translate; lang: Language; pending: boolean; showHistory: () => void; showQueue: () => void
  mode?: 'conversions' | 'downloads' | 'active'; showActive?: boolean
}) {
  const active = showActive ? jobs.filter(isActive) : []
  const recent = jobs.filter((job) => !isActive(job))
  const visible = [...active, ...recent].slice(0, 4)
  const title = mode === 'active' ? t('activeJobs') : active.length ? t('queue') : t(mode === 'downloads' ? 'recentDownloads' : 'recentTitle')
  const empty = t(mode === 'downloads' ? 'emptyDownloads' : mode === 'active' ? 'emptyActive' : 'emptyRecent')
  return <section className="panel recent-panel" aria-label={title}>
    <div className="panel-heading recent-heading">
      <div className="panel-title"><Clock3 size={18} /><h2>{title}</h2></div>
      {visible.length > 0 && <button type="button" className="text-button" onClick={active.length ? showQueue : showHistory}>
        {active.length ? t('queueDetails') : t('viewHistory')} <ArrowRight size={15} />
      </button>}
    </div>
    {visible.length ? <JobList jobs={visible} t={t} lang={lang} pending={pending} action={action} />
      : <div className="recent-empty"><Clock3 size={18} aria-hidden="true" /><p>{empty}</p></div>}
  </section>
}

export function JobsView({ history, jobs, action, t, lang, pending, showHome, clearHistory, clearFinished }: {
  history: boolean; jobs: Job[]; action: Actions; t: Translate; lang: Language; pending: boolean;
  showHome: () => void; clearHistory: () => void; clearFinished: () => void
}) {
  const active = jobs.some(isActive)
  const completed = jobs.filter((job) => !isActive(job)).length
  return <>
    <PageHeading title={t(history ? 'history' : 'queue')} description={t(history ? 'historyDescription' : 'queueDescription')}>
      {history && jobs.length > 0 && <button className="button" onClick={clearHistory} disabled={pending}><Trash2 size={17} />{t('clearHistory')}</button>}
      {!history && (active || completed > 0) && <div className="queue-actions">
        {completed > 0 && <button className="button" onClick={clearFinished} disabled={pending}><Trash2 size={17} />{t('clearFinished')}</button>}
        {active && <button className="button" onClick={() => action('cancelAll')} disabled={pending}><X size={17} />{t('cancelAll')}</button>}
      </div>}
    </PageHeading>
    <section className="panel">
      {!history && jobs.length > 0 && <div className="overall-progress">
        <div><h2>{t('allProgress')}</h2><span>{completed} / {jobs.length}</span></div>
        <Progress value={overallProgress(jobs)} label={t('allProgress')} />
      </div>}
      {jobs.length ? <JobList jobs={jobs} t={t} lang={lang} pending={pending} action={action} />
        : <div className="jobs-empty">
          <EmptyState icon={history ? <Clock3 size={25} /> : <ListOrdered size={25} />}
            title={t(history ? 'emptyHistory' : 'emptyQueue')}
            description={t(history ? 'emptyHistoryHelp' : 'emptyQueueHelp')} />
          {!history && <button className="button" onClick={showHome}>{t('homeTitle')} <ArrowRight size={16} /></button>}
        </div>}
    </section>
  </>
}
