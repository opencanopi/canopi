import { describe, expect, it } from 'vitest'
import type { BrowserStorage } from './browser-record'
import { createBrowserSpeciesListsStore } from './species-lists.browser'

function memoryStorage(): BrowserStorage {
  const map = new Map<string, string>()
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => { map.set(key, value) },
    removeItem: (key) => { map.delete(key) },
  }
}

describe('browser species user-lists store (2.1-Q131, 2.1-Q102)', () => {
  it('toggles favorites and persists them across reload', async () => {
    const storage = memoryStorage()
    const store = createBrowserSpeciesListsStore(storage, () => '2026-12-03T04:00:00.000Z')

    expect(await store.toggleFavorite('Malus domestica')).toBe(true)
    expect(await store.toggleFavorite('Pyrus communis')).toBe(true)

    const reloaded = createBrowserSpeciesListsStore(storage)
    expect((await reloaded.listFavorites()).map((entry) => entry.canonical_name)).toEqual([
      'Pyrus communis',
      'Malus domestica',
    ])

    expect(await reloaded.toggleFavorite('Pyrus communis')).toBe(false)
    expect((await reloaded.listFavorites()).map((entry) => entry.canonical_name)).toEqual(['Malus domestica'])
  })

  it('records recently viewed deduped, most-recent-first, and capped at 50 entries', async () => {
    const storage = memoryStorage()
    let tick = 0
    const store = createBrowserSpeciesListsStore(storage, () => `2026-12-03T04:00:${String(tick++).padStart(2, '0')}.000Z`)

    for (let i = 0; i < 55; i += 1) {
      await store.recordRecentlyViewed(`Species ${i}`)
    }
    const list = await store.listRecentlyViewed()
    expect(list).toHaveLength(50)
    expect(list[0]?.canonical_name).toBe('Species 54')

    // Re-recording an existing species moves it to the front without duplicating it.
    await store.recordRecentlyViewed('Species 10')
    const afterRevisit = await store.listRecentlyViewed(3)
    expect(afterRevisit.map((entry) => entry.canonical_name)).toEqual(['Species 10', 'Species 54', 'Species 53'])
  })
})
