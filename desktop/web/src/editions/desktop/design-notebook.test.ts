import { describe, expect, it, vi } from 'vitest'

vi.mock('../../ipc/design', () => ({
  getDesignNotebook: vi.fn(async () => ({
    entries: [{ path: '/a.canopi', grant: 'g-1', name: 'A', plant_count: 1, section_id: null, sort_order: 0, updated_at: '2026-12-04T00:00:00Z', recent_id: null }],
    sections: [],
  })),
  getRecentFiles: vi.fn(async () => []),
  addDesignReferenceToNotebook: vi.fn(async () => {}),
  createNotebookSection: vi.fn(),
  renameNotebookSection: vi.fn(),
  deleteNotebookSection: vi.fn(),
  moveDesignReferenceToSection: vi.fn(),
  removeDesignReference: vi.fn(async () => {}),
  reorderNotebookSections: vi.fn(),
  reorderDesignReferences: vi.fn(),
  relocateDesignReference: vi.fn(),
}))

vi.mock('../../ipc/saved-object-stamps', () => ({
  getSavedObjectStamps: vi.fn(async () => []),
  createSavedObjectStamp: vi.fn(),
  renameSavedObjectStamp: vi.fn(),
  deleteSavedObjectStamp: vi.fn(),
  reorderSavedObjectStamps: vi.fn(async () => []),
  restoreSavedObjectStamp: vi.fn(async () => ({ id: 's1', name: 'S', payload_json: '{}', sort_order: 0, created_at: '', updated_at: '' })),
  exportSavedObjectStampCanopiFile: vi.fn(async () => '/out.canopi'),
  importSavedObjectStampCanopiFile: vi.fn(async () => ({})),
}))

import { createDesktopDesignNotebookStore } from './design-notebook'
import { createDesktopSavedStampStore } from './saved-stamps'

describe('desktop design-notebook and saved-stamps adapters', () => {
  it('delegates loadSnapshot, loadRecentDesigns, and removeEntry through ipc/design', async () => {
    const store = createDesktopDesignNotebookStore()
    const snapshot = await store.loadSnapshot()
    expect(snapshot.entries.map((e) => e.grant)).toEqual(['g-1'])
    expect(await store.loadRecentDesigns()).toEqual([])
    await expect(store.removeEntry('/a.canopi')).resolves.toBeUndefined()
  })

  it('delegates reorder, restore, exportCanopiFile, and importCanopiFile through ipc/saved-object-stamps', async () => {
    const store = createDesktopSavedStampStore()
    expect(await store.reorder(['s1'])).toEqual([])
    expect(await store.restore({ id: 's1', name: 'S', payload_json: '{}', sort_order: 0, created_at: '', updated_at: '' })).toEqual([])
    expect(await store.exportCanopiFile?.({}, 's.canopi')).toBe('/out.canopi')
    expect(await store.importCanopiFile?.()).toEqual({})
  })
})
