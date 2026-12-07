// @vitest-environment jsdom

import { h, render } from 'preact'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { catchmentPick, catchmentPickState } from '../../../app/data-library/catchment-pick'
import { selectPanel } from '../../../app/shell/state'
import { SiteDataAnalyzeView } from './SiteDataAnalyzeView'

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

describe('SiteDataAnalyzeView', () => {
  it('lists unified Terrain and Water analyses, supports contour intervals, depression modes, and catchment picking', () => {
    const onRun = vi.fn()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)

    expect(host.textContent).toContain('Terrain')
    expect(host.textContent).toContain('Water')
    expect(host.textContent).toContain('Contour lines')
    expect(host.textContent).toContain('Water flow')
    expect(host.textContent).toContain('Catchments')

    const contoursBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Contour lines'))!
    contoursBtn.click()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)
    expect(host.textContent).toContain('50 cm')
    expect(host.textContent).toContain('5.0 m')
    expect(host.textContent).toContain('Base elevation: 0')
    Array.from(host.querySelectorAll('button')).find((b) => b.textContent === '5.0 m')!.click()

    const waterFlowBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Water flow'))!
    waterFlowBtn.click()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)
    expect(host.textContent).toContain('Breach')
    expect(host.textContent).toContain('Fill')
    Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Fill'))!.click()

    const catchmentBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Catchments'))!
    catchmentBtn.click()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)

    const pickBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Pick on map'))!
    pickBtn.click()
    expect(catchmentPickState.value.kind).toBe('picking')

    catchmentPick.add({ point: { lon: 2.35, lat: 48.85 } })
    catchmentPick.add({ point: { lon: 2.36, lat: 48.86 } })
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)
    expect(host.textContent).toContain('#1')
    const chip = host.querySelector('span[class*="outletChip"]')!
    chip.dispatchEvent(new MouseEvent('mouseover', { bubbles: true }))
    chip.dispatchEvent(new MouseEvent('mouseout', { bubbles: true }))
    host.querySelector<HTMLButtonElement>('button[aria-label="Remove outlet 2"]')!.click()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', onRunAnalysis: onRun }), host)

    const runBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Run analysis')!
    expect(runBtn.disabled).toBe(false)
    runBtn.click()
    expect(onRun).toHaveBeenCalledWith('hydrology.catchment', { outlets: '[[2.35,48.85]]' })
  })

  it('shows webOverLimit warning and suppresses picking and running', () => {
    const onRun = vi.fn()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', webOverLimit: true, onRunAnalysis: onRun }), host)
    expect(host.textContent).toContain('too large to analyze in the browser')

    const catchmentBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.includes('Catchments'))!
    catchmentBtn.click()
    render(h(SiteDataAnalyzeView, { sourceId: 'dem-1', webOverLimit: true, onRunAnalysis: onRun }), host)
    expect(host.textContent).not.toContain('Pick on map')

    const runBtn = Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Run analysis')!
    expect(runBtn.disabled).toBe(true)
  })
})
