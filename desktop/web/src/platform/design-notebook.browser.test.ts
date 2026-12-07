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

    await store.addDesignReference(draftHomeKey, { name: 'South Slope Orchard' } as never)

    // Fresh store instance over the same storage simulates reopening after reload.
    const reopenedStore = createBrowserDesignNotebookStore(storage)
    const snapshot = await reopenedStore.loadSnapshot()
    expect(snapshot.entries.map((entry) => entry.path)).toEqual([draftHomeKey])
    expect(snapshot.entries[0]?.grant).toBe(draftHomeKey)
    expect(snapshot.entries[0]?.name).toBe('South Slope Orchard')
    expect(snapshot.entries[0]?.updated_at).toBe('2026-12-03T03:00:00.000Z')
  })

  it('updates an existing home key in place, moves it to the top, and removes cleanly', async () => {
    const storage = memoryStorage()
    let tick = 1
    const store = createBrowserDesignNotebookStore(storage, () => `2026-12-03T03:00:0${tick++}.000Z`)

    await store.addDesignReference('draft:1', { name: 'First' } as never)
    await store.addDesignReference('draft:2', { name: 'Second' } as never)
    await store.addDesignReference('draft:1', { name: 'First (renamed)' } as never)

    const beforeRemove = await store.loadSnapshot()
    expect(beforeRemove.entries.map((entry) => entry.path)).toEqual(['draft:1', 'draft:2'])
    expect(beforeRemove.entries[0]?.name).toBe('First (renamed)')
    expect(beforeRemove.entries[1]?.name).toBe('Second')
    await store.removeEntry('missing')
    expect((await store.loadSnapshot()).entries).toHaveLength(2)
    await store.removeEntry('draft:1')
    const afterRemove = await store.loadSnapshot()
    expect(afterRemove.entries.map((entry) => entry.path)).toEqual(['draft:2'])
    expect(afterRemove.entries[0]?.name).toBe('Second')
  })
})
