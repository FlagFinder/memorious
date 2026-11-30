/** What you are looking at on the canvas, kept in step across your devices (ephemeral shared state: never in the event log).
 *
 *  The window is shared as the world point at its centre plus the zoom, so a phone and an iPad of different sizes show the same
 *  place at the same scale. The layer filters and the earlier-periods choices go with it. The newest change wins, and a device
 *  only takes one up when you are not in the middle of using it.
 */
import type { EphItem } from '../api'
import type { Layers, View } from './ink'

export const VIEW_KEY = 'canvas.view'

/** This browser, remembered: told apart from other browsers of the same server. */
export function clientId(): string {
  let id = localStorage.getItem('memorious.client')
  if (!id) {
    id = Math.random().toString(36).slice(2, 10) + Date.now().toString(36)
    localStorage.setItem('memorious.client', id)
  }
  return id
}

export interface SharedView {
  v: 1
  /** World x / y at the centre of the window, and the zoom (1 = 100 %). */
  cx: number
  cy: number
  z: number
  layers: Layers
  /** Earlier periods dimmed (true) or at full brightness. */
  dim: boolean
  /** This period hidden so the earlier ones show through. */
  hide: boolean
  /** The earlier periods showing (months, "2026-10"). */
  months: string[]
  /** Which browser wrote it. Several browsers talk to one server (one device as far as the engine knows), so "mine" is decided here. */
  client?: string
  /** The range of ink shown, ms: from, and to (null = up to now). Same as the iOS canvas. */
  from_ms?: number
  to_ms?: number | null
}

export function toShared(view: View, w: number, h: number, rest: Pick<SharedView, 'layers' | 'dim' | 'hide' | 'months'>): SharedView {
  return { v: 1, cx: view.x + w / (2 * view.z), cy: view.y + h / (2 * view.z), z: view.z, ...rest }
}

/** The view that puts the shared centre in the middle of a window of this size. */
export function fromShared(s: SharedView, w: number, h: number): View {
  return { x: s.cx - w / (2 * s.z), y: s.cy - h / (2 * s.z), z: s.z }
}

/** Accept only a value that is what we think it is: another build may write other things under the key. */
export function readShared(item: EphItem | null): SharedView | null {
  const v = item?.value as Partial<SharedView> | undefined
  if (!v || v.v !== 1 || ![v.cx, v.cy, v.z].every((n) => typeof n === 'number' && Number.isFinite(n)) || (v.z as number) <= 0) return null
  const l = (v.layers ?? {}) as Partial<Layers>
  return {
    v: 1,
    cx: v.cx as number,
    cy: v.cy as number,
    z: Math.min(20, Math.max(0.1, v.z as number)),
    layers: { pencil: l.pencil !== false, pen: l.pen !== false, image: l.image !== false },
    dim: v.dim !== false,
    hide: v.hide === true,
    months: Array.isArray(v.months) ? v.months.filter((m) => typeof m === 'string') : [],
    client: typeof v.client === 'string' ? v.client : undefined,
    from_ms: typeof v.from_ms === 'number' && Number.isFinite(v.from_ms) ? v.from_ms : undefined,
    to_ms: typeof v.to_ms === 'number' && Number.isFinite(v.to_ms) ? v.to_ms : null,
  }
}
