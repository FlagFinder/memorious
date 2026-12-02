import { useCallback, useEffect, useRef, useState } from 'react'
import { api, getToken } from './api'
import { Login } from './views/Login'
import { Setup } from './views/Setup'
import { Unlock } from './views/Unlock'
import { StreamView } from './views/StreamView'
import { TrashView } from './views/TrashView'
import { StatusView } from './views/StatusView'
import { CanvasView } from './canvas/CanvasView'
import { Wordmark } from './components/Wordmark'
import { useAppearance } from './appearance'
import { Icon, NetworkGlyph, PATHS, healthWords, type Health } from './components/Icons'

export type View = 'stream' | 'trash' | 'status' | 'canvas'

/** Marks the frame `scrolling` while the page moves and for a beat after it stops.
 *  The stream's timestamps and row rules only show in that state — at rest the
 *  page is just the entries. Class toggling on a ref, no re-render per scroll. */
function useScrollingClass(ref: React.RefObject<HTMLElement>) {
  useEffect(() => {
    let timer: number | undefined
    const onScroll = () => {
      ref.current?.classList.add('scrolling')
      window.clearTimeout(timer)
      timer = window.setTimeout(() => ref.current?.classList.remove('scrolling'), 900)
    }
    window.addEventListener('scroll', onScroll, { passive: true })
    return () => {
      window.removeEventListener('scroll', onScroll)
      window.clearTimeout(timer)
    }
  }, [ref])
}

/** How in sync this device is (the same light as the Peers page), polled while the app is open: for the glyph beside the settings
 *  gear, which says it without words, as on the iPhone. */
function useSyncHealth(active: boolean) {
  const [state, setState] = useState<{ health: Health; moving: 'out' | 'in' | 'both' | null }>({ health: 'green', moving: null })
  useEffect(() => {
    if (!active || !api.status) return
    let stop = false
    // just the health slice where the server has one: this polls all the time and must stay cheap
    const load = () =>
      (api.statusPart ? api.statusPart('health').catch(() => api.status()) : api.status())
        .then((s) => {
          if (stop) return
          const color = (s.health?.color ?? 'green') as Health
          const syncing = s.syncing ?? (s.peers ?? []).some((p) => p.syncing)
          setState({ health: color, moving: syncing ? 'both' : null })
        })
        .catch(() => {})
    load()
    const t = window.setInterval(load, 8000)
    return () => {
      stop = true
      window.clearInterval(t)
    }
  }, [active])
  return state
}

/** Browser needs a stored passcode; a host with its own core has nothing to check. */
const isAuthed = () => !api.needsAuth || getToken() !== null

export function App() {
  const [authed, setAuthed] = useState(isAuthed)
  const frame = useRef<HTMLDivElement>(null)
  useScrollingClass(frame)
  useAppearance()
  const [setupState, setSetupState] = useState<'unknown' | 'ready' | 'empty' | 'locked'>(
    api.setup ? 'unknown' : 'ready',
  )
  const [view, setView] = useState<View>('stream')
  const sync = useSyncHealth(authed && setupState === 'ready')

  useEffect(() => {
    api.setup?.state().then(setSetupState)
  }, [])

  useEffect(() => {
    const onUnauthorized = () => setAuthed(false)
    // "reset this device" on the sync page: the journal is gone, back to first run.
    const onReset = () => {
      setView('stream')
      setSetupState('empty')
    }
    window.addEventListener('journal:unauthorized', onUnauthorized)
    window.addEventListener('journal:reset', onReset)
    return () => {
      window.removeEventListener('journal:unauthorized', onUnauthorized)
      window.removeEventListener('journal:reset', onReset)
    }
  }, [])

  const login = useCallback(async (passcode: string) => {
    const ok = await api.checkPasscode(passcode)
    if (ok) setAuthed(true)
    return ok
  }, [])

  if (setupState === 'unknown') return null
  if (setupState === 'empty' && api.setup) {
    // initFresh/joinTicket already stashed a working passcode as this
    // browser's token (http.ts) — pick that up so setup drops straight
    // into the journal instead of back to a login screen.
    return (
      <Setup
        setup={api.setup}
        onDone={() => {
          setAuthed(isAuthed())
          setSetupState('ready')
        }}
      />
    )
  }
  if (setupState === 'locked' && api.setup) {
    const { unlock } = api.setup
    return (
      <Unlock
        onUnlock={async (password) => {
          await unlock(password)
          setSetupState('ready')
        }}
      />
    )
  }
  if (!authed) return <Login onSubmit={login} />

  return (
    <div className="app" ref={frame}>
      <header className="topbar">
        <div className="topbar-side">
          <button
            className={view === 'canvas' ? 'icon-btn active' : 'icon-btn'}
            onClick={() => setView(view === 'canvas' ? 'stream' : 'canvas')}
            title="canvas"
            aria-label="canvas"
          >
            <Icon d={PATHS.palette} size={22} />
          </button>
          <button
            className={view === 'trash' ? 'icon-btn active' : 'icon-btn'}
            onClick={() => setView(view === 'trash' ? 'stream' : 'trash')}
            title="trash"
            aria-label="trash"
          >
            <Icon d={PATHS.trash} size={22} />
          </button>
        </div>
        <button className={view === 'stream' ? 'tab home active' : 'tab home'} onClick={() => setView('stream')} title="memorious" aria-label="memorious">
          <Wordmark className="small" />
        </button>
        <div className="topbar-side end">
          <button
            className={view === 'status' ? 'icon-btn status-btn active' : 'icon-btn status-btn'}
            onClick={() => setView(view === 'status' ? 'stream' : 'status')}
            title={healthWords(sync.health)}
            aria-label={`settings, ${healthWords(sync.health)}`}
          >
            <NetworkGlyph health={sync.health} moving={sync.moving} />
            <Icon d={PATHS.gear} size={22} />
          </button>
        </div>
      </header>
      {view === 'stream' && <StreamView />}
      {view === 'trash' && <TrashView />}
      {view === 'status' && <StatusView />}
      {view === 'canvas' && <CanvasView />}
    </div>
  )
}
