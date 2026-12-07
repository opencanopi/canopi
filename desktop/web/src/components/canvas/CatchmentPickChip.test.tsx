// @vitest-environment jsdom

import { h, render } from 'preact'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { catchmentPick, catchmentPickState } from '../../app/data-library/catchment-pick'
import { selectPanel } from '../../app/shell/state'
import { CatchmentPickChip } from './CatchmentPickChip'

let host: HTMLDivElement

beforeEach(() => {
  selectPanel('site-data')
  catchmentPick.cancel()
  host = document.createElement('div')
  document.body.appendChild(host)
})

afterEach(() => {
  render(null, host)
  host.remove()
  catchmentPick.cancel()
})

describe('CatchmentPickChip', () => {
  it('renders nothing while idle, and shows prompt, count, Done, Cancel, and Esc while picking', () => {
    render(h(CatchmentPickChip, null), host)
    expect(host.textContent).toBe('')

    catchmentPick.start(4)
    render(h(CatchmentPickChip, null), host)
    expect(host.textContent).toContain('Click streams for outlets')
    expect(host.textContent).toContain('0 picked')
    const doneBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Done')!
    expect(doneBtn.disabled).toBe(true)

    catchmentPick.add({ point: { lon: 2.35, lat: 48.85 } })
    render(h(CatchmentPickChip, null), host)
    expect(host.textContent).toContain('1 picked')
    expect(doneBtn.disabled).toBe(false)

    doneBtn.click()
    expect(catchmentPickState.value.kind).toBe('computing')
  })

  it('cancels picking when Cancel is clicked', () => {
    catchmentPick.start(4)
    render(h(CatchmentPickChip, null), host)
    const cancelBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Cancel')!
    cancelBtn.click()
    expect(catchmentPickState.value).toEqual({ kind: 'idle' })
  })
})
