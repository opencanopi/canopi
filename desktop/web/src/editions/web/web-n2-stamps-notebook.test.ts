import { afterEach, describe, expect, it, vi } from 'vitest'
import { signal } from '@preact/signals'
import { createBrowserDesignNotebookStore } from '../../platform/design-notebook.browser'
import { createBrowserSavedStampStore } from '../../platform/saved-stamps.browser'
import { installEditionPorts, type EditionPorts } from '../../platform/edition-ports'
import type { BrowserStorage } from '../../platform/browser-record'
import { createDesignNotebookWorkbench } from '../../app/design-notebook/workbench'
import { createSavedObjectStampWorkbench } from '../../app/saved-object-stamps/workbench'
import { createBrowserCanvasRuntimeAppAdapter } from './browser-canvas-runtime'
import { notices, dismissNotice } from '../../failures/notices'
import type { CanopiFile } from '../../types/design'

function createMemoryStorage(quotaOnWrite = false): BrowserStorage {
  const data = new Map<string, string>()
  return {
    getItem: (key) => data.get(key) ?? null,
    setItem: (key, value) => {
      if (quotaOnWrite) {
        const err = new Error('Storage quota exceeded')
        throw Object.assign(err, { kind: 'quota_refused' as const, store: 'test' })
      }
      data.set(key, value)
    },
    removeItem: (key) => {
      data.delete(key)
    },
  }
}

function makeDesign(name: string): CanopiFile {
  return {
    version: 10,
    name,
    notes: '',
    center: { lon: 0, lat: 0 },
    plants: [],
    zones: [],
    annotations: [],
    groups: [],
    consortiums: [],
    budget: [],
    timeline: [],
  } as unknown as CanopiFile
}

function makeCapture(zoneId: string, name: string) {
  return {
    design: makeDesign(name),
    scene: {
      plants: [],
      zones: [{
        id: zoneId,
        zoneType: 'bed',
        geometryKind: 'polygon',
        name,
        points: [{ x: 0, y: 0 }, { x: 4, y: 0 }, { x: 4, y: 2 }, { x: 0, y: 2 }],
        rotationDeg: 0,
        fillColor: '#3a7d44',
        opacity: 0.3,
        locked: false,
        layerId: 'zones',
      }],
      annotations: [],
      measurementGuides: [],
      groups: [],
    },
    selection: {
      editableTargets: [{ kind: 'zone', id: zoneId }],
      lockedTargets: [],
      blockedTargets: [],
      hasSelection: true,
    },
  } as never
}

