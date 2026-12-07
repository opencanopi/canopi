import { beforeEach, describe, expect, it } from 'vitest'
import { runEscape } from '../keyboard/escape-chain'
import { selectPanel } from '../shell/state'
import { catchmentPick, catchmentPickState } from './catchment-pick'

describe('catchmentPickState machine', () => {
  beforeEach(() => {
    selectPanel('site-data')
    catchmentPick.cancel()
  })

  it('transitions idle -> picking -> computing -> idle and enforces maxOutlets', () => {
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })

    catchmentPick.start(2)
    expect(catchmentPickState.value).toEqual({ kind: 'picking', outlets: [], hoveredId: null, maxOutlets: 2 })

    const first = catchmentPick.add({ point: { lon: 2.35, lat: 48.85 }, elevationM: 120, snapped: true })
    const second = catchmentPick.add({ point: { lon: 2.36, lat: 48.86 } })
    const third = catchmentPick.add({ point: { lon: 2.37, lat: 48.87 } })
    expect(first).toEqual({ id: 1, point: { lon: 2.35, lat: 48.85 }, elevationM: 120, snapped: true })
    expect(second).toEqual({ id: 2, point: { lon: 2.36, lat: 48.86 } })
    expect(third).toBeNull()

    catchmentPick.setHovered(1)
    expect(catchmentPickState.value).toMatchObject({ kind: 'picking', hoveredId: 1 })
    catchmentPick.remove(1)
    expect(catchmentPickState.value).toMatchObject({ kind: 'picking', hoveredId: null, outlets: [second] })

    const confirmed = catchmentPick.finish()
    expect(confirmed).toEqual([second])
    expect(catchmentPickState.value).toEqual({ kind: 'computing', outlets: [second] })

    catchmentPick.cancel()
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })
  })

  it('ignores non-finite coordinates and returns idle when finishing with zero outlets', () => {
    catchmentPick.start(4)
    expect(catchmentPick.add({ point: { lon: Number.NaN, lat: 48.85 } })).toBeNull()
    expect(catchmentPick.finish()).toEqual([])
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })
  })

  it('cancels active picking on unmodified Esc (ADR 0020) and ignores Esc in text/modal focus', () => {
    catchmentPick.start(4)
    const esc = {
      type: 'keydown' as const,
      key: 'Escape',
      code: 'Escape',
      keyCode: 27,
      isComposing: false,
      repeat: false,
      shiftKey: false,
      ctrlKey: false,
      altKey: false,
      metaKey: false,
      defaultPrevented: false,
      cancelable: true,
      timeStamp: 0,
      preventDefault() {},
      stopPropagation() {},
      target: null,
    }

    expect(runEscape({ event: esc, focus: 'text' })).toBe(false)
    expect(catchmentPickState.value.kind).toBe('picking')

    expect(runEscape({ event: { ...esc, shiftKey: true }, focus: 'other' })).toBe(false)
    expect(catchmentPickState.value.kind).toBe('picking')

    expect(runEscape({ event: esc, focus: 'other' })).toBe(true)
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })

    catchmentPick.cancel()
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })
  })
})
