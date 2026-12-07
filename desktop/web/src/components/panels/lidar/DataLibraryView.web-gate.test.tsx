// @vitest-environment jsdom

import { render } from 'preact'
import { act } from 'preact/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const capabilities = vi.hoisted(() => new Set<string>())

vi.mock('./LibraryPreview', () => ({
  LibraryPreview: () => null,
  usePreviewClient: () => null,
}))

vi.mock('../../../platform/edition-ports', () => ({
  hasEditionPorts: () => true,
  editionPorts: () => ({
    capabilities,
    dataLibrary: {
      listLibrary: async () => ({ items: [], engines: { raster: { available: true, version: 'web', detail: null }, geolibre: { available: false, version: null, detail: null } } }),
      diskUsage: async () => 0,
    },
  }),
}))

const { DataLibraryView } = await import('./DataLibraryView')

let container: HTMLElement

beforeEach(() => {
  container = document.createElement('div')
  document.body.appendChild(container)
})

afterEach(() => {
  render(null, container)
  container.remove()
})

describe('DataLibraryView Web edition gate', () => {
  it('hides Show in folder when capabilities lacks file-home', async () => {
    capabilities.clear()
    await act(() => { render(<DataLibraryView focusId={null} />, container) })
    expect(container.textContent).not.toContain('Show in folder')
  })

  it('shows Show in folder when capabilities includes file-home', async () => {
    capabilities.clear()
    capabilities.add('file-home')
    await act(() => { render(<DataLibraryView focusId={null} />, container) })
    expect(container.textContent).toContain('Show in folder')
  })
})
