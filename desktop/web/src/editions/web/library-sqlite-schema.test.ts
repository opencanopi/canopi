import { describe, expect, it, vi } from 'vitest'
import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import rustLibrarySchemaSource from '../../../../../canopi-library/src/repository/schema.rs?raw'
import sharedV26TablesSql from '../../../../../canopi-library/sql/v26_tables.sql?raw'
import sharedV26JobDetailTablesSql from '../../../../../canopi-library/sql/v26_job_detail_tables.sql?raw'
import {
  initV26Catalogue,
  readV26ItemEntries,
  writeV26ItemEntries,
  type SqliteDbLike,
} from './library-sqlite-schema'
import { createOpfsLibraryStorage } from './library-opfs'

describe('canopi-library v26 SQLite-over-WASM schema & OPFS chunked I/O (2.1.5 Stream 4)', () => {
  it('initializes exact v26 schema, enforces PRAGMA user_version = 26, and round-trips items in real @sqlite.org/sqlite-wasm', async () => {
    const sqlite3 = await sqlite3InitModule()
    const db = new sqlite3.oo1.DB(':memory:', 'ct') as unknown as SqliteDbLike
    try {
      initV26Catalogue(db)

      const versionRows = db.exec('PRAGMA user_version;', { rowMode: 'array', returnValue: 'resultRows' }) as unknown[][]
      expect(versionRows[0]?.[0]).toBe(26)

      const metaRows = db.exec(
        "SELECT value FROM lidar_catalogue_meta WHERE key = 'schema_version';",
        { rowMode: 'array', returnValue: 'resultRows' },
      ) as unknown[][]
      expect(metaRows[0]?.[0]).toBe('26')

      const entries = [
        { item: { id: 'src-1', name: 'Site DEM' }, byteLength: 4096 },
        { item: { id: 'der-1', name: 'Slope', provenance: { analysis_id: 'terrain.slope' } }, byteLength: 2048 },
      ]
      writeV26ItemEntries(db, entries)

      const loaded = readV26ItemEntries(db)
      expect(loaded).toEqual(entries)

      const itemRows = db.exec(
        'SELECT id, kind, lineage_tag, name FROM library_items ORDER BY id;',
        { rowMode: 'array', returnValue: 'resultRows' },
      ) as unknown[][]
      expect(itemRows).toEqual([
        ['der-1', 'raster', 'analysis', 'Slope'],
        ['src-1', 'raster', 'source', 'Site DEM'],
      ])

      // Verify v26 CHECK constraints on library_jobs
      db.exec(
        "INSERT INTO library_jobs (id, item_id, state, outcome, failure, operation_id) VALUES ('j1', 'src-1', 'running', NULL, NULL, 'op-1');",
      )
      expect(() =>
        db.exec(
          "INSERT INTO library_jobs (id, item_id, state, outcome, failure, operation_id) VALUES ('j2', 'src-1', 'settled', NULL, NULL, 'op-2');",
        ),
      ).toThrow()

      // Newer catalogue version is refused
      db.exec('PRAGMA user_version = 27;')
      expect(() => initV26Catalogue(db)).toThrow('Newer Data library catalogue version 27')
    } finally {
      db.close?.()
    }
  })

  it('supports chunked byte-stream raster write, range read, janitor sweep, and bfcache close via OPFS worker RPC', async () => {
    const sqlite3 = await sqlite3InitModule()
    const db = new sqlite3.oo1.DB(':memory:', 'ct') as unknown as SqliteDbLike
    initV26Catalogue(db)
    const files = new Map<string, Uint8Array>()
    const ops: string[] = []
    const listeners = new Set<(event: MessageEvent) => void>()
    const errorListeners = new Set<(event: Event) => void>()
    let terminated = false

    const storage = createOpfsLibraryStorage({
      locks: null,
      createOpfsWorker: () => ({
        postMessage(msg: {
          id: number
          op: string
          value?: unknown
          itemId?: string
          offset?: number
          chunk?: Uint8Array
          truncate?: boolean
          length?: number
          claimedIds?: string[]
        }) {
          ops.push(msg.op)
          let result: unknown = true
          if (msg.op === 'readIndex') {
            result = readV26ItemEntries(db)
          } else if (msg.op === 'writeIndex') {
            writeV26ItemEntries(db, msg.value)
          } else if (msg.op === 'writeItemChunk') {
            const prev = msg.truncate || !files.has(msg.itemId!) ? new Uint8Array(0) : files.get(msg.itemId!)!
            const chunk = msg.chunk!
            const end = Math.max(prev.byteLength, (msg.offset ?? 0) + chunk.byteLength)
            const next = new Uint8Array(end)
            next.set(prev, 0)
            next.set(chunk, msg.offset ?? 0)
            files.set(msg.itemId!, next)
            result = chunk.byteLength
          } else if (msg.op === 'readItemRange') {
            const buf = files.get(msg.itemId!)
            result = buf ? buf.slice(msg.offset ?? 0, (msg.offset ?? 0) + (msg.length ?? 0)) : null
          } else if (msg.op === 'readItemBytes') {
            result = files.get(msg.itemId!) ?? null
          } else if (msg.op === 'deleteItemBytes') {
            files.delete(msg.itemId!)
          } else if (msg.op === 'sweepUnclaimed') {
            const claimed = new Set(msg.claimedIds ?? [])
            const swept: string[] = []
            for (const id of [...files.keys()]) {
              if (!claimed.has(id)) {
                files.delete(id)
                swept.push(id)
              }
            }
            result = swept
          }
          queueMicrotask(() => {
            for (const listener of [...listeners]) {
              listener({ data: { id: msg.id, ok: true, result } } as MessageEvent)
            }
          })
        },
        addEventListener(type: string, listener: (event: never) => void) {
          if (type === 'message') listeners.add(listener as (event: MessageEvent) => void)
          else if (type === 'error') errorListeners.add(listener as (event: Event) => void)
        },
        removeEventListener(type: string, listener: (event: never) => void) {
          if (type === 'message') listeners.delete(listener as (event: MessageEvent) => void)
          else if (type === 'error') errorListeners.delete(listener as (event: Event) => void)
        },
        terminate() {
          terminated = true
        },
      }),
    })

    try {
      await storage.acquireLock()
      async function* rasterStream() {
        yield new Uint8Array([1, 2, 3, 4])
        yield new Uint8Array([5, 6, 7, 8])
      }
      const written = await storage.writeItemStream('tile-1', rasterStream())
      expect(written).toBe(8)
      expect(await storage.readItemRange('tile-1', 2, 4)).toEqual(new Uint8Array([3, 4, 5, 6]))
      expect(await storage.readItemBytes('tile-1')).toEqual(new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]))

      await storage.writeItemBytes('orphan-1', new Uint8Array([9, 9]))
      await storage.writeIndex([{ item: { id: 'tile-1', name: 'IGN Tile 1' }, byteLength: 8 }])
      expect(await storage.readIndex()).toEqual([{ item: { id: 'tile-1', name: 'IGN Tile 1' }, byteLength: 8 }])
      expect(await storage.sweepUnclaimed(new Set(['tile-1']))).toEqual(['orphan-1'])
      await storage.deleteItemBytes('tile-1')
      expect(await storage.readItemBytes('tile-1')).toBeNull()

      const winListeners = new Map<string, (e: Event) => void>()
      const detach = storage.attachBfcacheHandlers({
        addEventListener: (ev: string, fn: EventListenerOrEventListenerObject) => winListeners.set(ev, fn as (e: Event) => void),
        removeEventListener: (ev: string) => winListeners.delete(ev),
      })
      winListeners.get('pagehide')?.(new Event('pagehide'))
      await new Promise((r) => setTimeout(r, 0))
      expect(ops).toContain('close')
      expect(terminated).toBe(false)
      // Worker stays alive across bfcache pagehide -> pageshow, and terminates on releaseLock()
      expect(await storage.readIndex()).toEqual([{ item: { id: 'tile-1', name: 'IGN Tile 1' }, byteLength: 8 }])
      storage.releaseLock()
      expect(terminated).toBe(true)
      detach()
    } finally {
      db.close?.()
    }
  })

  it('rejects pending RPC promises on OPFS worker error without hanging', async () => {
    const errListeners = new Set<(event: Event) => void>()
    const storage = createOpfsLibraryStorage({
      locks: null,
      createOpfsWorker: () => ({
        postMessage() {
          queueMicrotask(() => {
            for (const fn of [...errListeners]) fn(Object.assign(new Event('error'), { message: 'boom' }))
          })
        },
        addEventListener(type: string, fn: (event: never) => void) {
          if (type === 'error') errListeners.add(fn as (event: Event) => void)
        },
        removeEventListener(type: string, fn: (event: never) => void) {
          if (type === 'error') errListeners.delete(fn as (event: Event) => void)
        },
        terminate() {},
      }),
    })
    await expect(storage.readIndex()).rejects.toThrow('OPFS SQLite worker crashed: boom')
    storage.releaseLock()
  })

  it('executes library-opfs.worker.ts message handler for sync-access-handle and writable chunked OPFS I/O', async () => {
    const files = new Map<string, Uint8Array>()
    let useSync = true
    const makeHandle = (name: string) => ({
      async createSyncAccessHandle() {
        if (!useSync) throw new Error('no sync')
        return {
          truncate: (n: number) => files.set(name, new Uint8Array(n)),
          write: (buf: Uint8Array, opts?: { at?: number }) => {
            const at = opts?.at ?? 0
            const prev = files.get(name) ?? new Uint8Array(0)
            const next = new Uint8Array(Math.max(prev.byteLength, at + buf.byteLength))
            next.set(prev, 0)
            next.set(buf, at)
            files.set(name, next)
            return buf.byteLength
          },
          flush() {},
          close() {},
        }
      },
      async createWritable() {
        let pos = 0
        return {
          seek: async (n: number) => { pos = n },
          write: async (buf: Uint8Array) => {
            const prev = files.get(name) ?? new Uint8Array(0)
            const next = new Uint8Array(Math.max(prev.byteLength, pos + buf.byteLength))
            next.set(prev, 0)
            next.set(buf, pos)
            files.set(name, next)
          },
          close: async () => {},
        }
      },
      async getFile() {
        const data = files.get(name) ?? new Uint8Array(0)
        return new Blob([new Uint8Array(data)])
      },
    })
    const itemsDir = {
      getFileHandle: async (name: string, opts?: { create?: boolean }) => {
        if (!opts?.create && !files.has(name)) throw new Error('missing')
        const h = makeHandle(name)
        return useSync ? h : { createWritable: h.createWritable, getFile: h.getFile }
      },
      removeEntry: async (name: string) => {
        if (!files.delete(name)) throw new Error('missing')
      },
      keys: async function* () {
        for (const k of files.keys()) yield k
      },
    }
    const rootDir = { getDirectoryHandle: async () => itemsDir }
    let onMessage: ((ev: MessageEvent) => void) | null = null
    const pendingReplies = new Map<number, (msg: { id: number; ok: boolean; result?: unknown; error?: string }) => void>()
    vi.stubGlobal('navigator', {
      storage: { getDirectory: async () => ({ getDirectoryHandle: async () => rootDir }) },
    })
    vi.stubGlobal('self', {
      addEventListener: (_type: string, fn: (ev: MessageEvent) => void) => { onMessage = fn },
      postMessage: (msg: { id: number; ok: boolean; result?: unknown; error?: string }) => {
        pendingReplies.get(msg.id)?.(msg)
        pendingReplies.delete(msg.id)
      },
    })
    try {
      await import('./library-opfs.worker')
      const send = (id: number, payload: Record<string, unknown>) =>
        new Promise<{ id: number; ok: boolean; result?: unknown; error?: string }>((resolve) => {
          pendingReplies.set(id, resolve)
          onMessage!({ data: { id, ...payload } } as MessageEvent)
        })
      expect((await send(1, { op: 'writeItemChunk', itemId: 'w1', offset: 0, chunk: new Uint8Array([1, 2, 3]), truncate: true })).ok).toBe(true)
      expect((await send(12, { op: 'writeItemChunk', itemId: 'w1', offset: 3, chunk: new Uint8Array([4]) })).ok).toBe(true)
      useSync = false
      expect((await send(13, { op: 'writeItemChunk', itemId: 'keep', offset: 0, chunk: new Uint8Array([7, 8]), truncate: true })).ok).toBe(true)
      expect((await send(2, { op: 'writeItemChunk', itemId: 'w1', offset: 4, chunk: new Uint8Array([5]) })).ok).toBe(true)
      expect((await send(3, { op: 'readItemRange', itemId: 'w1', offset: 1, length: 3 })).result).toEqual(new Uint8Array([2, 3, 4]))
      expect((await send(4, { op: 'readItemRange', itemId: 'w1', offset: 99, length: 2 })).result).toEqual(new Uint8Array(0))
      expect((await send(5, { op: 'readItemRange', itemId: 'missing', offset: 0, length: 2 })).result).toBeNull()
      expect((await send(6, { op: 'readItemBytes', itemId: 'w1' })).result).toEqual(new Uint8Array([1, 2, 3, 4, 5]))
      expect((await send(7, { op: 'readItemBytes', itemId: 'missing' })).result).toBeNull()
      files.set('notes.txt', new Uint8Array([1]))
      expect((await send(8, { op: 'sweepUnclaimed', claimedIds: ['keep'] })).result).toEqual(['w1'])
      expect((await send(14, { op: 'deleteItemBytes', itemId: 'keep' })).ok).toBe(true)
      expect((await send(9, { op: 'deleteItemBytes', itemId: 'w1' })).ok).toBe(true)
      expect((await send(10, { op: 'close' })).ok).toBe(true)
      // open fails closed when installOpfsSAHPoolVfs is absent in Node sqlite-wasm
      expect((await send(11, { op: 'open' })).ok).toBe(false)

      // Direct non-worker OPFS writeItemStream + readItemRange branches
      const direct = createOpfsLibraryStorage({ locks: null, getRoot: async () => ({ getDirectoryHandle: async () => rootDir }) as never })
      await direct.acquireLock()
      expect(await direct.writeItemStream('s0', [])).toBe(0)
      expect(await direct.writeItemStream('s1', [new Uint8Array([10, 20]), new Uint8Array([30, 40])])).toBe(4)
      expect(await direct.readItemRange('s1', 1, 2)).toEqual(new Uint8Array([20, 30]))
      expect(await direct.readItemRange('s1', 99, 2)).toEqual(new Uint8Array(0))
      expect(await direct.readItemRange('missing', 0, 2)).toBeNull()

      // Worker RPC error response branch ({ ok: false, error })
      const msgListeners = new Set<(event: MessageEvent) => void>()
      const failingWorkerStorage = createOpfsLibraryStorage({
        locks: null,
        createOpfsWorker: () => ({
          postMessage(msg: unknown) {
            const { id } = msg as { id: number }
            queueMicrotask(() => {
              for (const fn of msgListeners) fn({ data: { id, ok: false, error: 'rpc-denied' } } as MessageEvent)
            })
          },
          addEventListener(type: string, fn: (event: never) => void) {
            if (type === 'message') msgListeners.add(fn as (event: MessageEvent) => void)
          },
          removeEventListener(type: string, fn: (event: never) => void) {
            if (type === 'message') msgListeners.delete(fn as (event: MessageEvent) => void)
          },
          terminate() {},
        }),
      })
      await expect(failingWorkerStorage.readIndex()).rejects.toThrow('rpc-denied')
      failingWorkerStorage.releaseLock()

      // Empty table + invalid/malformed + rollback writeV26ItemEntries branches
      const sqlite3 = await sqlite3InitModule()
      const memDb = new sqlite3.oo1.DB(':memory:', 'ct') as unknown as SqliteDbLike
      try {
        initV26Catalogue(memDb)
        expect(readV26ItemEntries(memDb)).toEqual([])
        writeV26ItemEntries(memDb, 'not-an-array')
        writeV26ItemEntries(memDb, [null, { item: {} }])
        expect(readV26ItemEntries(memDb)).toEqual([])
        const failingDb: SqliteDbLike = {
          exec(sql: string) {
            if (sql.includes('INSERT')) throw new Error('disk full')
          },
          selectValue: () => 26,
        }
        expect(() => writeV26ItemEntries(failingDb, [{ item: { id: 'x', name: 'X' }, byteLength: 1 }])).toThrow('disk full')
      } finally {
        memDb.close?.()
      }
    } finally {
      vi.unstubAllGlobals()
    }
  })

  it('exercises SAHPool open/pause/unpause/readIndex/writeIndex in library-opfs.worker.ts', async () => {
    const realSqlite3 = await sqlite3InitModule()
    let paused = false
    let pauseCalls = 0
    let unpauseCalls = 0
    const mockPoolUtil = {
      OpfsSAHPoolDb: class {
        private readonly inner = new realSqlite3.oo1.DB(':memory:', 'ct')
        exec(sql: string, opts?: unknown) {
          const d = this.inner as unknown as SqliteDbLike
          return opts === undefined ? d.exec(sql) : d.exec(sql, opts as never)
        }
        selectValue(sql: string) { return (this.inner as unknown as SqliteDbLike).selectValue?.(sql) }
        close() { this.inner.close() }
      },
      pauseVFS() { paused = true; pauseCalls += 1 },
      unpauseVFS() { paused = false; unpauseCalls += 1 },
    }
    let onMessage: ((ev: MessageEvent) => void) | null = null
    const pendingReplies = new Map<number, (msg: { id: number; ok: boolean; result?: unknown; error?: string }) => void>()
    vi.stubGlobal('self', {
      addEventListener: (_type: string, fn: (ev: MessageEvent) => void) => { onMessage = fn },
      postMessage: (msg: { id: number; ok: boolean; result?: unknown; error?: string }) => {
        pendingReplies.get(msg.id)?.(msg)
        pendingReplies.delete(msg.id)
      },
    })
    vi.resetModules()
    vi.doMock('@sqlite.org/sqlite-wasm', () => ({
      default: async (opts?: { print?: () => void; printErr?: () => void }) => {
        opts?.print?.()
        opts?.printErr?.()
        return { installOpfsSAHPoolVfs: async () => mockPoolUtil }
      },
    }))
    try {
      await import('./library-opfs.worker')
      const send = (id: number, payload: Record<string, unknown>) =>
        new Promise<{ id: number; ok: boolean; result?: unknown; error?: string }>((resolve) => {
          pendingReplies.set(id, resolve)
          onMessage!({ data: { id, ...payload } } as MessageEvent)
        })
      expect((await send(1, { op: 'open' })).ok).toBe(true)
      expect((await send(2, { op: 'open' })).ok).toBe(true)
      expect((await send(3, { op: 'writeIndex', value: [{ item: { id: 'p1', name: 'P1' }, byteLength: 12 }] })).ok).toBe(true)
      expect((await send(4, { op: 'readIndex' })).result).toEqual([{ item: { id: 'p1', name: 'P1' }, byteLength: 12 }])
      expect((await send(5, { op: 'close' })).ok).toBe(true)
      expect(paused).toBe(true)
      expect(pauseCalls).toBe(1)
      expect((await send(6, { op: 'open' })).ok).toBe(true)
      expect(paused).toBe(false)
      expect(unpauseCalls).toBe(1)
      expect((await send(7, { op: 'close' })).ok).toBe(true)
    } finally {
      vi.doUnmock('@sqlite.org/sqlite-wasm')
      vi.resetModules()
      vi.unstubAllGlobals()
    }
  })

  it('loads and executes the exact shared canopi-library v26 SQL files used by Desktop Rust', async () => {
    expect(rustLibrarySchemaSource).toContain('include_str!("../../sql/v26_tables.sql")')
    expect(rustLibrarySchemaSource).toContain('include_str!("../../sql/v26_job_detail_tables.sql")')
    expect(sharedV26TablesSql).toContain('CREATE TABLE IF NOT EXISTS library_items')
    expect(sharedV26JobDetailTablesSql).toContain('CREATE INDEX IF NOT EXISTS idx_analysis_job_details_definition')

    const sqlite3 = await sqlite3InitModule()
    const db = new sqlite3.oo1.DB(':memory:', 'ct') as unknown as SqliteDbLike
    try {
      initV26Catalogue(db)
      const objects = db.exec(
        "SELECT type, name FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY type, name;",
        { rowMode: 'array', returnValue: 'resultRows' },
      ) as [string, string][]
      expect(objects).toEqual([
        ['index', 'idx_analysis_job_details_definition'],
        ['table', 'library_analysis_definitions'],
        ['table', 'library_analysis_details'],
        ['table', 'library_analysis_job_details'],
        ['table', 'library_external_details'],
        ['table', 'library_import_job_details'],
        ['table', 'library_items'],
        ['table', 'library_jobs'],
        ['table', 'library_source_details'],
        ['table', 'lidar_catalogue_meta'],
        ['table', 'web_library_item_summaries'],
      ])
    } finally {
      db.close?.()
    }
  })
})
