/** The line icons of the web client, drawn like the iPhone app's SF Symbols: one weight, `currentColor`, no words. */
export const PATHS = {
  palette:
    'M12 3a9 9 0 100 18c1.1 0 2-.9 2-2 0-.5-.2-1-.5-1.3-.3-.4-.5-.8-.5-1.3 0-1.1.9-2 2-2h2.3A3.7 3.7 0 0022 10.7C22 6.4 17.5 3 12 3zM7.5 11v.01M10 7.5v.01M14.5 7.5v.01',
  trash: 'M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3',
  gear:
    'M12 15a3 3 0 100-6 3 3 0 000 6zM19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 010 2.83 2 2 0 01-2.83 0l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 01-4 0v-.09A1.65 1.65 0 009 19.4a1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 01-2.83-2.83l.06-.06a1.65 1.65 0 00.33-1.82 1.65 1.65 0 00-1.51-1H3a2 2 0 010-4h.09A1.65 1.65 0 004.6 9a1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 012.83-2.83l.06.06a1.65 1.65 0 001.82.33H9a1.65 1.65 0 001-1.51V3a2 2 0 014 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 012.83 2.83l-.06.06a1.65 1.65 0 00-.33 1.82V9a1.65 1.65 0 001.51 1H21a2 2 0 010 4h-.09a1.65 1.65 0 00-1.51 1z',
  plus: 'M12 5v14M5 12h14',
  camera: 'M3 8h4l2-3h6l2 3h4v11H3zM12 17a4 4 0 100-8 4 4 0 000 8z',
  mic: 'M12 3a3 3 0 00-3 3v6a3 3 0 006 0V6a3 3 0 00-3-3zM6 11a6 6 0 0012 0M12 17v4M9 21h6',
  music: 'M9 18V6l10-2v12M9 18a3 3 0 11-6 0 3 3 0 016 0zM19 16a3 3 0 11-6 0 3 3 0 016 0z',
  arrowUp: 'M12 19V5M6 11l6-6 6 6',
  copy: 'M9 9h11v11H9zM5 15V4h11',
  check: 'M5 12l5 5 9-10',
  close: 'M6 6l12 12M18 6L6 18',
} as const

export function Icon({ d, size = 20, fill = false }: { d: string; size?: number; fill?: boolean }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={fill ? 'currentColor' : 'none'}
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d={d} />
    </svg>
  )
}

export type Health = 'green' | 'yellow' | 'red'

/** Three connected nodes: how in sync this device is, in colour AND shape (as on the iPhone): filled = in sync, hollow and dotted =
 *  something still to send or fetch, struck through = no peer reachable. Arrows beside it while events move. No words. */
export function NetworkGlyph({ health, moving, size = 22 }: { health: Health; moving?: 'out' | 'in' | 'both' | null; size?: number }) {
  const hollow = health !== 'green'
  const nodes: [number, number][] = [
    [12, 5],
    [5, 18],
    [19, 18],
  ]
  return (
    <span className={`net-glyph ${health}`} aria-hidden>
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
        <path d="M12 5L5 18M12 5l7 13M5 18h14" strokeDasharray={hollow ? '2 2.6' : undefined} />
        {nodes.map(([x, y]) => (
          <circle key={`${x}-${y}`} cx={x} cy={y} r="2.6" fill={hollow ? 'var(--paper)' : 'currentColor'} />
        ))}
        {health === 'red' && <path d="M3 3l18 18" strokeWidth="2.2" />}
      </svg>
      {moving && (
        <svg width="10" height="14" viewBox="0 0 10 14" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" className="net-arrows">
          {moving !== 'in' && <path d="M3 12V2M0.5 4.5L3 2l2.5 2.5" />}
          {moving !== 'out' && <path d="M7 2v10M4.5 9.5L7 12l2.5-2.5" />}
        </svg>
      )}
    </span>
  )
}

export function healthWords(health: Health): string {
  return health === 'red' ? 'no peer reachable' : health === 'yellow' ? 'sync pending' : 'in sync'
}
