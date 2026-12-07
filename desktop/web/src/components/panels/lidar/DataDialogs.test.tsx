// @vitest-environment jsdom

import type { Signal } from '@preact/signals'
import { render } from 'preact'
import { act } from 'preact/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { LibrarySnapshot } from '../../../generated/contracts'
import { librarySnapshot, sourceItem } from '../../../__tests__/support/library-fixtures'

const mockedStore = vi.hoisted(() => ({ currentDesign: undefined as Signal<unknown> | undefined }))

vi.mock('../../../app/document-session/store', async () => {
  const { signal } = await import('@preact/signals')
  mockedStore.currentDesign = signal<unknown>(null)
  return { currentDesign: mockedStore.currentDesign, designSessionStore: { sessionIdentity: signal<object>({}) } }
})

vi.mock('../../../app/shell/modal-layer', () => ({
  holdModalLayer: () => () => {},
  registerModalInertRegion: () => () => {},
}))

vi.mock('../../../app/data-library/actions', () => ({
  addToDesign: vi.fn(),
  runAnalysis: vi.fn().mockResolvedValue({ definition_id: 'adef-new', job_id: 'job', item_ids: ['new'] }),
  chooseImportFiles: vi.fn(),
}))

import { analyzeItem, closeDataDialog } from '../../../app/data-library/library-navigation'
import { lidarLibrary } from '../../../app/data-library/library-store'
import { DataDialogs } from './DataDialogs'

describe('DataDialogs Analyze prefill', () => {
  let host: HTMLDivElement

  beforeEach(() => {
    host = document.createElement('div')
    document.body.appendChild(host)
  })

  afterEach(async () => {
    await act(() => {
      closeDataDialog()
      render(null, host)
    })
    host.remove()
    lidarLibrary.value = null
    mockedStore.currentDesign!.value = null
  })

  it('forwards caller prefill (e.g. Site Data picked catchment outlets) into AnalyzeDialog and enables Run', async () => {
    const outletsJson = JSON.stringify([[4.9, 52.3], [4.91, 52.31]])
    const snapshot: LibrarySnapshot = librarySnapshot([
      sourceItem('a', 'Ground', {
        offers: [{ analysis_id: 'hydrology.catchment', unavailable: null }],
      }),
    ])
    lidarLibrary.value = snapshot
    mockedStore.currentDesign!.value = {
      schema_version: 1,
      design_id: 'd1',
      name: 'Garden',
      site_data: {
        visible: true,
        entries: [{ kind: 'Source', id: 'a', visible: true, opacity: 1, display: { kind: 'Terrain', colormap: 'viridis', reversed: false } }],
      },
    }

    await act(() => {
      render(<DataDialogs />, host)
      analyzeItem('a', {
        analysisId: 'hydrology.catchment',
        prefill: { name: '', values: { outlets: outletsJson }, outputs: {} },
      })
    })

    const outletsInput = Array.from(host.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('form input, form textarea'))
      .find((el) => el.value === outletsJson)
    expect(outletsInput?.value).toBe(outletsJson)
    const runButton = Array.from(host.querySelectorAll<HTMLButtonElement>('button')).find((b) => b.textContent?.trim() === 'Run')
    expect(runButton?.disabled).toBe(false)
  })
})
