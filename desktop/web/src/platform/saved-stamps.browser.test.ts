import { describe, expect, it } from 'vitest'
import type { BrowserStorage } from './browser-record'
import { createBrowserSavedStampStore } from './saved-stamps.browser'

function memoryStorage(): BrowserStorage {
  const map = new Map<string, string>()
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => { map.set(key, value) },
    removeItem: (key) => { map.delete(key) },
  }
}

describe('browser saved-stamp store (2.1-M88)', () => {
  it('2.1-M88: panel order after create, import, or reorder equals order after reload', async () => {
    const storage = memoryStorage()
    let seq = 1
    const store = createBrowserSavedStampStore(storage, () => '2026-12-03T00:00:00.000Z', () => `stamp-${seq++}`)

    const a = await store.create('Guild A', '{"version":3}')
    const b = await store.create('Guild B', '{"version":3}')
    const c = await store.create('Guild C', '{"version":3}')
    expect([a.sort_order, b.sort_order, c.sort_order]).toEqual([0, 1, 2])

    const reordered = await store.reorder([c.id, a.id, b.id])
    expect(reordered.map((row) => row.id)).toEqual([c.id, a.id, b.id])

    // Fresh store instance reading the same storage simulates a full page reload.
    const reloaded = createBrowserSavedStampStore(storage)
    expect((await reloaded.list()).map((row) => row.id)).toEqual([c.id, a.id, b.id])
  })

  it('2.1-M88: restore(row) puts a deleted row back whole before the item that followed it, or at the end if gone', async () => {
    const storage = memoryStorage()
    let seq = 1
    const store = createBrowserSavedStampStore(storage, () => '2026-12-03T00:00:00.000Z', () => `stamp-${seq++}`)

    const a = await store.create('Guild A', '{"version":3,"a":1}')
    const b = await store.create('Guild B', '{"version":3,"b":2}')
    const c = await store.create('Guild C', '{"version":3,"c":3}')

    expect(await store.remove(b.id)).toBe(true)
    expect((await store.list()).map((row) => row.id)).toEqual([a.id, c.id])

    // Reorder while toast is up, then restore before the item that followed it (`c.id`).
    await store.reorder([c.id, a.id])
    const restoredBefore = await store.restore(b, c.id)
    expect(restoredBefore.map((row) => row.id)).toEqual([b.id, c.id, a.id])
    expect(restoredBefore[0]).toMatchObject({
      id: b.id,
      name: b.name,
      payload_json: b.payload_json,
      created_at: b.created_at,
    })

    // If the following item is gone, restore places the row at the end.
    await store.remove(b.id)
    const restoredEnd = await store.restore(b, 'missing-id')
    expect(restoredEnd.map((row) => row.id)).toEqual([c.id, a.id, b.id])
  })

  it('renames and deletes stamps and returns null/false for unknown ids', async () => {
    const storage = memoryStorage()
    const store = createBrowserSavedStampStore(storage, () => '2026-12-03T00:00:00.000Z', () => 'stamp-1')
    const created = await store.create('Old Name', '{"version":3}')
    const renamed = await store.rename(created.id, 'New Name')
    expect(renamed?.name).toBe('New Name')
    expect(await store.rename('missing', 'Nope')).toBeNull()
    expect(await store.remove('missing')).toBe(false)
    expect(await store.remove(created.id)).toBe(true)
    expect(await store.list()).toEqual([])
  })
})