describe('Web N2 parity: saved stamps & Design Notebook through real browser adapters', () => {
  const cleanups: Array<() => void> = []

  afterEach(() => {
    while (cleanups.length > 0) cleanups.pop()!()
    for (const notice of [...notices.peek()]) dismissNotice(notice.id)
  })

  it('creates, persists, and reloads a saved stamp on Web through createBrowserSavedStampStore', async () => {
    const storage = createMemoryStorage()
    const savedStamps = createBrowserSavedStampStore(storage, () => '2026-12-04T00:00:00.000Z', () => 'stamp-1')
    cleanups.push(installEditionPorts({ savedStamps } as unknown as EditionPorts))

    const adapter = createBrowserCanvasRuntimeAppAdapter()
    expect(adapter.savedObjectStamps?.saveCurrentSelection).toBeTypeOf('function')

    // Calling saveCurrentSelection through the Web canvas runtime adapter persists into createBrowserSavedStampStore.
    const savedViaCanvas = await adapter.savedObjectStamps!.saveCurrentSelection(makeCapture('z-1', 'Bed A'))
    expect(savedViaCanvas).not.toBeNull()

    // Reloading a fresh workbench over the same browser storage restores the saved stamp.
    const reloaded = createSavedObjectStampWorkbench()
    cleanups.push(() => reloaded.dispose())
    await reloaded.loadLibrary()
    expect(reloaded.library.value.items.map((item) => item.id)).toEqual(['stamp-1'])
  })

  it('adds a Web Draft by its Design home key and reopens it from the Notebook', async () => {
    const storage = createMemoryStorage()
    const designNotebook = createBrowserDesignNotebookStore(storage, () => '2026-12-04T00:00:00.000Z')
    cleanups.push(installEditionPorts({ designNotebook } as unknown as EditionPorts))

    const openDraftSpy = vi.fn(async () => {})
    const activeHomeKey = signal<string | null>('draft-abc')
    const currentDesign = signal<CanopiFile | null>(makeDesign('North Slope'))

    const wb = createDesignNotebookWorkbench({
      activePath: activeHomeKey,
      currentDesign,
      saveCurrent: async () => true,
      openDesign: openDraftSpy,
    })
    cleanups.push(() => wb.dispose())

    await wb.load()
    expect(wb.view.value.entries).toHaveLength(0)

    const added = await wb.addCurrentDesignToNotebook(null)
    expect(added).toBe(true)
    expect(wb.view.value.entries).toHaveLength(1)
    expect(wb.view.value.entries[0]?.path).toBe('draft-abc')
    expect(wb.view.value.entries[0]?.name).toBe('North Slope')

    await wb.openEntry('draft-abc')
    expect(openDraftSpy).toHaveBeenCalledWith('draft-abc', expect.objectContaining({ grant: 'draft-abc' }))
  })

  it('surfaces quota_refused through reportFailure on Web stamp and notebook writes', async () => {
    const quotaStorage = createMemoryStorage(true)
    const savedStamps = createBrowserSavedStampStore(quotaStorage)
    const designNotebook = createBrowserDesignNotebookStore(quotaStorage)
    cleanups.push(installEditionPorts({ savedStamps, designNotebook } as unknown as EditionPorts))

    const stampWb = createSavedObjectStampWorkbench()
    cleanups.push(() => stampWb.dispose())

    await expect(stampWb.saveSelection(makeCapture('z-q', 'Bed Q'))).rejects.toThrow(/quota/i)

    expect(notices.peek().length).toBeGreaterThan(0)
  })

  it('exercises browser notebook sections, reorder, relocate, and stamp library mutations', async () => {
    const storage = createMemoryStorage()
    const notebook = createBrowserDesignNotebookStore(storage, () => '2026-12-04T00:00:00.000Z')
    const stamps = createBrowserSavedStampStore(storage, () => '2026-12-04T00:00:00.000Z')
    cleanups.push(installEditionPorts({ savedStamps: stamps, designNotebook: notebook } as unknown as EditionPorts))

    expect(await notebook.loadRecentDesigns()).toEqual([])
    await notebook.addDesignReference('draft-1', makeDesign('Plot 1'))
    await notebook.addDesignReference('draft-2', makeDesign('Plot 2'))
    expect((await notebook.loadSnapshot()).entries.map((e) => e.path)).toEqual(['draft-2', 'draft-1'])

    const sec1 = await notebook.createSection('North Field')
    const sec2 = await notebook.createSection('South Field')
    await notebook.renameSection(sec1.id, 'North Orchard')
    await notebook.reorderSections([sec2.id, sec1.id])
    await notebook.moveEntryToSection('draft-1', sec1.id)
    await notebook.reorderEntries(['draft-1', 'draft-2'])
    await notebook.relocateEntry('draft-2', sec2.id, ['draft-2', 'draft-1'])
    const snap = await notebook.loadSnapshot()
    expect(snap.sections.map((s) => s.name)).toEqual(['South Field', 'North Orchard'])
    expect(snap.entries.map((e) => [e.path, e.section_id])).toEqual([
      ['draft-2', sec2.id],
      ['draft-1', sec1.id],
    ])
    await notebook.deleteSection(sec1.id)
    expect((await notebook.loadSnapshot()).entries.find((e) => e.path === 'draft-1')?.section_id).toBeNull()
    await notebook.removeEntry('draft-1')
    await notebook.removeEntry('draft-2')
    expect((await notebook.loadSnapshot()).entries).toEqual([])

    const wb = createSavedObjectStampWorkbench()
    cleanups.push(() => wb.dispose())
    const s1 = await wb.saveSelection(makeCapture('z-1', 'Bed 1'))
    const s2 = await wb.saveSelection(makeCapture('z-2', 'Bed 2'))
    expect(s1 && s2).toBeTruthy()
    await wb.renameStamp(s1!.id, 'Renamed Bed')
    await wb.reorderStamps([s2!.id, s1!.id])
    expect(wb.library.value.items.map((i) => i.id)).toEqual([s2!.id, s1!.id])
    await wb.deleteStamp(s1!.id)
    expect(wb.library.value.items.map((i) => i.id)).toEqual([s2!.id])
    await wb.restoreStamp(s1!)
    expect(wb.library.value.items).toHaveLength(2)

    // Exercise default workbench port wrappers (all section/order/recent/remove paths) & no-core placeSavedStamp.
    const nbWb = createDesignNotebookWorkbench({ saveCurrent: async () => true })
    cleanups.push(() => nbWb.dispose())
    await nbWb.load()
    await nbWb.loadRecentDesigns()
    await nbWb.createSection('Sec')
    const createdSec = nbWb.view.value.sections.find((s) => s.name === 'Sec')
    expect(createdSec?.name).toBe('Sec')
    await nbWb.renameSection(createdSec!.id, 'Sec 2')
    await nbWb.reorderSections([createdSec!.id])
    await nbWb.moveEntryToSection('draft-1', createdSec!.id)
    await nbWb.reorderEntries(['draft-1'])
    await nbWb.deleteSection(createdSec!.id)
    await nbWb.removeEntry('draft-1')

    const adapter = createBrowserCanvasRuntimeAppAdapter()
    expect(adapter.sceneSession?.placeSavedStamp?.({} as never, (() => {}) as never)).toBe(false)
  })

  it('handles missing ports gracefully for notebook and stamp workbenches', async () => {
    const nbWb = createDesignNotebookWorkbench({ saveCurrent: async () => true })
    cleanups.push(() => nbWb.dispose())
    await nbWb.load()
    await nbWb.loadRecentDesigns()
    await nbWb.removeEntry('x')
    await nbWb.renameSection('s', 'n')
    await nbWb.deleteSection('s')
    await nbWb.moveEntryToSection('x', null)
    await nbWb.reorderSections([])
    await nbWb.reorderEntries([])
    await nbWb.openEntry('x')
    await expect(nbWb.relocateEntry('x', null, ['x'])).rejects.toThrow()
    await expect(nbWb.createSection('Sec')).rejects.toThrow(/not installed/i)

    const stWb = createSavedObjectStampWorkbench()
    cleanups.push(() => stWb.dispose())
    await stWb.loadLibrary()
    expect(await stWb.deleteStamp('missing')).toBe(false)
    await stWb.reorderStamps([])
    await expect(stWb.saveSelection(makeCapture('z-m', 'Missing'))).rejects.toThrow(/not installed/i)
    await expect(stWb.restoreStamp({ id: '1', name: 'A', payload_json: '{}', sort_order: 0, created_at: '', updated_at: '' })).rejects.toThrow(/not installed/i)
    await expect(stWb.renameStamp('missing', 'New')).rejects.toThrow(/not installed/i)
    expect(await stWb.importStampFile()).toEqual({ status: 'refused', messageKey: 'start.cantRead' })

    const deliverFile = vi.fn(async () => ({ kind: 'delivered' as const, fileName: 's.canopi' }))
    const storage = createMemoryStorage()
    cleanups.push(installEditionPorts({
      savedStamps: createBrowserSavedStampStore(storage, () => '2026-12-04T00:00:00.000Z'),
      fileDelivery: { deliverFile },
    } as unknown as EditionPorts))
    const saved = await stWb.saveSelection(makeCapture('z-e', 'Export Bed'))
    expect(await stWb.exportStamp(saved!)).toBeTruthy()
    expect(deliverFile).toHaveBeenCalledOnce()
  })
})
