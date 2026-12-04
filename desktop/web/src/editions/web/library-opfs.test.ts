import { describe, expect, it } from 'vitest'
import { createBrowserDataLibraryPort } from './data-library'
import { createOpfsLibraryStorage } from './library-opfs'

type OpfsOptions = NonNullable<Parameters<typeof createOpfsLibraryStorage>[0]>
type OpfsDirectoryHandleLike = Awaited<ReturnType<NonNullable<OpfsOptions['getRoot']>>>
type OpfsFileHandleLike = Awaited<ReturnType<OpfsDirectoryHandleLike['getFileHandle']>>
type WebLocksLike = NonNullable<OpfsOptions['locks']>

function createFakeOpfsRoot(options?: { readonly failQuotaOnWrite?: boolean; readonly failIndexQuota?: boolean }): OpfsDirectoryHandleLike {
  const dirs = new Map<string, OpfsDirectoryHandleLike>()
  const files = new Map<string, Uint8Array>()

  const makeDir = (): OpfsDirectoryHandleLike => {
    const subDirs = new Map<string, OpfsDirectoryHandleLike>()
    const subFiles = new Map<string, Uint8Array>()
    return {
      async getDirectoryHandle(name: string, opts?: { create?: boolean }): Promise<OpfsDirectoryHandleLike> {
        let dir = subDirs.get(name)
        if (!dir) {
          if (!opts?.create) throw new Error(`Missing dir ${name}`)
          dir = makeDir()
          subDirs.set(name, dir)
        }
        return dir
      },
      async getFileHandle(name: string, opts?: { create?: boolean }): Promise<OpfsFileHandleLike> {
        if (!subFiles.has(name) && !opts?.create) throw new Error(`Missing file ${name}`)
        if (!subFiles.has(name)) subFiles.set(name, new Uint8Array())
        return {
          async getFile(): Promise<Blob> {
            const data = subFiles.get(name) ?? new Uint8Array()
            const copy = new Uint8Array(data.byteLength)
            copy.set(data)
            return new Blob([copy])
          },
          async createWritable() {
            let pending = new Uint8Array()
            return {
              async write(chunk: Uint8Array | string) {
                if (options?.failQuotaOnWrite || (options?.failIndexQuota && name === 'library-index.json')) {
                  throw Object.assign(new Error('Quota exceeded'), { name: 'QuotaExceededError' })
                }
                pending = typeof chunk === 'string' ? new TextEncoder().encode(chunk) : new Uint8Array(chunk)
              },
              async close() {
                subFiles.set(name, pending)
              },
            }
          },
        }
      },
      async removeEntry(name: string): Promise<void> {
        subFiles.delete(name)
        subDirs.delete(name)
      },
      async *keys(): AsyncIterable<string> {
        for (const key of subFiles.keys()) yield key
        for (const key of subDirs.keys()) yield key
      },
    }
  }

  void dirs
  void files
  return makeDir()
}

function createFakeWebLocks(): WebLocksLike & { readonly heldCount: number } {
  let rejectHolder: ((error: Error) => void) | null = null
  return {
    get heldCount(): number {
      return rejectHolder ? 1 : 0
    },
    async request<T>(
      name: string,
      opts: { ifAvailable?: boolean; steal?: boolean; mode?: 'exclusive' | 'shared' },
      callback: (lock: { readonly name: string } | null) => Promise<T> | T,
    ): Promise<T> {
      if (rejectHolder && opts.ifAvailable && !opts.steal) {
        return await callback(null)
      }
      if (rejectHolder && opts.steal) {
        const prev = rejectHolder
        rejectHolder = null
        prev(Object.assign(new Error('Lock stolen'), { name: 'AbortError' }))
      }
      const stolenPromise = new Promise<never>((_resolve, reject) => {
        rejectHolder = reject
      })
      try {
        return await Promise.race([Promise.resolve(callback({ name })), stolenPromise])
      } finally {
        rejectHolder = null
      }
    },
  }
}

