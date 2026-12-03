// editions/web/data-library.ts: Web DataLibraryPort browser adapter & DisplayAsset (Phase 3 N5, 2.1-M132,
// 2.1-Q114, 2.1-Q122). Enforces the Web import size limit with a stated limit and full-storage quota refusal.

import { createUnsupportedDataLibraryPort, type DataLibraryPort } from '../../platform/library'
import { createUuid } from '../../utils/ids'
import type { LibraryDeleteImpact, LibraryItemSummary, LibrarySnapshot, RasterQuantity } from '../../generated/contracts'

/** Default Web import size limit (100 MiB, 2.1-Q122). */
const DEFAULT_WEB_LIBRARY_MAX_IMPORT_BYTES = 100 * 1024 * 1024

type DisplayAsset =
  | { readonly kind: 'blob'; readonly url: string; readonly byteLength: number }
  | { readonly kind: 'url'; readonly url: string }

interface BrowserDataLibraryPort extends DataLibraryPort {
  admitImportBytes(
    name: string,
    bytes: Uint8Array,
    quantity: RasterQuantity,
  ): Promise<{ readonly itemId: string; readonly byteLength: number }>
  registerDisplayAsset(path: string, asset: DisplayAsset): void
}

function makeTooLargeError(actualBytes: number, maxBytes: number): Error {
  const limitMb = Math.round((maxBytes / (1024 * 1024)) * 10) / 10
  const error = new Error(
    `Import exceeds the Web Data library size limit of ${limitMb} MiB (${maxBytes} bytes; received ${actualBytes} bytes).`,
  )
  return Object.assign(error, { kind: 'too_large' as const, actualBytes, maxBytes })
}

function makeQuotaRefusedError(store: string): Error {
  const error = new Error(`Browser storage quota exceeded for store "${store}".`)
  return Object.assign(error, { kind: 'quota_refused' as const, store })
}

/** Creates the Web `DataLibraryPort` browser adapter with size-limit and quota enforcement. */
export function createBrowserDataLibraryPort(options?: {
  readonly maxImportBytes?: number
  readonly quotaBytes?: number
  readonly now?: () => string
}): BrowserDataLibraryPort {
  const maxImportBytes = options?.maxImportBytes ?? DEFAULT_WEB_LIBRARY_MAX_IMPORT_BYTES
  const quotaBytes = options?.quotaBytes ?? Number.POSITIVE_INFINITY
  const now = options?.now ?? (() => new Date().toISOString())
  const base = createUnsupportedDataLibraryPort()
  const items = new Map<string, { item: LibraryItemSummary; byteLength: number }>()
  const displayAssets = new Map<string, DisplayAsset>()

  const totalBytes = (): number => {
    let sum = 0
    for (const entry of items.values()) sum += entry.byteLength
    return sum
  }

  return {
    ...base,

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
      entry.item = { ...entry.item, name }
    },

    async deleteImpact(_itemId: string): Promise<LibraryDeleteImpact> {
      return {
        dependent_item_ids: [],
      }
    },

    async deleteItem(itemId: string): Promise<void> {
      items.delete(itemId)
    },

    resolveAssetUrl(path: string): string {
      return displayAssets.get(path)?.url ?? path
    },

    async admitImportBytes(
      name: string,
      bytes: Uint8Array,
      quantity: RasterQuantity,
    ): Promise<{ readonly itemId: string; readonly byteLength: number }> {
      const byteLength = bytes.byteLength
      if (byteLength > maxImportBytes) {
        throw makeTooLargeError(byteLength, maxImportBytes)
      }
      if (totalBytes() + byteLength > quotaBytes) {
        throw makeQuotaRefusedError('web_data_library')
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
      items.set(id, { item, byteLength })
      return { itemId: id, byteLength }
    },

    registerDisplayAsset(path: string, asset: DisplayAsset): void {
      displayAssets.set(path, asset)
    },
  }
}
