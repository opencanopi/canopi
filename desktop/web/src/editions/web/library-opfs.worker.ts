// editions/web/library-opfs.worker.ts: Lazy-loaded OPFS SQLite (canopi-library v26) +
// chunked byte-stream raster I/O worker for Web Edition (2.1.5 Stream 4).

import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import {
  CATALOGUE_FILENAME,
  initV26Catalogue,
  readV26ItemEntries,
  writeV26ItemEntries,
  type SqliteDbLike,
} from './library-sqlite-schema'

type WorkerRequest =
  | { readonly id: number; readonly op: 'open' }
  | { readonly id: number; readonly op: 'close' }
  | { readonly id: number; readonly op: 'readIndex' }
  | { readonly id: number; readonly op: 'writeIndex'; readonly value: unknown }
  | { readonly id: number; readonly op: 'writeItemChunk'; readonly itemId: string; readonly offset: number; readonly chunk: Uint8Array; readonly truncate?: boolean }
  | { readonly id: number; readonly op: 'readItemRange'; readonly itemId: string; readonly offset: number; readonly length: number }
  | { readonly id: number; readonly op: 'readItemBytes'; readonly itemId: string }
  | { readonly id: number; readonly op: 'deleteItemBytes'; readonly itemId: string }
  | { readonly id: number; readonly op: 'sweepUnclaimed'; readonly claimedIds: readonly string[] }

interface SahPoolUtilLike {
  readonly OpfsSAHPoolDb: new (filename: string) => unknown
  pauseVFS(): Promise<void> | void
  unpauseVFS(): Promise<void> | void
}

interface SyncAccessHandleLike {
  truncate(newSize: number): void
  write(buffer: ArrayBufferView, options?: { readonly at?: number }): number
  flush(): void
  close(): void
}

let poolUtilPromise: Promise<SahPoolUtilLike> | null = null
let cachedPoolUtil: SahPoolUtilLike | null = null
let activeDb: SqliteDbLike | null = null
let vfsPaused = false

async function ensurePoolUtil(): Promise<SahPoolUtilLike> {
  if (cachedPoolUtil) return cachedPoolUtil
  if (!poolUtilPromise) {
    poolUtilPromise = (async () => {
      // Probe OPFS root before installing sqlite-wasm's SAHPool VFS so ephemeral/private contexts fail cleanly without console.error noise.
      if (typeof navigator !== 'undefined' && typeof navigator.storage?.getDirectory === 'function') await navigator.storage.getDirectory()
      const noop = () => {}
      const sqlite3 = await (Reflect.apply(sqlite3InitModule, undefined, [
        { print: noop, printErr: noop },
      ]) as ReturnType<typeof sqlite3InitModule>)
      if (typeof sqlite3.installOpfsSAHPoolVfs !== 'function') {
        throw new Error('OPFS SAHPool VFS is unavailable in this browsing context.')
      }
      const util = (await sqlite3.installOpfsSAHPoolVfs({
        directory: '/canopi-library-sqlite',
        initialCapacity: 6,
      })) as unknown as SahPoolUtilLike
      cachedPoolUtil = util
      return util
    })().catch((err: unknown) => {
      poolUtilPromise = null
      throw err
    })
  }
  return poolUtilPromise
}

async function openDb(): Promise<SqliteDbLike> {
  if (activeDb) return activeDb
  const poolUtil = await ensurePoolUtil()
  if (vfsPaused) {
    await poolUtil.unpauseVFS()
    vfsPaused = false
  }
  const db = new poolUtil.OpfsSAHPoolDb(`/${CATALOGUE_FILENAME}`) as SqliteDbLike
  initV26Catalogue(db)
  activeDb = db
  return db
}

async function closeDb(): Promise<void> {
  if (activeDb?.close) activeDb.close()
  activeDb = null
  if (cachedPoolUtil && !vfsPaused) {
    await cachedPoolUtil.pauseVFS()
    vfsPaused = true
  }
}

async function getItemsDir(): Promise<FileSystemDirectoryHandle> {
  const opfs = await navigator.storage.getDirectory()
  const root = await opfs.getDirectoryHandle('canopi-library', { create: true })
  return root.getDirectoryHandle('items', { create: true })
}

