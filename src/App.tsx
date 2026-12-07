import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  Archive, ArrowLeftRight, AudioLines, ChevronRight, CircleAlert, CircleHelp, Clapperboard, CodeXml, Download, FileText, Globe2,
  History, House, Image, ListOrdered, LoaderCircle, Settings2, ShieldCheck, X,
} from 'lucide-react'
import * as backend from './backend'
import { BrandMark, Confirmation } from './components'
import { Downloader } from './Downloader'
import { EnginePanel } from './EnginePanel'
import { Home } from './Home'
import { JobsView, RecentJobs } from './Jobs'
import { AboutView, SettingsView } from './SettingsView'
import { Workspace } from './Workspace'
import { downloadError, translator } from './i18n'
import { categories, defaultSettings, isActive, isCategory, jobSummary, mergeSources } from './model'
import type { Bootstrap, ConversionRequest, Job, JobAction, Settings, Source, View } from './model'
import type { DownloadRequest, DownloadStatus } from './download'

const viewIcons = {
  home: House, converter: ArrowLeftRight, downloader: Download, images: Image, video: Clapperboard, audio: AudioLines, documents: FileText, archives: Archive, data: CodeXml,
  queue: ListOrdered, history: History, settings: Settings2, about: CircleHelp,
}

function message(error: unknown) {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return String(error)
}

