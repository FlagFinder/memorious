import { expect, test } from 'bun:test'
import { isMonthKey, monthLabel, periodSpan, periodsTouching, prevMonth, weekKey } from '../src/canvas/period'

// the same cases as crates/core/tests/ink.rs `week_keys_are_utc_iso_weeks_starting_monday`
const at = (y: number, m: number, d: number, h = 0) => new Date(Date.UTC(y, m - 1, d, h))

test('week keys are UTC ISO weeks starting Monday', () => {
  expect(weekKey(at(2026, 11, 24, 7))).toBe('2026-W48')
  expect(weekKey(at(2026, 11, 23, 0))).toBe('2026-W48')
  expect(weekKey(at(2026, 11, 22, 23))).toBe('2026-W47')
  expect(weekKey(at(2026, 1, 1, 12))).toBe('2026-W01')
  expect(weekKey(at(2025, 12, 29, 0))).toBe('2026-W01')
  expect(weekKey(at(2027, 1, 1, 0))).toBe('2026-W53')
})

test('previous period: weeks step back a week, legacy months a month', () => {
  expect(prevMonth('2026-W01')).toBe('2025-W52')
  expect(prevMonth('2026-W48')).toBe('2026-W47')
  expect(prevMonth('2026-01')).toBe('2025-12')
  expect(prevMonth('2026-11')).toBe('2026-10')
})

test('period keys: weeks and months, nothing else', () => {
  for (const ok of ['2026-W48', '2026-W01', '2026-W53', '2026-11']) expect(isMonthKey(ok)).toBe(true)
  for (const bad of ['2026-W00', '2026-W54', '2026-13', '2026-00', '2026-w48', '2026-W4', '']) expect(isMonthKey(bad)).toBe(false)
  expect(monthLabel('2026-W48')).toContain('week 48')
})

test('a period covers a UTC week (or a legacy month), and a range reaches the periods that overlap it', () => {
  const w48 = periodSpan('2026-W48')!
  expect(new Date(w48.start).toISOString()).toBe('2026-11-23T00:00:00.000Z')
  expect(w48.end - w48.start).toBe(7 * 86400000)
  expect(periodSpan('2026-11')).toEqual({ start: Date.UTC(2026, 10, 1), end: Date.UTC(2026, 11, 1) })
  expect(periodSpan('2026-12')!.end).toBe(Date.UTC(2027, 0, 1))
  expect(periodSpan('nope')).toBeNull()

  const keys = ['2026-W46', '2026-W47', '2026-W48', '2026-W49', '2026-10']
  const t = (y: number, m: number, d: number) => Date.UTC(y, m - 1, d)
  expect(periodsTouching(keys, t(2026, 11, 20), t(2026, 11, 24))).toEqual(['2026-W47', '2026-W48'])
  expect(periodsTouching(keys, t(2026, 11, 24), Infinity)).toEqual(['2026-W48', '2026-W49'])
  expect(periodsTouching(keys, t(2026, 10, 5), t(2026, 10, 6))).toEqual(['2026-10'])
  expect(periodsTouching(keys, t(2027, 1, 1), Infinity)).toEqual([])
})
