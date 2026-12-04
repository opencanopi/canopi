// editions/web/data-library.ts: Web DataLibraryPort browser adapter & DisplayAsset (Phase 3 N5, 2.1-M132,
// 2.1-Q114, 2.1-Q122). Enforces the Web import size limit with a stated limit and full-storage quota refusal.

import { createUnsupportedDataLibraryPort, type DataLibraryPort } from '../../platform/library'
import { createUuid } from '../../utils/ids'
import type { LibraryDeleteImpact, LibraryItemSummary, LibrarySnapshot, RasterQuantity } from '../../generated/contracts'
import { createDisplayLeaseManager, type DisplayLeaseManager } from './library-display'
import { createWebTerrainEngineRunner, probeWebLibraryLimit } from './library-engine'
import { createOpfsLibraryStorage, type OpfsLibraryStorage } from './library-opfs'
import { createWasmTerrainWorkerBackend } from './library-wasm-backend'

/** Default Web import size limit (100 MiB, 2.1-Q122). */
const DEFAULT_WEB_LIBRARY_MAX_IMPORT_BYTES = 100 * 1024 * 1024

type DisplayAsset =
  | { readonly kind: 'blob'; readonly url: string; readonly byteLength: number }
  | { readonly kind: 'url'; readonly url: string }

interface BrowserDataLibraryPort extends DataLibraryPort {
  open(options?: { readonly steal?: boolean }): Promise<string[]>
  admitImportBytes(
    name: string,
    bytes: Uint8Array,
    quantity: RasterQuantity,
  ): Promise<{ readonly itemId: string; readonly byteLength: number }>
  registerDisplayAsset(path: string, asset: DisplayAsset): void
  markJobActive(itemId: string, jobId: string): void
  markJobFinished(itemId: string, jobId: string): void
  readonly terrainRunner: ReturnType<typeof createWebTerrainEngineRunner> | null
  dispose(): void
}

function makeTooLargeError(actualBytes: number, maxBytes: number): Error {
  const limitMb = Math.round((maxBytes / (1024 * 1024)) * 10) / 10
  const error = new Error(
    `Import exceeds the Web Data library size limit of ${limitMb} MiB (${maxBytes} bytes; received ${actualBytes} bytes).`,
  )
  return Object.assign(error, {
    code: 'over_web_limit' as const,
    limit: maxBytes,
    kind: 'too_large' as const,
    actualBytes,
    maxBytes,
  })
}

function makeQuotaRefusedError(): Error {
  const error = new Error('Browser storage quota exceeded for store "library".')
  return Object.assign(error, {
    code: 'quota_refused' as const,
    store: 'library' as const,
    kind: 'quota_refused' as const,
  })
}

function resolveStorageAndRunner(
  options: Parameters<typeof createBrowserDataLibraryPort>[0],
  onJobStart: (itemId: string, jobId: string) => void,
  onJobFinish: (itemId: string, jobId: string) => void,
) {
  const workerBackend = !options?.terrainBackend && options?.createTerrainWorker
    ? createWasmTerrainWorkerBackend(options.createTerrainWorker)
    : null
  const resolvedTerrainBackend = options?.terrainBackend ?? workerBackend
  const terrainRunner = resolvedTerrainBackend
    ? createWebTerrainEngineRunner({ backend: resolvedTerrainBackend, onJobStart, onJobFinish })
    : null
  const storage = options?.storage ?? (options?.useOpfs
    ? (terrainRunner ? createOpfsLibraryStorage({ onLockLost: terrainRunner.interruptAllRunning }) : createOpfsLibraryStorage())
    : undefined)
  return { workerBackend, terrainRunner, storage }
}

