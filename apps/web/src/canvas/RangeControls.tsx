import { useEffect, useRef, useState, type PointerEvent } from 'react'

const DAY = 86_400_000

export interface Range {
  /** ms */
  from: number
  /** ms; Infinity = up to now, live (and drawable). A past end is read-only. */
  to: number
}

const startOfToday = () => {
  const d = new Date()
  d.setHours(0, 0, 0, 0)
  return d.getTime()
}
const dateInput = (ms: number) => {
  const d = new Date(ms)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}
const parseDate = (v: string, endOfDay: boolean) => {
  const [y, m, d] = v.split('-').map(Number)
  if (!y || !m || !d) return null
  return new Date(y, m - 1, d, endOfDay ? 23 : 0, endOfDay ? 59 : 0, endOfDay ? 59 : 0).getTime()
}
const short = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: 'numeric', month: 'short' })

interface Props {
  range: Range
  onRange(r: Range): void
  /** Drawing ops per day over the last `days` days, oldest first, today last; also keeps those periods loading. */
  usage(days: number): number[]
}

/** The time range of ink shown: a usage graph (ops per day) with two handles to drag, day steps, and a from / to. Same as the iOS canvas. */
export function RangeControls({ range, onRange, usage }: Props) {
  const [span, setSpan] = useState(30)
  const [counts, setCounts] = useState<number[]>([])
  const [drag, setDrag] = useState<Range | null>(null)
  const grabbed = useRef<'from' | 'to' | null>(null)
  const box = useRef<HTMLDivElement>(null)

  useEffect(() => {
    const load = () => setCounts(usage(span))
    load()
    const t = window.setInterval(load, 3000)
    return () => window.clearInterval(t)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [span])

  const winStart = startOfToday() - (span - 1) * DAY
  const winEnd = startOfToday() + DAY
  const frac = (ms: number) => Math.min(1, Math.max(0, (ms - winStart) / (winEnd - winStart)))
  const at = (f: number) => winStart + (winEnd - winStart) * Math.min(1, Math.max(0, f))
  const shown = drag ?? range
  const a = frac(shown.from)
  const b = Number.isFinite(shown.to) ? frac(shown.to) : 1
  const peak = Math.max(1, ...counts)

  const point = (e: PointerEvent) => {
    const r = box.current!.getBoundingClientRect()
    return (e.clientX - r.left) / Math.max(1, r.width)
  }
  const down = (e: PointerEvent) => {
    const x = point(e)
    grabbed.current = Math.abs(x - a) <= Math.abs(x - b) ? 'from' : 'to'
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    move(e)
  }
  const move = (e: PointerEvent) => {
    if (!grabbed.current) return
    const x = point(e)
    const d = at(x)
    const cur = drag ?? range
    if (grabbed.current === 'from') setDrag({ from: Math.min(d, (Number.isFinite(cur.to) ? cur.to : Date.now()) - 3_600_000), to: cur.to })
    else setDrag({ from: cur.from, to: x >= 0.98 ? Infinity : Math.max(d, cur.from + 3_600_000) })
  }
  const up = () => {
    if (drag) onRange(drag)
    setDrag(null)
    grabbed.current = null
  }

  const step = (days: number) => {
    const end = Number.isFinite(range.to) ? range.to : Date.now()
    const from = range.from + days * DAY
    if (from < end) onRange({ ...range, from })
  }

  return (
    <div className="canvas-range">
      <div
        ref={box}
        className="canvas-usage"
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        role="group"
        aria-label="ink per day: drag the two handles to choose the range shown"
      >
        {counts.map((c, i) => (
          <i key={i} className={c ? 'on' : ''} style={{ height: Math.max(2, (64 * c) / peak) }} />
        ))}
        <b className="canvas-usage-sel" style={{ left: `${a * 100}%`, width: `${Math.max(0.5, (b - a) * 100)}%` }} />
        <u className="canvas-usage-h" style={{ left: `${a * 100}%` }} />
        <u className="canvas-usage-h" style={{ left: `${b * 100}%` }} />
      </div>
      <div className="canvas-usage-axis">
        <span>{short(winStart)}</span>
        <span>last {span} days</span>
        <span>today</span>
      </div>
      <input type="range" min={3} max={183} step={1} value={span} onChange={(e) => setSpan(Number(e.target.value))} aria-label="days shown on the graph" />
      <div className="canvas-range-steps">
        <button className="canvas-btn" onClick={() => step(-1)} title="one day further back">
          ‹ day
        </button>
        <button className="canvas-btn" onClick={() => step(1)} title="one day less back">
          day ›
        </button>
      </div>
      <div className="canvas-range-dates">
        <label>
          from
          <input
            type="date"
            value={dateInput(range.from)}
            max={dateInput(Date.now())}
            onChange={(e) => {
              const f = parseDate(e.target.value, false)
              if (f != null) onRange({ ...range, from: f })
            }}
          />
        </label>
        <label>
          to
          <input
            type="date"
            disabled={!Number.isFinite(range.to)}
            value={Number.isFinite(range.to) ? dateInput(range.to) : ''}
            min={dateInput(range.from)}
            max={dateInput(Date.now())}
            onChange={(e) => {
              const t = parseDate(e.target.value, true)
              if (t != null) onRange({ ...range, to: Math.max(t, range.from + 60_000) })
            }}
          />
        </label>
        <label className="canvas-check">
          <input
            type="checkbox"
            checked={!Number.isFinite(range.to)}
            onChange={(e) => onRange({ from: range.from, to: e.target.checked ? Infinity : Math.max(Date.now(), range.from + 60_000) })}
          />
          to now
        </label>
      </div>
    </div>
  )
}
