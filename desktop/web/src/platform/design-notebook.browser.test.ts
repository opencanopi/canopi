import { describe, expect, it } from 'vitest'
import type { BrowserStorage } from './browser-record'
import { createBrowserDesignNotebookStore } from './design-notebook.browser'

function memoryStorage(): BrowserStorage {
  const map = new Map<string, string>()
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => { map.set(key, value) },
    removeItem: (key) => { map.delete(key) },
  }
}

describe('browser Design Notebook store (ED-06)', () => {
  it('ED-06: a Draft added to the Notebook on Web reopens from it', async () => {
    const storage = memoryStorage()
    const draftHomeKey = 'draft:2b5d2b3c-1111-4222-8333-444455556666'
    const store = createBrowserDesignNotebookStore(storage, () => '2026-12-03T03:00:00.000Z')

    const added = await store.put({
      homeKey: draftHomeKey,
      name: 'South Slope Orchard',
      notes: 'Mulch pear guild in autumn',
    })
    expect(added.homeKey).toBe(draftHomeKey)

    // Fresh store instance over the same storage simulates reopening after reload.
    const reopenedStore = createBrowserDesignNotebookStore(storage)
    const reopened = await reopenedStore.getByHomeKey(draftHomeKey)
    expect(reopened).toEqual(added)
    expect((await reopenedStore.list()).map((entry) => entry.homeKey)).toEqual([draftHomeKey])
  })

  it('updates an existing home key in place, moves it to the top, and removes cleanly', async () => {
    const storage = memoryStorage()
    let tick = 1
    const store = createBrowserDesignNotebookStore(storage, () => `2026-12-03T03:00:0${tick++}.000Z`)

    await store.put({ homeKey: 'draft:1', name: 'First', notes: 'Initial' })
    await store.put({ homeKey: 'draft:2', name: 'Second' })
    const updated = await store.put({ homeKey: 'draft:1', name: 'First (renamed)' })

    expect(updated.notes).toBe('Initial')
    expect((await store.list()).map((entry) => entry.homeKey)).toEqual(['draft:1', 'draft:2'])
    expect(await store.remove('missing')).toBe(false)
    expect(await store.remove('draft:1')).toBe(true)
    expect(await store.getByHomeKey('draft:1')).toBeNull()
  })
})