export default function App() {
  const [settings, setSettings] = useState(defaultSettings)
  const [state, setState] = useState<Bootstrap | null>(null)
  const [view, setView] = useState<View>('home')
  const [sources, setSources] = useState<Source[]>([])
  const [jobs, setJobs] = useState<Job[]>([])
  const [tracked, setTracked] = useState<number[]>([])
  const [drag, setDrag] = useState(false)
  const [busy, setBusy] = useState(false)
  const [jobsPending, setJobsPending] = useState(false)
  const [inspectCount, setInspectCount] = useState(0)
  const [confirmation, setConfirmation] = useState(false)
  const [notice, setNotice] = useState<{ text: string; error: boolean } | null>(null)
  const [engine, setEngine] = useState<DownloadStatus | null>(null)
  const [downloadText, setDownloadText] = useState('')
  const [downloadTrigger, setDownloadTrigger] = useState(0)
  const engineRequested = useRef(false)
  const snapshot = useRef({ sequence: 0, jobs: [] as Job[] })
  const panel = useRef<HTMLElement>(null)
  const lastView = useRef(view)
  const t = useMemo(() => translator(settings.language), [settings.language])
  const { active, history } = useMemo(() => jobSummary(jobs), [jobs])
  const isConverter = view === 'converter' || isCategory(view)
  const trackedIds = new Set(tracked)
  const queue = [...active, ...history.filter((job) => trackedIds.has(job.id))]

  const issue = useCallback((error: unknown) => setNotice({ text: message(error), error: true }), [])
  const publish = useCallback((jobs: Job[]) => {
    snapshot.current = { jobs, sequence: snapshot.current.sequence + 1 }
    setJobs(jobs)
  }, [])

  const addPaths = useCallback(async (paths: string[]) => {
    if (!paths.length) return
    setView((current) => isCategory(current) ? current : 'converter')
    setInspectCount((previous) => previous + 1)
    try {
      const detected = await backend.inspectInputs(paths)
      setSources((previous) => mergeSources(previous, detected))
    } catch (error) {
      issue(error)
    } finally {
      setInspectCount((previous) => previous - 1)
    }
  }, [issue])

  useEffect(() => {
    if (!backend.desktopAvailable) return
    let disposed = false
    let unsubscribeJobs: (() => void) | undefined
    let unsubscribeDrop: (() => void) | undefined

    async function init() {
      try {
        const jobsListener = await backend.onJobsChanged(publish)
        if (disposed) { jobsListener(); return }
        unsubscribeJobs = jobsListener
        const sequence = snapshot.current.sequence
        const initial = await backend.bootstrap()
        if (disposed) return
        if (snapshot.current.sequence === sequence) publish(initial.jobs)
        setState(initial)
        setSettings(initial.settings)
        void addPaths(initial.startupPaths)
        const dropListener = await backend.onDrop((paths) => { void addPaths(paths) }, setDrag)
        if (disposed) dropListener()
        else unsubscribeDrop = dropListener
      } catch (error) {
        if (!disposed) issue(error)
      }
    }

    void init()
    return () => {
      disposed = true
      unsubscribeJobs?.()
      unsubscribeDrop?.()
    }
  }, [addPaths, issue, publish])

  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme
    document.documentElement.lang = settings.language
  }, [settings.language, settings.theme])

  useEffect(() => {
    if (!state || engineRequested.current || !['downloader', 'settings', 'about'].includes(view)) return
    engineRequested.current = true
    void backend.downloadStatus().then(setEngine, (error) => setEngine({ available: false, version: null, error: message(error) }))
  }, [state, view])

  useEffect(() => {
    if (lastView.current !== view) {
      lastView.current = view
      panel.current?.scrollTo({ top: 0 })
      panel.current?.focus({ preventScroll: true })
    }
  }, [view])

  const chooseFiles = useCallback(async (folders: boolean) => {
    setBusy(true)
    try {
      const paths = await backend.selectPaths(folders)
      await addPaths(paths)
    } catch (error) {
      issue(error)
    } finally {
      setBusy(false)
    }
  }, [addPaths, issue])

  useEffect(() => {
    if (!state || busy || inspectCount) return
    function onKey(event: KeyboardEvent) {
      if (event.ctrlKey && !event.altKey && event.key.toLowerCase() === 'o') {
        event.preventDefault()
        void chooseFiles(event.shiftKey)
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [state, busy, inspectCount, chooseFiles])

  async function enqueueJobs(request: () => Promise<Job[]>, download = false) {
    setBusy(true)
    const previous = snapshot.current
    const known = new Set(previous.jobs.map((job) => job.id))
    try {
      const updated = await request()
      if (snapshot.current.sequence === previous.sequence) publish(updated)
      setTracked(updated.filter((job) => !known.has(job.id) || isActive(job)).map((job) => job.id))
      return true
    } catch (error) {
      issue(download ? downloadError(message(error), t) : error)
      return false
    } finally {
      setBusy(false)
    }
  }

  const submit = (requests: ConversionRequest[]) => enqueueJobs(() => backend.enqueue(requests))
  const submitDownloads = (requests: DownloadRequest[]) => enqueueJobs(() => backend.enqueueDownloads(requests), true)

  async function act(action: JobAction, id?: number) {
    const sequence = snapshot.current.sequence
    setJobsPending(true)
    try {
      const updated = await backend.jobAction(action, id)
      if (snapshot.current.sequence === sequence) publish(updated)
    } catch (error) {
      issue(error)
    } finally {
      setJobsPending(false)
    }
  }

  const chooseDirectory = async () => {
    try { return await backend.selectOutputDirectory() }
    catch (error) { issue(error); return null }
  }

  const readArchive = async (source: Source) => {
    try { return await backend.inspectArchive(source.path) }
    catch (error) { issue(error); return null }
  }

  async function store(next?: Settings) {
    setBusy(true)
    try {
      const saved = await (next ? backend.saveSettings(next) : backend.resetSettings())
      setSettings(saved)
      setNotice({ text: translator(saved.language)(next ? 'saved' : 'resetDone'), error: false })
    } catch (error) {
      issue(error)
    } finally {
      setBusy(false)
    }
  }

  function navigate(next: View) {
    setView(next)
  }

  function openDownloader(url?: string) {
    if (url) {
      setDownloadText(url)
      setDownloadTrigger((previous) => previous + 1)
    }
    navigate('downloader')
  }

  function recent(list: Job[], mode?: 'conversions' | 'downloads' | 'active', showActive?: boolean) {
    return <RecentJobs jobs={list} t={t} lang={settings.language} pending={jobsPending} action={act} mode={mode} showActive={showActive}
      showHistory={() => navigate('history')} showQueue={() => navigate('queue')} />
  }

  function navItem(item: View) {
    const Icon = viewIcons[item]
    const count = item === 'queue' ? active.length : 0
    return <button type="button" key={item} className="nav-item" aria-current={item === view ? 'page' : undefined}
      aria-label={count ? t(item) + ' · ' + count : t(item)} title={t(item)} onClick={() => navigate(item)}>
      <Icon size={18} strokeWidth={1.9} aria-hidden="true" /><span>{t(item)}</span>
      {count > 0 && <span className="nav-count" aria-hidden="true">{count}</span>}
    </button>
  }

  return <div className="app">
    <a className="skip-link" href="#work-area">{t('skipNavigation')}</a>
    <aside className="sidebar">
      <button type="button" className="brand" onClick={() => navigate('home')} aria-label="ConverterLab">
        <BrandMark />
        <strong>ConverterLab</strong>
      </button>
      <nav className="nav" aria-label={t('navigation')}>
        <div className="nav-section">{(['home', 'converter', 'downloader'] as const).map(navItem)}</div>
        <div className="nav-section">
          <span className="nav-label">{t('tools')}</span>
          {categories.map(navItem)}
        </div>
        <div className="nav-section">
          <span className="nav-label">{t('activity')}</span>
          {(['queue', 'history'] as const).map(navItem)}
        </div>
        <div className="nav-section nav-footer">{(['settings', 'about'] as const).map(navItem)}</div>
      </nav>
      <div className="brand-signature" title="Created by Can">Created by Can</div>
    </aside>
    <div className="application-area">
      <header className="topbar">
        <div className="breadcrumbs"><span>{t('workspace')}</span><ChevronRight size={14} aria-hidden="true" /><strong>{t(view)}</strong></div>
        <div className="privacy-chip">
          {view === 'downloader' ? <Globe2 size={15} aria-hidden="true" /> : <ShieldCheck size={15} aria-hidden="true" />}
          <span>{t(view === 'downloader' ? 'online' : 'offline')}</span>
        </div>
      </header>
      <main id="work-area" ref={panel} className="work-area" tabIndex={-1}>
        <div className="content">
          {!backend.desktopAvailable && <div className="inline-notice" role="status"><CircleAlert size={17} />{t('requiredDesktop')}</div>}
          {backend.desktopAvailable && !state && !notice && <div className="inline-notice" role="status"><LoaderCircle size={17} className="spin" />{t('loading')}</div>}
          {notice && <div className={'inline-notice dismissible' + (notice.error ? ' notice-error' : ' notice-success')} role={notice.error ? 'alert' : 'status'}>
            <CircleAlert size={17} /><span>{notice.text}</span>
            <button type="button" className="icon-button" title={t('close')} aria-label={t('close')} onClick={() => setNotice(null)}><X size={16} /></button>
          </div>}
          <div hidden={view !== 'home'}>
            <Home t={t} drop={drag} disabled={!state || busy || inspectCount > 0} filePicker={chooseFiles}
              converter={() => navigate('converter')} downloader={openDownloader} />
            <div className="home-activity">
              {recent(history.filter((job) => job.kind !== 'download'), 'conversions', false)}
              {recent(history.filter((job) => job.kind === 'download'), 'downloads', false)}
            </div>
            {recent(active, 'active')}
          </div>
          <div hidden={!isConverter}>
            <Workspace category={isCategory(view) ? view : undefined} capabilities={state?.capabilities ?? []}
              sources={sources} settings={settings} busy={!state || busy || inspectCount > 0} drag={drag} t={t}
              choose={chooseFiles} remove={(path) => setSources((previous) => previous.filter((source) => source.path !== path))}
              clear={() => setSources([])} submit={submit} chooseDirectory={chooseDirectory} readArchive={readArchive} mediaAvailable={state?.mediaAvailable ?? false} />
            {recent([...active, ...history].filter((job) => job.kind !== 'download'))}
          </div>
          <div hidden={view !== 'downloader'}>
            <Downloader value={downloadText} setValue={setDownloadText} trigger={downloadTrigger} settings={settings}
              engine={engine} setEngine={setEngine} t={t} submit={submitDownloads} chooseDirectory={chooseDirectory} pending={busy} />
            {recent([...active, ...history].filter((job) => job.kind === 'download'), 'downloads')}
          </div>
          {(view === 'queue' || view === 'history') && <JobsView history={view === 'history'} jobs={view === 'history' ? history : queue}
            action={act} t={t} lang={settings.language} pending={jobsPending} showHome={() => navigate('home')} clearHistory={() => setConfirmation(true)}
            clearFinished={() => setTracked((previous) => previous.filter((id) => active.some((job) => job.id === id)))} />}
          {view === 'settings' && <>
            <SettingsView key={JSON.stringify(settings)} initial={settings} pending={busy || !state}
              save={store} reset={() => { void store() }} chooseDirectory={chooseDirectory} />
            <EnginePanel status={engine} t={t} setStatus={setEngine} />
          </>}
          {view === 'about' && <AboutView t={t} mediaAvailable={state?.mediaAvailable ?? false}
            documentEngine={state?.documentEngine ?? false} downloadEngine={engine} />}
        </div>
      </main>
    </div>
    {confirmation && <Confirmation t={t} title={t('confirmClear')} description={t('clearDescription')}
      close={() => setConfirmation(false)} submit={() => { setConfirmation(false); void act('clearHistory') }} />}
  </div>
}