async function writeChunkToHandle(
  handle: FileSystemFileHandle,
  chunk: Uint8Array,
  offset: number,
  truncate: boolean,
): Promise<void> {
  const syncCapable = handle as unknown as { createSyncAccessHandle?: () => Promise<SyncAccessHandleLike> }
  if (typeof syncCapable.createSyncAccessHandle === 'function') {
    const access = await syncCapable.createSyncAccessHandle()
    try {
      if (truncate) access.truncate(0)
      access.write(chunk, { at: offset })
      access.flush()
    } finally {
      access.close()
    }
    return
  }
  const writable = await handle.createWritable({ keepExistingData: !truncate && offset > 0 })
  if (offset > 0) await writable.seek(offset)
  await writable.write(new Uint8Array(chunk))
  await writable.close()
}

async function hasExistingCatalogueDir(): Promise<boolean> {
  if (typeof navigator === 'undefined' || typeof navigator.storage?.getDirectory !== 'function') return true
  try {
    const root = await navigator.storage.getDirectory()
    await root.getDirectoryHandle('canopi-library-sqlite', { create: false })
    return true
  } catch (noCatalogue) {
    void noCatalogue
    return false
  }
}

async function handleRequest(req: WorkerRequest): Promise<unknown> {
  switch (req.op) {
    case 'open':
      await openDb()
      return true
    case 'close':
      await closeDb()
      return true
    case 'readIndex':
      if (!activeDb && !(await hasExistingCatalogueDir())) return null
      return readV26ItemEntries(await openDb())
    case 'writeIndex':
      writeV26ItemEntries(await openDb(), req.value)
      return true
    case 'writeItemChunk': {
      const items = await getItemsDir()
      const handle = await items.getFileHandle(`${req.itemId}.bin`, { create: true })
      await writeChunkToHandle(handle, req.chunk, req.offset, Boolean(req.truncate))
      return req.chunk.byteLength
    }
    case 'readItemRange': {
      const items = await getItemsDir()
      try {
        const handle = await items.getFileHandle(`${req.itemId}.bin`, { create: false })
        const file = await handle.getFile()
        const end = Math.min(file.size, req.offset + req.length)
        if (req.offset >= file.size) return new Uint8Array(0)
        return new Uint8Array(await file.slice(req.offset, end).arrayBuffer())
      } catch (missingRange) {
        void missingRange
        return null
      }
    }
    case 'readItemBytes': {
      const items = await getItemsDir()
      try {
        const handle = await items.getFileHandle(`${req.itemId}.bin`, { create: false })
        return new Uint8Array(await (await handle.getFile()).arrayBuffer())
      } catch (missingItem) {
        void missingItem
        return null
      }
    }
    case 'deleteItemBytes': {
      const items = await getItemsDir()
      try {
        await items.removeEntry(`${req.itemId}.bin`)
      } catch (alreadyDeleted) {
        void alreadyDeleted
      }
      return true
    }
    case 'sweepUnclaimed': {
      const claimed = new Set(req.claimedIds)
      const items = await getItemsDir()
      const swept: string[] = []
      const dir = items as unknown as { keys(): AsyncIterable<string> }
      for await (const name of dir.keys()) {
        if (!name.endsWith('.bin')) continue
        const id = name.slice(0, -4)
        if (!claimed.has(id)) {
          await items.removeEntry(name)
          swept.push(id)
        }
      }
      return swept
    }
  }
}

self.addEventListener('message', (event: MessageEvent<WorkerRequest>) => {
  const req = event.data
  void handleRequest(req).then(
    (result) => {
      if (result instanceof Uint8Array) {
        ;(self as unknown as { postMessage(msg: unknown, transfer?: Transferable[]): void }).postMessage(
          { id: req.id, ok: true, result },
          [result.buffer],
        )
      } else {
        self.postMessage({ id: req.id, ok: true, result })
      }
    },
    (error: unknown) => {
      const name = error instanceof Error ? error.name : undefined
      const rawCode = error && typeof error === 'object' ? (error as { code?: unknown }).code : undefined
      const isQuota = name === 'QuotaExceededError' || name === 'NS_ERROR_DOM_QUOTA_REACHED' || rawCode === 'quota_refused'
      self.postMessage({
        id: req.id,
        ok: false,
        error: error instanceof Error ? error.message : String(error),
        ...(name ? { errorName: name } : {}),
        ...(isQuota ? { errorCode: 'quota_refused' } : typeof rawCode === 'string' ? { errorCode: rawCode } : {}),
      })
    },
  )
})
