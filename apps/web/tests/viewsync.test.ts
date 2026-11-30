import { expect, test } from 'bun:test'
import { fromShared, readShared, toShared } from '../src/canvas/viewsync'

const rest = { layers: { pencil: true, pen: false, image: true }, dim: false, hide: true, months: ['2026-10'] }

test('the window is shared as its centre and zoom, so a smaller screen shows the same place at the same scale', () => {
  // an iPad: 1024x768 window, top-left at world (100, 50), zoom 2
  const shared = toShared({ x: 100, y: 50, z: 2 }, 1024, 768, rest)
  expect(shared.cx).toBe(100 + 1024 / 4)
  expect(shared.cy).toBe(50 + 768 / 4)
  // a phone: 390x844 window shows the same centre at the same zoom
  const phone = fromShared(shared, 390, 844)
  expect(phone.z).toBe(2)
  expect(phone.x + 390 / (2 * phone.z)).toBeCloseTo(shared.cx)
  expect(phone.y + 844 / (2 * phone.z)).toBeCloseTo(shared.cy)
  // and back on the iPad it is exactly where it was
  expect(fromShared(shared, 1024, 768)).toEqual({ x: 100, y: 50, z: 2 })
})

test('only a well-formed value is taken up, and the zoom stays in range', () => {
  const item = (value: unknown) => ({ key: 'canvas.view', device: 'dev-x', at_ms: 1, value, mine: false })
  expect(readShared(null)).toBeNull()
  expect(readShared(item({ v: 2, cx: 0, cy: 0, z: 1 }))).toBeNull()
  expect(readShared(item({ v: 1, cx: 'a', cy: 0, z: 1 }))).toBeNull()
  expect(readShared(item({ v: 1, cx: 0, cy: 0, z: 0 }))).toBeNull()
  const ok = readShared(item({ v: 1, cx: 5, cy: 6, z: 99, layers: { pen: false }, months: ['2026-10', 3] }))!
  expect(ok.z).toBe(20)
  expect(ok.layers).toEqual({ pencil: true, pen: false, image: true })
  expect(ok.dim).toBe(true)
  expect(ok.hide).toBe(false)
  expect(ok.months).toEqual(['2026-10'])
})
