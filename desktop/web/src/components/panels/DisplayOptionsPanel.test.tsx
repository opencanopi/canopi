// @vitest-environment jsdom

import { render } from 'preact'
import { act } from 'preact/test-utils'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { DisplayOptionsPanel } from './DisplayOptionsPanel'
import { currentDesign } from '../../app/document-session/store'
import { currentPlantDisplay, hiddenDisplayStrata } from '../../app/plant-display/state'
import { resetDisplayStrata } from '../../app/plant-display/actions'
import { isPlantStratumHidden } from '../../canvas/runtime/plant-display'
import type { CanopiFile } from '../../types/design'
import { replaceCurrentDesignState } from '../../__tests__/support/design-session-state'
import { setCurrentCanvasSession } from '../../canvas/session'
import {
  createTestCanvasCommandSurface,
  createTestCanvasDocumentSurface,
  createTestCanvasKeyboardPort,
} from '../../__tests__/support/canvas-runtime-surfaces'
import { createTestCanvasQuerySurface } from '../../__tests__/support/canvas-query-surface'
import { locale } from '../../app/settings/state'

describe('DisplayOptionsPanel', () => {
  let container: HTMLDivElement

  beforeEach(() => {
    locale.value = 'en'
    resetDisplayStrata()
    container = document.createElement('div')
    document.body.appendChild(container)
    const empty: CanopiFile = {
      version: 10,
      name: 'Display Options',
      description: null,
      plant_species_colors: {},
      layers: [],
      plants: [],
      zones: [],
      annotations: [],
      groups: [],
      consortiums: [],
      measurement_guides: [],
      stories: [],
      timeline: [],
      budget: [],
      budget_currency: 'EUR',
      created_at: '2026-01-01T00:00:00Z',
      updated_at: '2026-01-01T00:00:00Z',
    }
    replaceCurrentDesignState(empty, null, 'Display Options')
    setCurrentCanvasSession({
      commands: createTestCanvasCommandSurface(),
      queries: createTestCanvasQuerySurface(),
      documents: createTestCanvasDocumentSurface(),
      keyboard: createTestCanvasKeyboardPort(),
    })
  })

  afterEach(() => {
    render(null, container)
    container.remove()
    resetDisplayStrata()
  })

  function switchNamed(label: string): HTMLInputElement {
    const input = [...container.querySelectorAll<HTMLLabelElement>('label')]
      .find((node) => node.textContent?.includes(label))
      ?.querySelector<HTMLInputElement>('input[type="checkbox"]')
    if (!input) throw new Error(`Switch not found: ${label}`)
    return input
  }

  function radioNamed(groupLabel: string, label: string): HTMLButtonElement {
    const group = container.querySelector<HTMLElement>(`[role="radiogroup"][aria-label="${groupLabel}"]`)
    if (!group) throw new Error(`Radio group not found: ${groupLabel}`)
    const radio = [...group.querySelectorAll<HTMLButtonElement>('[role="radio"]')]
      .find((node) => node.textContent?.trim() === label)
    if (!radio) throw new Error(`Radio not found: ${label}`)
    return radio
  }

  function buttonNamed(label: string): HTMLButtonElement | undefined {
    return [...container.querySelectorAll<HTMLButtonElement>('button')]
      .find((node) => node.textContent?.trim() === label)
  }

  it('persists crown and zone display toggles in plant_display and omits defaults', async () => {
    await act(() => render(<DisplayOptionsPanel />, container))

    // Defaults: showCrowns=false, crownStyle=outline, showTrunkDot=false,
    // showZoneDimensions=false, showZoneArea=false, showZoneLabels=false.
    expect(switchNamed('Show mature crown circles').checked).toBe(false)
    expect(switchNamed('Show trunk center dot').checked).toBe(false)
    expect(switchNamed('Show edge dimensions').checked).toBe(false)
    expect(switchNamed('Show zone area').checked).toBe(false)
    expect(switchNamed('Show zone names').checked).toBe(false)

    await act(() => switchNamed('Show mature crown circles').click())
    await act(() => radioNamed('Crown style', 'Fill').click())
    await act(() => switchNamed('Show trunk center dot').click())
    await act(() => switchNamed('Show edge dimensions').click())
    await act(() => switchNamed('Show zone area').click())
    await act(() => switchNamed('Show zone names').click())

    expect(currentDesign.value?.plant_display).toMatchObject({
      show_crowns: true,
      crown_style: 'fill',
      show_trunk_dot: true,
      show_zone_dimensions: true,
      show_zone_area: true,
      show_zone_labels: true,
    })

    // Flipping back to defaults removes plant_display cleanly.
    await act(() => radioNamed('Crown style', 'Outline').click())
    await act(() => switchNamed('Show mature crown circles').click())
    await act(() => switchNamed('Show trunk center dot').click())
    await act(() => switchNamed('Show edge dimensions').click())
    await act(() => switchNamed('Show zone area').click())
    await act(() => switchNamed('Show zone names').click())

    expect(currentDesign.value?.plant_display).toBeUndefined()
  })

  it('toggles strata filter chips as session-only inspection without touching the Design', async () => {
    await act(() => render(<DisplayOptionsPanel />, container))

    const emergent = buttonNamed('Emergent')!
    const unassigned = buttonNamed('Unassigned')!
    expect(emergent.getAttribute('aria-pressed')).toBe('true')
    expect(unassigned.getAttribute('aria-pressed')).toBe('true')
    expect(buttonNamed('Show all')).toBeUndefined()

    await act(() => emergent.click())
    await act(() => unassigned.click())

    const displayWithStrata = {
      ...currentPlantDisplay.value,
      strata: new Map([
        ['Castanea sativa', 'emergent' as const],
        ['Malus domestica', 'high' as const],
      ]),
    }
    expect([...hiddenDisplayStrata.value]).toEqual(['emergent', 'none'])
    expect(isPlantStratumHidden('Castanea sativa', displayWithStrata)).toBe(true)
    expect(isPlantStratumHidden('Mentha spicata', displayWithStrata)).toBe(true)
    expect(isPlantStratumHidden('Malus domestica', displayWithStrata)).toBe(false)
    expect(emergent.getAttribute('aria-pressed')).toBe('false')
    expect(unassigned.getAttribute('aria-pressed')).toBe('false')
    // Session-only: never written to the Design.
    expect(currentDesign.value?.plant_display).toBeUndefined()
    expect(JSON.stringify(currentDesign.value?.extra ?? {})).not.toContain('emergent')

    await act(() => buttonNamed('Show all')!.click())
    expect(hiddenDisplayStrata.value.size).toBe(0)
    expect(emergent.getAttribute('aria-pressed')).toBe('true')

    // Opening a different Design resets session-only hidden strata.
    await act(() => emergent.click())
    expect(hiddenDisplayStrata.value.size).toBe(1)
    await act(() => replaceCurrentDesignState({
      version: 10,
      name: 'Other Design',
      description: null,
      plant_species_colors: {},
      layers: [],
      plants: [],
      zones: [],
      annotations: [],
      groups: [],
      consortiums: [],
      measurement_guides: [],
      stories: [],
      timeline: [],
      budget: [],
      budget_currency: 'EUR',
      created_at: '2026-01-02T00:00:00Z',
      updated_at: '2026-01-02T00:00:00Z',
    }, null, 'Other Design'))
    expect(hiddenDisplayStrata.value.size).toBe(0)
  })
})
