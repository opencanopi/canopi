// editions/web/library-opfs.ts: OPFS storage, Web Lock coordination, startup janitor,
// and Safari/Firefox bfcache lifecycle for the Web Data library (N5, 2.1-M151, 2.1-Q171).

interface OpfsFileHandleLike {
  getFile(): Promise<Blob>
  createWritable(): Promise<{ write(data: Uint8Array | string): Promise<void>; close(): Promise<void> }>
}

interface OpfsDirectoryHandleLike {
  getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<OpfsDirectoryHandleLike>
  getFileHandle(name: string, options?: { create?: boolean }): Promise<OpfsFileHandleLike>
  removeEntry(name: string, options?: { recursive?: boolean }): Promise<void>
  keys(): AsyncIterable<string>
}

interface WebLocksLike {
  request<T>(
    name: string,
    options: { ifAvailable?: boolean; steal?: boolean; mode?: 'exclusive' | 'shared' },
    callback: (lock: { readonly name: string } | null) => Promise<T> | T,
  ): Promise<T>
}

type WebLibraryErrorCode =
  | 'library_storage_unavailable'
  | 'library_held_elsewhere'
  | 'quota_refused'
  | 'over_web_limit'

interface WebLibraryError extends Error {
  readonly code: WebLibraryErrorCode
  readonly user_may_retry?: boolean
  readonly store?: 'library'
  readonly limit?: number
}

function makeWebLibraryError(
  code: WebLibraryErrorCode,
  message: string,
  extra?: Partial<Pick<WebLibraryError, 'user_may_retry' | 'store' | 'limit'>>,
): WebLibraryError {
  return Object.assign(new Error(message), { code, ...extra })
}

const WEB_LIBRARY_LOCK_NAME = 'canopi-library'
const ROOT_DIR = 'canopi-library'
const ITEMS_DIR = 'items'
const INDEX_FILE = 'library-index.json'

function isQuotaError(error: unknown): boolean {
  if (!error || typeof error !== 'object') return false
  const name = (error as { name?: unknown }).name
  return name === 'QuotaExceededError' || name === 'NS_ERROR_DOM_QUOTA_REACHED'
}

export interface OpfsLibraryStorage {
  acquireLock(options?: { readonly steal?: boolean }): Promise<void>
  releaseLock(): void
  readIndex<T>(): Promise<T | null>
  writeIndex(value: unknown): Promise<void>
  writeItemBytes(itemId: string, bytes: Uint8Array): Promise<void>
  readItemBytes(itemId: string): Promise<Uint8Array | null>
  deleteItemBytes(itemId: string): Promise<void>
  sweepUnclaimed(claimedIds: ReadonlySet<string>): Promise<string[]>
  attachBfcacheHandlers(target?: Pick<Window, 'addEventListener' | 'removeEventListener'>): () => void
  readonly isLockHeld: boolean
}

