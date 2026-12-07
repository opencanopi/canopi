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
  writeItemStream(itemId: string, chunks: AsyncIterable<Uint8Array> | Iterable<Uint8Array>): Promise<number>
  readItemBytes(itemId: string): Promise<Uint8Array | null>
  readItemRange(itemId: string, offset: number, length: number): Promise<Uint8Array | null>
  deleteItemBytes(itemId: string): Promise<void>
  sweepUnclaimed(claimedIds: ReadonlySet<string>): Promise<string[]>
  attachBfcacheHandlers(target?: Pick<Window, 'addEventListener' | 'removeEventListener'>): () => void
  readonly isLockHeld: boolean
}

interface WorkerRpcLike {
  postMessage(message: unknown, transfer?: Transferable[]): void
  addEventListener(type: 'message', listener: (event: MessageEvent) => void): void
  addEventListener(type: 'error', listener: (event: Event) => void): void
  removeEventListener(type: 'message', listener: (event: MessageEvent) => void): void
  removeEventListener(type: 'error', listener: (event: Event) => void): void
  terminate(): void
}

export function createOpfsLibraryStorage(options?: {
  readonly getRoot?: () => Promise<OpfsDirectoryHandleLike>
  readonly locks?: WebLocksLike | null
  readonly onLockLost?: () => void
  readonly createOpfsWorker?: () => WorkerRpcLike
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
  let opfsWorker: WorkerRpcLike | null = null
  let nextRpcId = 1

  function callWorker<T>(payload: Record<string, unknown>, transfer?: Transferable[]): Promise<T> {
    if (!opfsWorker && options?.createOpfsWorker) {
      opfsWorker = options.createOpfsWorker()
    }
    const worker = opfsWorker
    if (!worker) throw makeWebLibraryError('library_storage_unavailable', 'OPFS SQLite worker is not configured.', { user_may_retry: false })
    const id = nextRpcId++
    return new Promise<T>((resolve, reject) => {
      const cleanup = () => {
        worker.removeEventListener('message', onMessage)
        worker.removeEventListener('error', onError)
      }
      const onMessage = (event: MessageEvent<{ id?: number; ok?: boolean; result?: T; error?: string; errorCode?: string; errorName?: string }>) => {
        if (event.data?.id !== id) return
        cleanup()
        if (event.data.ok) {
          resolve(event.data.result as T)
        } else if (
          event.data.errorCode === 'quota_refused'
          || event.data.errorName === 'QuotaExceededError'
          || event.data.errorName === 'NS_ERROR_DOM_QUOTA_REACHED'
        ) {
          reject(makeWebLibraryError('quota_refused', event.data.error ?? 'Browser storage quota exceeded for store "library".', { store: 'library' }))
        } else {
          reject(new Error(event.data.error ?? 'OPFS SQLite worker error'))
        }
      }
      const onError = (event: Event) => {
        cleanup()
        if (opfsWorker === worker) opfsWorker = null
        const msg = (event as { message?: string }).message
        reject(new Error(msg ? `OPFS SQLite worker crashed: ${msg}` : 'OPFS SQLite worker crashed.'))
      }
      worker.addEventListener('message', onMessage)
      worker.addEventListener('error', onError)
      worker.postMessage({ id, ...payload }, transfer)
    })
  }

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

  function releaseWebLockOnly(): void {
    if (releaseHeldLock) {
      const fn = releaseHeldLock
      releaseHeldLock = null
      fn()
    } else {
      lockHeld = false
    }
  }

  function releaseLock(): void {
    releaseWebLockOnly()
    if (opfsWorker) {
      const worker = opfsWorker
      opfsWorker = null
      worker.terminate()
    }
  }

  return {
    get isLockHeld(): boolean {
      return lockHeld
    },

    acquireLock,
    releaseLock,

    async readIndex<T>(): Promise<T | null> {
      if (options?.createOpfsWorker) {
        return callWorker<T | null>({ op: 'readIndex' })
      }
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
      if (options?.createOpfsWorker) {
        await callWorker({ op: 'writeIndex', value })
        return
      }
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
      if (options?.createOpfsWorker) {
        const copy = new Uint8Array(bytes)
        await callWorker({ op: 'writeItemChunk', itemId, offset: 0, chunk: copy, truncate: true }, [copy.buffer])
        return
      }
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

    async writeItemStream(
      itemId: string,
      chunks: AsyncIterable<Uint8Array> | Iterable<Uint8Array>,
    ): Promise<number> {
      assertWriteLock()
      if (options?.createOpfsWorker) {
        let offset = 0
        for await (const chunk of chunks) {
          const copy = new Uint8Array(chunk)
          await callWorker(
            { op: 'writeItemChunk', itemId, offset, chunk: copy, truncate: offset === 0 },
            [copy.buffer],
          )
          offset += copy.byteLength
        }
        return offset
      }
      const parts: Uint8Array[] = []
      let total = 0
      for await (const chunk of chunks) {
        parts.push(chunk)
        total += chunk.byteLength
      }
      const merged = new Uint8Array(total)
      let pos = 0
      for (const part of parts) {
        merged.set(part, pos)
        pos += part.byteLength
      }
      const { items } = await ensureDirs()
      const handle = await items.getFileHandle(`${itemId}.bin`, { create: true })
      const writable = await handle.createWritable()
      await writable.write(merged)
      await writable.close()
      return total
    },

    async readItemBytes(itemId: string): Promise<Uint8Array | null> {
      if (options?.createOpfsWorker) {
        return callWorker<Uint8Array | null>({ op: 'readItemBytes', itemId })
      }
      const { items } = await ensureDirs()
      try {
        const handle = await items.getFileHandle(`${itemId}.bin`, { create: false })
        return new Uint8Array(await (await handle.getFile()).arrayBuffer())
      } catch (missingItem) {
        void missingItem
        return null
      }
    },

    async readItemRange(itemId: string, offset: number, length: number): Promise<Uint8Array | null> {
      if (options?.createOpfsWorker) {
        return callWorker<Uint8Array | null>({ op: 'readItemRange', itemId, offset, length })
      }
      const { items } = await ensureDirs()
      try {
        const handle = await items.getFileHandle(`${itemId}.bin`, { create: false })
        const file = await handle.getFile()
        const end = Math.min(file.size, offset + length)
        if (offset >= file.size) return new Uint8Array(0)
        return new Uint8Array(await file.slice(offset, end).arrayBuffer())
      } catch (missingItem) {
        void missingItem
        return null
      }
    },

    async deleteItemBytes(itemId: string): Promise<void> {
      assertWriteLock()
      if (options?.createOpfsWorker) {
        await callWorker({ op: 'deleteItemBytes', itemId })
        return
      }
      const { items } = await ensureDirs()
      try {
        await items.removeEntry(`${itemId}.bin`)
      } catch (alreadyDeleted) {
        void alreadyDeleted
      }
    },

    async sweepUnclaimed(claimedIds: ReadonlySet<string>): Promise<string[]> {
      assertWriteLock()
      if (options?.createOpfsWorker) {
        return callWorker<string[]>({ op: 'sweepUnclaimed', claimedIds: [...claimedIds] })
      }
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
        if (opfsWorker) {
          void callWorker({ op: 'close' }).catch(() => {}).finally(() => {
            releaseWebLockOnly()
          })
          return
        }
        releaseWebLockOnly()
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