describe('Web Data library OPFS storage, Web Lock, janitor, and bfcache (N5)', () => {
  it('persists index + item bytes and sweeps unclaimed item files on startup', async () => {
    const root = createFakeOpfsRoot()
    const storage = createOpfsLibraryStorage({ getRoot: async () => root, locks: null })

    await storage.writeIndex({ items: ['item-1'] })
    await storage.writeItemBytes('item-1', new Uint8Array([1, 2, 3, 4]))
    await storage.writeItemBytes('orphan-1', new Uint8Array([9, 9]))

    expect(await storage.readIndex<{ items: string[] }>()).toEqual({ items: ['item-1'] })
    expect(Array.from((await storage.readItemBytes('item-1')) ?? [])).toEqual([1, 2, 3, 4])

    const swept = await storage.sweepUnclaimed(new Set(['item-1']))
    expect(swept).toEqual(['orphan-1'])
    expect(await storage.readItemBytes('orphan-1')).toBeNull()
    expect(Array.from((await storage.readItemBytes('item-1')) ?? [])).toEqual([1, 2, 3, 4])
  })

  it('refuses with library_storage_unavailable (user_may_retry=false) when OPFS is unavailable (private browsing)', async () => {
    const storage = createOpfsLibraryStorage({
      getRoot: async () => {
        throw Object.assign(new Error('SecurityError'), { name: 'SecurityError' })
      },
      locks: null,
    })

    await expect(storage.readIndex()).rejects.toThrow('SecurityError')

    const noOpfs = createOpfsLibraryStorage({ locks: null })
    // In Node/jsdom without navigator.storage.getDirectory, default getRoot throws library_storage_unavailable
    try {
      await noOpfs.readIndex()
      expect.unreachable('expected library_storage_unavailable')
    } catch (error) {
      const err = error as { code?: string; user_may_retry?: boolean }
      expect(err.code).toBe('library_storage_unavailable')
      expect(err.user_may_retry).toBe(false)
    }
  })

  it('coordinates exclusive Web Lock: refuses second tab with library_held_elsewhere and allows "Use here" steal', async () => {
    const locks = createFakeWebLocks()
    const tab1 = createOpfsLibraryStorage({ getRoot: async () => createFakeOpfsRoot(), locks })
    const tab2 = createOpfsLibraryStorage({ getRoot: async () => createFakeOpfsRoot(), locks })

    await tab1.acquireLock()
    expect(tab1.isLockHeld).toBe(true)

    await expect(tab2.acquireLock()).rejects.toMatchObject({ code: 'library_held_elsewhere' })

    // "Use here" steals the lock; old holder's isLockHeld flips false and writes throw library_held_elsewhere
    await tab2.acquireLock({ steal: true })
    await Promise.resolve()
    expect(tab1.isLockHeld).toBe(false)
    await expect(tab1.writeIndex({ items: [] })).rejects.toMatchObject({ code: 'library_held_elsewhere' })
    expect(tab2.isLockHeld).toBe(true)
    tab2.releaseLock()
    expect(tab2.isLockHeld).toBe(false)
  })

  it('maps QuotaExceededError to quota_refused{store: library}', async () => {
    const storage = createOpfsLibraryStorage({
      getRoot: async () => createFakeOpfsRoot({ failQuotaOnWrite: true }),
      locks: null,
    })
    await expect(storage.writeItemBytes('big', new Uint8Array([1]))).rejects.toMatchObject({
      code: 'quota_refused',
      store: 'library',
    })
  })

  it('releases Web Lock on pagehide and re-acquires on persisted pageshow (Safari/Firefox bfcache)', async () => {
    const listeners = new Map<string, Set<EventListener>>()
    const fakeWindow = {
      addEventListener(type: string, fn: EventListener) {
        let set = listeners.get(type)
        if (!set) {
          set = new Set()
          listeners.set(type, set)
        }
        set.add(fn)
      },
      removeEventListener(type: string, fn: EventListener) {
        listeners.get(type)?.delete(fn)
      },
    }
    const locks = createFakeWebLocks()
    const storage = createOpfsLibraryStorage({ getRoot: async () => createFakeOpfsRoot(), locks })
    await storage.acquireLock()
    const detach = storage.attachBfcacheHandlers(fakeWindow)

    expect(storage.isLockHeld).toBe(true)
    for (const fn of listeners.get('pagehide') ?? []) fn(new Event('pagehide'))
    expect(storage.isLockHeld).toBe(false)
    await new Promise((r) => setTimeout(r, 0))

    const showEvent = Object.assign(new Event('pageshow'), { persisted: true })
    for (const fn of listeners.get('pageshow') ?? []) fn(showEvent)
    await new Promise((r) => setTimeout(r, 0))
    expect(storage.isLockHeld).toBe(true)

    detach()
    storage.releaseLock()
  })

  it('hydrates items + persisted renames across reload and sweeps orphan .bin files through BrowserDataLibraryPort', async () => {
    const root = createFakeOpfsRoot()
    const storage1 = createOpfsLibraryStorage({ getRoot: async () => root, locks: null })
    const port1 = createBrowserDataLibraryPort({ storage: storage1 })
    await port1.open()

    const { itemId } = await port1.admitImportBytes('Parcel DEM', new Uint8Array([1, 2, 3]), 'GroundElevation')
    await port1.renameItem(itemId, 'Renamed DEM')
    await storage1.writeItemBytes('orphan-99', new Uint8Array([9, 9]))
    port1.dispose()

    const storage2 = createOpfsLibraryStorage({ getRoot: async () => root, locks: null })
    const port2 = createBrowserDataLibraryPort({ storage: storage2 })
    const swept = await port2.open()
    expect(swept).toEqual(['orphan-99'])

    const snapshot = await port2.listLibrary()
    expect(snapshot.items.map((item) => [item.id, item.name])).toEqual([[itemId, 'Renamed DEM']])
    expect(await storage2.readItemBytes('orphan-99')).toBeNull()
    port2.dispose()
  })

  it('rolls back .bin and leaves zero phantom items when QuotaExceededError occurs during persistIndex', async () => {
    const root = createFakeOpfsRoot({ failIndexQuota: true })
    const storage = createOpfsLibraryStorage({ getRoot: async () => root, locks: null })
    const port = createBrowserDataLibraryPort({ storage })
    await port.open()

    await expect(
      port.admitImportBytes('Too Big Index', new Uint8Array([1, 2, 3]), 'GroundElevation'),
    ).rejects.toMatchObject({ code: 'quota_refused', store: 'library' })

    const snapshot = await port.listLibrary()
    expect(snapshot.items).toHaveLength(0)
    expect(await storage.sweepUnclaimed(new Set())).toEqual([])
    await storage.deleteItemBytes('non-existent')
    await storage.acquireLock()
    await storage.acquireLock()
    port.dispose()
  })
})