/** Creates the Web `DataLibraryPort` browser adapter with size-limit and quota enforcement. */
export function createBrowserDataLibraryPort(options?: {
  readonly maxImportBytes?: number
  readonly quotaBytes?: number
  readonly now?: () => string
  readonly storage?: OpfsLibraryStorage
  readonly useOpfs?: boolean
  readonly displayLeases?: DisplayLeaseManager
  readonly terrainBackend?: Parameters<typeof createWebTerrainEngineRunner>[0]['backend']
  readonly createTerrainWorker?: Parameters<typeof createWasmTerrainWorkerBackend>[0]
}): BrowserDataLibraryPort {
  let effectiveMaxImportBytes = options?.maxImportBytes ?? DEFAULT_WEB_LIBRARY_MAX_IMPORT_BYTES
  const hasExplicitMaxImportBytes = options?.maxImportBytes !== undefined
  const quotaBytes = options?.quotaBytes ?? Number.POSITIVE_INFINITY
  const now = options?.now ?? (() => new Date().toISOString())
  const displayLeases = options?.displayLeases ?? createDisplayLeaseManager()
  const base = createUnsupportedDataLibraryPort()
  const items = new Map<string, { item: LibraryItemSummary; byteLength: number }>()
  const displayAssets = new Map<string, DisplayAsset>()
  const activeJobsByItem = new Map<string, Set<string>>()

  const markJobActive = (itemId: string, jobId: string): void => {
    let set = activeJobsByItem.get(itemId)
    if (!set) {
      set = new Set()
      activeJobsByItem.set(itemId, set)
    }
    set.add(jobId)
  }

  const markJobFinished = (itemId: string, jobId: string): void => {
    const set = activeJobsByItem.get(itemId)
    if (!set) return
    set.delete(jobId)
    if (set.size === 0) activeJobsByItem.delete(itemId)
  }

  const { workerBackend, terrainRunner, storage } = resolveStorageAndRunner(options, markJobActive, markJobFinished)

  const persistIndex = async (): Promise<void> => {
    if (!storage) return
    await storage.writeIndex([...items.values()])
  }

  const totalBytes = (): number => {
    let sum = 0
    for (const entry of items.values()) sum += entry.byteLength
    return sum
  }

  return {
    ...base,

    async open(openOpts?: { readonly steal?: boolean }): Promise<string[]> {
      if (!hasExplicitMaxImportBytes) {
        const probe = await probeWebLibraryLimit()
        if (probe.maxImportBytes > 0) {
          effectiveMaxImportBytes = probe.maxImportBytes
        }
      }
      if (!storage) return []
      await storage.acquireLock(openOpts)
      const persisted = await storage.readIndex<Array<{ item: LibraryItemSummary; byteLength: number }>>()
      items.clear()
      if (Array.isArray(persisted)) {
        for (const entry of persisted) {
          if (entry?.item?.id) {
            items.set(entry.item.id, entry)
          }
        }
      }
      return storage.sweepUnclaimed(new Set(items.keys()))
    },

    async listLibrary(): Promise<LibrarySnapshot> {
      return {
        items: [...items.values()].map((entry) => entry.item),
        engines: {
          raster: { available: true, version: 'canopi-library-wasm (web)', detail: null },
          geolibre: { available: false, version: null, detail: null },
        },
      }
    },

    async diskUsage(): Promise<number> {
      return totalBytes()
    },

    async renameItem(itemId: string, name: string): Promise<void> {
      const entry = items.get(itemId)
      if (!entry) return
      const previous = entry.item
      entry.item = { ...entry.item, name }
      try {
        await persistIndex()
      } catch (error) {
        entry.item = previous
        throw error
      }
    },

    async deleteImpact(_itemId: string): Promise<LibraryDeleteImpact> {
      return {
        dependent_item_ids: [],
      }
    },

    async deleteItem(itemId: string): Promise<void> {
      const active = activeJobsByItem.get(itemId)
      if (active && active.size > 0) {
        throw new Error(`Cannot delete library item "${itemId}" while an active job is reading it.`)
      }
      if (storage) {
        const remaining = [...items.values()].filter((entry) => entry.item.id !== itemId)
        await storage.writeIndex(remaining)
        await storage.deleteItemBytes(itemId)
      }
      items.delete(itemId)
      displayLeases.release(itemId)
    },

    resolveAssetUrl(path: string): string {
      const custom = displayAssets.get(path)
      if (custom) return custom.url
      const leased = displayLeases.resolveUrl(path)
      if (leased) return leased
      if (path.startsWith('canopi-display://')) {
        throw Object.assign(new Error(`DisplayAsset Gone: ${path}`), { code: 'Gone' as const })
      }
      return path
    },

    async admitImportBytes(
      name: string,
      bytes: Uint8Array,
      quantity: RasterQuantity,
    ): Promise<{ readonly itemId: string; readonly byteLength: number }> {
      const byteLength = bytes.byteLength
      if (byteLength > effectiveMaxImportBytes) {
        throw makeTooLargeError(byteLength, effectiveMaxImportBytes)
      }
      if (totalBytes() + byteLength > quotaBytes) {
        throw makeQuotaRefusedError()
      }
      const id = createUuid()
      const timestamp = now()
      const item: LibraryItemSummary = {
        id,
        name,
        role: 'Source',
        item_type: { kind: 'Raster', quantity },
        units: 'm',
        state: 'Ready',
        generation_id: `${id}-g1`,
        bounds: null,
        value_range: null,
        display_range: null,
        resolution_m: null,
        coverage_cells: '0',
        import_job: null,
        provenance: null,
        freshness: { state: 'Current' },
        run: null,
        offers: [],
        dependents: 0,
        created_at: timestamp,
      }
      if (storage) {
        await storage.writeItemBytes(id, bytes)
        try {
          await storage.writeIndex([...items.values(), { item, byteLength }])
        } catch (error) {
          await storage.deleteItemBytes(id).catch(() => {})
          throw error
        }
      }
      items.set(id, { item, byteLength })
      displayLeases.acquire(id, item.generation_id ?? `${id}-g1`, bytes)
      return { itemId: id, byteLength }
    },

    registerDisplayAsset(path: string, asset: DisplayAsset): void {
      displayAssets.set(path, asset)
    },

    markJobActive,
    markJobFinished,

    get terrainRunner() {
      return terrainRunner
    },

    dispose(): void {
      terrainRunner?.interruptAllRunning()
      workerBackend?.dispose()
      displayLeases.dispose()
      storage?.releaseLock()
    },
  }
}