export function createOpfsLibraryStorage(options?: {
  readonly getRoot?: () => Promise<OpfsDirectoryHandleLike>
  readonly locks?: WebLocksLike | null
  readonly onLockLost?: () => void
}): OpfsLibraryStorage {
  const getRoot = options?.getRoot ?? (async () => {
    const storage = typeof navigator !== 'undefined' ? navigator.storage : undefined
    if (!storage || typeof storage.getDirectory !== 'function') {
      throw makeWebLibraryError(
        'library_storage_unavailable',
        'Origin Private File System (OPFS) is unavailable in this browsing context.',
        { user_may_retry: false },
      )
    }
    try {
      return (await storage.getDirectory()) as unknown as OpfsDirectoryHandleLike
    } catch (openError) {
      void openError
      throw makeWebLibraryError(
        'library_storage_unavailable',
        'Origin Private File System (OPFS) could not be opened (private browsing or restricted storage).',
        { user_may_retry: false },
      )
    }
  })

  const locks: WebLocksLike | null = options?.locks !== undefined
    ? options.locks
    : (typeof navigator !== 'undefined' && 'locks' in navigator ? navigator.locks : null)

  let releaseHeldLock: (() => void) | null = null
  let lockHeld = false

  async function ensureDirs(): Promise<{ root: OpfsDirectoryHandleLike; items: OpfsDirectoryHandleLike }> {
    const opfs = await getRoot()
    const root = await opfs.getDirectoryHandle(ROOT_DIR, { create: true })
    const items = await root.getDirectoryHandle(ITEMS_DIR, { create: true })
    return { root, items }
  }

  function assertWriteLock(): void {
    if (locks && !lockHeld) {
      throw makeWebLibraryError(
        'library_held_elsewhere',
        'The Web Data library lock is not held by this tab. Choose "Use here" to take over.',
      )
    }
  }

  async function acquireLock(acquireOpts?: { readonly steal?: boolean }): Promise<void> {
    if (lockHeld && !acquireOpts?.steal) return
    if (!locks) {
      lockHeld = true
      return
    }
    if (releaseHeldLock) {
      releaseHeldLock()
      releaseHeldLock = null
      lockHeld = false
    }
    await new Promise<void>((resolve, reject) => {
      let settled = false
      const requestOptions: { ifAvailable?: boolean; steal?: boolean; mode: 'exclusive' } = acquireOpts?.steal
        ? { steal: true, mode: 'exclusive' }
        : { ifAvailable: true, mode: 'exclusive' }
      void locks.request(WEB_LIBRARY_LOCK_NAME, requestOptions, (lock) => {
        if (!lock) {
          settled = true
          reject(
            makeWebLibraryError(
              'library_held_elsewhere',
              'The Web Data library is currently open in another tab. Choose "Use here" to take over.',
            ),
          )
          return Promise.resolve()
        }
        lockHeld = true
        settled = true
        resolve()
        return new Promise<void>((release) => {
          releaseHeldLock = () => {
            lockHeld = false
            release()
          }
        })
      }).catch((error: unknown) => {
        const wasHeld = lockHeld
        lockHeld = false
        releaseHeldLock = null
        if (!settled) {
          settled = true
          reject(error)
        } else if (wasHeld) {
          options?.onLockLost?.()
        }
      })
    })
  }

  function releaseLock(): void {
    if (releaseHeldLock) {
      const fn = releaseHeldLock
      releaseHeldLock = null
      fn()
    } else {
      lockHeld = false
    }
  }

  return {
    get isLockHeld(): boolean {
      return lockHeld
    },

    acquireLock,
    releaseLock,

    async readIndex<T>(): Promise<T | null> {
      const { root } = await ensureDirs()
      try {
        const handle = await root.getFileHandle(INDEX_FILE, { create: false })
        const text = await (await handle.getFile()).text()
        return JSON.parse(text) as T
      } catch (missingIndex) {
        void missingIndex
        return null
      }
    },

    async writeIndex(value: unknown): Promise<void> {
      assertWriteLock()
      const { root } = await ensureDirs()
      try {
        const handle = await root.getFileHandle(INDEX_FILE, { create: true })
        const writable = await handle.createWritable()
        await writable.write(JSON.stringify(value))
        await writable.close()
      } catch (error) {
        if (isQuotaError(error)) {
          throw makeWebLibraryError('quota_refused', 'Browser storage quota exceeded for store "library".', { store: 'library' })
        }
        throw error
      }
    },

    async writeItemBytes(itemId: string, bytes: Uint8Array): Promise<void> {
      assertWriteLock()
      const { items } = await ensureDirs()
      try {
        const handle = await items.getFileHandle(`${itemId}.bin`, { create: true })
        const writable = await handle.createWritable()
        await writable.write(bytes)
        await writable.close()
      } catch (error) {
        if (isQuotaError(error)) {
          throw makeWebLibraryError('quota_refused', 'Browser storage quota exceeded for store "library".', { store: 'library' })
        }
        throw error
      }
    },

    async readItemBytes(itemId: string): Promise<Uint8Array | null> {
      const { items } = await ensureDirs()
      try {
        const handle = await items.getFileHandle(`${itemId}.bin`, { create: false })
        return new Uint8Array(await (await handle.getFile()).arrayBuffer())
      } catch (missingItem) {
        void missingItem
        return null
      }
    },

    async deleteItemBytes(itemId: string): Promise<void> {
      assertWriteLock()
      const { items } = await ensureDirs()
      try {
        await items.removeEntry(`${itemId}.bin`)
      } catch (alreadyDeleted) {
        void alreadyDeleted
      }
    },

    async sweepUnclaimed(claimedIds: ReadonlySet<string>): Promise<string[]> {
      assertWriteLock()
      const { items } = await ensureDirs()
      const swept: string[] = []
      for await (const name of items.keys()) {
        if (!name.endsWith('.bin')) continue
        const id = name.slice(0, -4)
        if (!claimedIds.has(id)) {
          await items.removeEntry(name)
          swept.push(id)
        }
      }
      return swept
    },

    attachBfcacheHandlers(target?: Pick<Window, 'addEventListener' | 'removeEventListener'>): () => void {
      const win = target ?? (typeof window !== 'undefined' ? window : undefined)
      if (!win) return () => {}
      const onPageHide = (): void => {
        releaseLock()
      }
      const onPageShow = (event: Event): void => {
        if ((event as PageTransitionEvent).persisted) {
          void acquireLock().catch(() => {
            // Another tab took the lock while this page was in bfcache; caller surfaces library_held_elsewhere on next write.
          })
        }
      }
      win.addEventListener('pagehide', onPageHide)
      win.addEventListener('pageshow', onPageShow)
      return () => {
        win.removeEventListener('pagehide', onPageHide)
        win.removeEventListener('pageshow', onPageShow)
      }
    },
  }
}
