// @vitest-environment jsdom

import { render } from 'preact'
import { act } from 'preact/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const hasPorts = vi.hoisted(() => ({ value: true }))
const importFn = vi.hoisted(() => ({ value: undefined as (() => Promise<void>) | undefined }))

vi.mock('../../platform/edition-ports', () => ({
  hasEditionPorts: () => hasPorts.value,
  editionPorts: () => ({
    savedStamps: {
      list: async () => [],
      ...(importFn.value ? { importCanopiFile: importFn.value } : {}),
    },
  }),
}))

const { SavedStampsSection } = await import('./SavedStampsSection')

let container: HTMLElement

beforeEach(() => {
  container = document.createElement('div')
  document.body.appendChild(container)
})

afterEach(() => {
  render(null, container)
  container.remove()
})

describe('SavedStampsSection Web edition gate', () => {
  it('hides Import stamp when editionPorts().savedStamps.importCanopiFile is absent', async () => {
    hasPorts.value = true
    importFn.value = undefined
    await act(() => { render(<SavedStampsSection />, container) })
    const importBtn = container.querySelector('button[aria-label*="Import"], button[title*="Import"]')
    expect(importBtn).toBeNull()
  })

  it('shows Import stamp when editionPorts().savedStamps.importCanopiFile is present', async () => {
    hasPorts.value = true
    importFn.value = vi.fn(async () => undefined)
    await act(() => { render(<SavedStampsSection />, container) })
    const buttons = [...container.querySelectorAll('button')]
    expect(buttons.some((b) => (b.textContent ?? '').includes('Import') || (b.getAttribute('aria-label') ?? '').includes('Import'))).toBe(true)
  })
})
