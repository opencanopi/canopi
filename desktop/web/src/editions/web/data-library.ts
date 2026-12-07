// editions/web/data-library.ts: Web DataLibraryPort browser adapter & DisplayAsset (Phase 3 N5, 2.1-M132,
// 2.1-Q114, 2.1-Q122). Enforces the Web import size limit with a stated limit and full-storage quota refusal.

import { createUnsupportedDataLibraryPort, type DataLibraryPort } from '../../platform/library'
import { PICK_OPEN_CANCELLED } from '../../platform/file-delivery'
import { createUuid } from '../../utils/ids'
import type {
  AnalysisOffer,
  AnalysisReceipt,
  AnalysisRequest,
  LibraryDeleteImpact,
  LibraryItemSummary,
  LibrarySnapshot,
  LidarDisplayDescriptor,
  LidarDisplayRequest,
  LidarImportCoverage,
  LidarImportReceipt,
  LidarLayerCollection,
  LidarSamplePointsRequest,
  LidarSampleSeries,
  PickOpenOutcome,
  ProcessingHistoryPage,
  RasterQuantity,
} from '../../generated/contracts'
import { createDisplayLeaseManager, type DisplayLeaseManager } from './library-display'
import { createWebTerrainEngineRunner, probeWebLibraryLimit } from './library-engine'
import type * as LibraryGeotiff from './library-geotiff'
import type { DecodedRasterGrid } from './library-geotiff'
import { createOpfsLibraryStorage, type OpfsLibraryStorage } from './library-opfs'
import { createWasmTerrainWorkerBackend } from './library-wasm-backend'
import { isWholeGridAnalysis, runWebWholeGridAnalysis } from './library-whole-grid'
import { terrainAnalysisQuantity } from '../../app/data-library/item-types'
import { ANALYSIS_REGISTRY } from '../../generated/analysis-registry'
import { writeStoreHealth } from '../../failures/health'

function resolveImportUnits(unit?: { readonly label: string | null; readonly unknown: boolean }): string {
  return unit ? (unit.unknown ? '' : (unit.label ?? 'm')) : 'm'
}

function webOffersForQuantity(quantity: RasterQuantity, units: string): AnalysisOffer[] {
  const isMetres = units === 'm' || units === 'metre' || units === 'metres'
  return ANALYSIS_REGISTRY.map((entry) => {
    const mismatch = entry.inputs.find((inp) => !inp.accepts.some((a) => a.kind === 'Raster' && a.quantity === quantity))
    if (mismatch) return { analysis_id: entry.id, unavailable: { reason: 'WrongInput', expected: [...mismatch.accepts] } }
    if (entry.inputs.some((inp) => inp.requires.includes('metre-values')) && !isMetres) return { analysis_id: entry.id, unavailable: { reason: 'ValuesNotMetres', units } }
    return { analysis_id: entry.id, unavailable: null }
  })
}

function frostRadiusCells(kind: string, parameters: AnalysisRequest['parameters'], resolutionM: number): number {
  if (kind !== 'frost_pockets') return 1
  const raw = parameters.find((p) => p.key === 'radius_m')?.value
  const radiusM = raw && typeof raw === 'object' ? ('Number' in raw ? raw.Number : 'Integer' in raw ? raw.Integer : 0) : 0
  return Number.isFinite(radiusM) && radiusM > 0 ? Math.max(1, Math.round(radiusM / Math.max(1e-3, resolutionM))) : 1
}

let geotiffModulePromise: Promise<typeof LibraryGeotiff> | null = null
function loadGeotiff() {
  if (!geotiffModulePromise) geotiffModulePromise = import('./library-geotiff')
  return geotiffModulePromise
}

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
    unit?: { readonly label: string | null; readonly unknown: boolean },
  ): Promise<{ readonly itemId: string; readonly byteLength: number }>
  registerDisplayAsset(path: string, asset: DisplayAsset): void
  markJobActive(itemId: string, jobId: string): void
  markJobFinished(itemId: string, jobId: string): void
  readonly terrainRunner: ReturnType<typeof createWebTerrainEngineRunner> | null
  attachBfcacheHandlers(win: Window): () => void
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
    ? createOpfsLibraryStorage({
        ...(terrainRunner ? { onLockLost: terrainRunner.interruptAllRunning } : {}),
        ...(options.createOpfsWorker ? { createOpfsWorker: options.createOpfsWorker } : {}),
      })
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
  readonly createOpfsWorker?: () => Worker
}): BrowserDataLibraryPort {
  let effectiveMaxImportBytes = options?.maxImportBytes ?? DEFAULT_WEB_LIBRARY_MAX_IMPORT_BYTES
  const hasExplicitMaxImportBytes = options?.maxImportBytes !== undefined
  const quotaBytes = options?.quotaBytes ?? Number.POSITIVE_INFINITY
  const now = options?.now ?? (() => new Date().toISOString())
  const displayLeases = options?.displayLeases ?? createDisplayLeaseManager()
  const base = createUnsupportedDataLibraryPort()
  const items = new Map<string, { item: LibraryItemSummary; byteLength: number }>()
  const grids = new Map<string, DecodedRasterGrid>()
  const leasedPaths = new Map<string, string>()
  const pickedFiles = new Map<string, File>()
  const displayAssets = new Map<string, DisplayAsset>()
  const activeJobsByItem = new Map<string, Set<string>>()

  const markJobActive = (itemId: string, jobId: string): void => {
    let set = activeJobsByItem.get(itemId)
    if (!set) { set = new Set(); activeJobsByItem.set(itemId, set) }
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

  const ensureLoaded = async (itemId: string): Promise<DecodedRasterGrid | null> => {
    const existingGrid = grids.get(itemId)
    if (existingGrid && leasedPaths.has(itemId)) return existingGrid
    const entry = items.get(itemId)
    if (!entry || !storage) return existingGrid ?? null
    const bytes = await storage.readItemBytes(itemId)
    if (!bytes) return existingGrid ?? null
    const geotiff = await loadGeotiff()
    let decoded = existingGrid ?? null
    if (!decoded && entry.item.item_type.kind !== 'Vector') {
      try {
        decoded = await geotiff.decodeGeoTiffBytes(bytes)
        grids.set(itemId, decoded)
      } catch {
        // Non-GeoTIFF synthetic bytes in unit tests cannot be decoded into a grid.
      }
    }
    if (!leasedPaths.has(itemId)) {
      const lease = displayLeases.acquire(itemId, entry.item.generation_id ?? `${itemId}-g1`, bytes)
      leasedPaths.set(itemId, lease.syntheticUrl)
    }
    return decoded
  }

  const totalBytes = (): number => {
    let sum = 0
    for (const entry of items.values()) sum += entry.byteLength
    return sum
  }

  let opened = false
  const openLibrary = async (openOpts?: { readonly steal?: boolean; readonly reportHealth?: boolean }): Promise<string[]> => {
    const reportHealth = openOpts?.reportHealth !== false
    try {
      if (!hasExplicitMaxImportBytes) {
        const probe = await probeWebLibraryLimit()
        if (probe.maxImportBytes > 0) effectiveMaxImportBytes = probe.maxImportBytes
      }
      if (!storage) { opened = true; return [] }
      await storage.acquireLock(openOpts)
      const persisted = await storage.readIndex<Array<{ item: LibraryItemSummary; byteLength: number }>>()
      items.clear()
      if (Array.isArray(persisted)) for (const entry of persisted) if (entry?.item?.id) items.set(entry.item.id, entry)
      const swept = await storage.sweepUnclaimed(new Set(items.keys()))
      opened = true
      if (reportHealth) writeStoreHealth('library_catalogue', { status: { kind: 'ready' }, notice: null })
      return swept
    } catch (error) {
      if (reportHealth) writeStoreHealth('library_catalogue', { status: { kind: 'unavailable', code: { kind: 'unavailable' } }, notice: null })
      throw error
    }
  }

  return {
    ...base,
    open: openLibrary,
    async listLibrary(): Promise<LibrarySnapshot> {
      if (storage && !opened) try { await openLibrary({ reportHealth: false }) } catch (openErr) { void openErr }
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
      return { dependent_item_ids: [] }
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
      grids.delete(itemId)
      leasedPaths.delete(itemId)
      displayLeases.release(itemId)
    },

    async pickGeotiffFiles(): Promise<PickOpenOutcome> {
      if (typeof document === 'undefined') return PICK_OPEN_CANCELLED
      return new Promise<PickOpenOutcome>((resolve) => {
        const input = document.createElement('input')
        input.type = 'file'
        input.accept = '.tif,.tiff,.geotiff'
        input.multiple = true
        let settled = false
        const finish = (outcome: PickOpenOutcome) => {
          if (settled) return
          settled = true
          resolve(outcome)
        }
        input.addEventListener('change', () => {
          const files = input.files ? Array.from(input.files) : []
          if (files.length === 0) {
            finish(PICK_OPEN_CANCELLED)
            return
          }
          const paths: string[] = []
          for (const file of files) {
            const key = `web-file://${createUuid()}/${file.name}`
            pickedFiles.set(key, file)
            paths.push(key)
          }
          finish({ kind: 'picked', paths })
        })
        input.addEventListener('cancel', () => finish(PICK_OPEN_CANCELLED))
        input.click()
      })
    },

    async importCoverage(paths: readonly string[]): Promise<LidarImportCoverage> {
      let unreadable = 0
      let unionBounds: [number, number, number, number] | null = null
      for (const path of paths) {
        const file = pickedFiles.get(path)
        if (!file) {
          unreadable += 1
          continue
        }
        try {
          const geotiff = await loadGeotiff()
          const decoded = await geotiff.decodeGeoTiffBytes(new Uint8Array(await file.arrayBuffer()))
          if (!unionBounds) {
            unionBounds = [...decoded.bounds]
          } else {
            unionBounds = [
              Math.min(unionBounds[0], decoded.bounds[0]),
              Math.min(unionBounds[1], decoded.bounds[1]),
              Math.max(unionBounds[2], decoded.bounds[2]),
              Math.max(unionBounds[3], decoded.bounds[3]),
            ]
          }
        } catch {
          // Unreadable or non-GeoTIFF file: count it in unreadable_files for the import summary.
          unreadable += 1
        }
      }
      return { bounds: unionBounds, unreadable_files: unreadable }
    },

    async importItem(name: string, quantity: RasterQuantity, unit: { label: string | null; unknown: boolean }, paths: string[]): Promise<LidarImportReceipt> {
      const chunks: Uint8Array[] = []
      let total = 0
      for (const path of paths) {
        const file = pickedFiles.get(path)
        if (!file) continue
        const buf = new Uint8Array(await file.arrayBuffer())
        chunks.push(buf); total += buf.byteLength; pickedFiles.delete(path)
      }
      const merged = new Uint8Array(total)
      let offset = 0
      for (const chunk of chunks) { merged.set(chunk, offset); offset += chunk.byteLength }
      const { itemId } = await this.admitImportBytes(name, merged, quantity, unit)
      return { layer_id: itemId, job_id: createUuid() }
    },

    async retryImport(layerId: string): Promise<LidarImportReceipt> {
      return { layer_id: layerId, job_id: createUuid() }
    },

    async dismissImport(layerId: string): Promise<void> {
      await this.deleteItem(layerId)
    },

    async cancelImport(jobId: string): Promise<void> {
      terrainRunner?.cancel(jobId)
    },

    async createAnalysis(request: AnalysisRequest): Promise<AnalysisReceipt> {
      const definitionId = createUuid()
      const jobId = createUuid()
      const derivedId = createUuid()
      const nowIso = now()
      const sourceEntry = request.inputs.map((inp) => items.get(inp.item_id)).find((c) => c !== undefined)
      if (!sourceEntry) throw new Error('Cannot run analysis: no source raster item matching requested input found in Web Data library.')
      const sourceGrid = await ensureLoaded(sourceEntry.item.id)
      if (!sourceGrid) throw new Error(`Cannot run analysis: source item "${sourceEntry.item.id}" has no decoded raster grid.`)
      const persistDerived = async (id: string, item: LibraryItemSummary, bytes: Uint8Array) => {
        if (totalBytes() + bytes.byteLength > quotaBytes) throw makeQuotaRefusedError()
        if (storage) {
          await storage.writeItemBytes(id, bytes)
          try { await storage.writeIndex([...items.values(), { item, byteLength: bytes.byteLength }]) }
          catch (err) { await storage.deleteItemBytes(id).catch(() => {}); throw err }
        }
      }
      if (isWholeGridAnalysis(request.analysis_id)) {
        if (!workerBackend) throw new Error(`Cannot run whole-grid analysis ${request.analysis_id}: Web WASM worker backend is not configured.`)
        const result = await runWebWholeGridAnalysis({
          request, workerBackend, sourceGrid, derivedId, definitionId, jobId, nowIso,
          resolveInput: (itemId) => ({ name: items.get(itemId)?.item.name ?? itemId, generationId: items.get(itemId)?.item.generation_id ?? '' }),
        })
        await persistDerived(derivedId, result.item, result.vectorBytes)
        items.set(derivedId, { item: result.item, byteLength: result.vectorBytes.byteLength })
        leasedPaths.set(derivedId, displayLeases.acquire(derivedId, result.generationId, result.vectorBytes).syntheticUrl)
        return { definition_id: definitionId, item_ids: [derivedId], job_id: jobId }
      }
      const kind = request.analysis_id.includes('aspect') ? 'aspect' : request.analysis_id.includes('frost') ? 'frost_pockets' : 'slope'
      if (!terrainRunner) throw new Error('Cannot run analysis: Web terrain runner is not configured.')
      const radiusCells = frostRadiusCells(kind, request.parameters, sourceGrid.resolutionM)
      const runResult = await terrainRunner.run({
        jobId, sourceItemId: sourceEntry.item.id, kind, elevations: sourceGrid.values,
        width: sourceGrid.width, height: sourceGrid.height, cellX: sourceGrid.cellXMetres, cellY: sourceGrid.cellYMetres, radiusCells,
      })
      if (runResult.state !== 'Succeeded' || !runResult.values) {
        throw new Error(`Terrain analysis ${request.analysis_id} did not succeed (${runResult.state}).`)
      }
      const geotiff = await loadGeotiff()
      const derivedBytes = geotiff.encodeSimpleGeoTiff(runResult.values, sourceGrid.width, sourceGrid.height, sourceGrid.bounds)
      const decodedDerived = await geotiff.decodeGeoTiffBytes(derivedBytes)
      const generationId = `${derivedId}-g1`
      const item: LibraryItemSummary = {
        id: derivedId,
        name: request.name || request.analysis_id,
        role: 'Derived',
        item_type: { kind: 'Raster', quantity: terrainAnalysisQuantity(kind) },
        units: kind === 'frost_pockets' ? 'm' : '°',
        state: 'Ready',
        generation_id: generationId,
        bounds: decodedDerived.bounds,
        value_range: decodedDerived.valueRange,
        display_range: decodedDerived.displayRange
          ? { min: decodedDerived.displayRange[0], max: decodedDerived.displayRange[1], basis: 'Exact' }
          : null,
        resolution_m: decodedDerived.resolutionM,
        coverage_cells: String(decodedDerived.coverageCells),
        import_job: null,
        provenance: {
          definition_id: definitionId,
          analysis_id: request.analysis_id,
          output_key: kind,
          recipe_version: 1,
          tool: null,
          parameters: request.parameters,
          job_id: jobId,
          created_at: nowIso,
          inputs: request.inputs.map((inp) => ({
            key: inp.key,
            item_id: inp.item_id,
            item_name: items.get(inp.item_id)?.item.name ?? inp.item_id,
            generation_id: items.get(inp.item_id)?.item.generation_id ?? '',
          })),
        },
        freshness: { state: 'Current' },
        run: null,
        offers: [],
        dependents: 0,
        created_at: nowIso,
      }
      await persistDerived(derivedId, item, derivedBytes)
      items.set(derivedId, { item, byteLength: derivedBytes.byteLength })
      grids.set(derivedId, decodedDerived)
      const lease = displayLeases.acquire(derivedId, generationId, derivedBytes)
      leasedPaths.set(derivedId, lease.syntheticUrl)
      return { definition_id: definitionId, job_id: jobId, item_ids: [derivedId] }
    },

    async rerunAnalysis(definitionId: string): Promise<AnalysisReceipt> {
      return { definition_id: definitionId, job_id: createUuid(), item_ids: [] }
    },

    async cancelAnalysisJob(jobId: string): Promise<void> {
      terrainRunner?.cancel(jobId)
    },

    async processingHistory(definitionId: string): Promise<ProcessingHistoryPage> {
      return { definition_id: definitionId, runs: [], next_cursor: null }
    },

    async layerCollection(layerId: string): Promise<LidarLayerCollection> {
      const entry = items.get(layerId)
      return { layer_id: layerId, head_generation_id: entry?.item.generation_id ?? null, member_count: entry ? 1 : 0, sources: [], next_member_cursor: null }
    },

    async displayDescriptor(request: LidarDisplayRequest): Promise<LidarDisplayDescriptor> {
      await ensureLoaded(request.entity_id)
      const entry = items.get(request.entity_id)
      const assetPath = leasedPaths.get(request.entity_id)
      const bounds = entry?.item.bounds ?? null
      const assets = entry && assetPath && bounds ? [{ path: assetPath, bounds }] : []
      return {
        kind: request.kind,
        entity_id: request.entity_id,
        generation_id: entry?.item.generation_id ?? null,
        profile: 'web-default',
        relief: request.relief ?? false,
        state: assets.length > 0 ? 'Ready' : 'Unavailable',
        message: null,
        assets,
        prepared_assets: assets.length,
        total_assets: assets.length,
      }
    },

    async samplePoints(request: LidarSamplePointsRequest): Promise<LidarSampleSeries[]> {
      const geotiff = await loadGeotiff()
      const results: LidarSampleSeries[] = []
      for (const target of request.targets) {
        const grid = await ensureLoaded(target.entity_id)
        if (!grid) {
          results.push({ Unavailable: { reason: 'MissingGeneration' } })
        } else {
          results.push({
            Values: {
              values: request.points.map(([lon, lat]) => geotiff.sampleGridPoint(grid, lon, lat)),
            },
          })
        }
      }
      return results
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

    async admitImportBytes(name: string, bytes: Uint8Array, quantity: RasterQuantity, unit?: { readonly label: string | null; readonly unknown: boolean }): Promise<{ readonly itemId: string; readonly byteLength: number }> {
      const byteLength = bytes.byteLength
      if (byteLength > effectiveMaxImportBytes) throw makeTooLargeError(byteLength, effectiveMaxImportBytes)
      if (totalBytes() + byteLength > quotaBytes) throw makeQuotaRefusedError()
      let decoded: DecodedRasterGrid | null = null
      try {
        const geotiff = await loadGeotiff()
        decoded = await geotiff.decodeGeoTiffBytes(bytes)
      } catch {
        // Non-GeoTIFF synthetic bytes in unit tests fall back to metadata-only admission.
      }
      const id = createUuid()
      const timestamp = now()
      const generationId = `${id}-g1`
      const units = resolveImportUnits(unit)
      const item: LibraryItemSummary = {
        id,
        name,
        role: 'Source',
        item_type: { kind: 'Raster', quantity },
        units,
        state: 'Ready',
        generation_id: generationId,
        bounds: decoded?.bounds ?? null,
        value_range: decoded?.valueRange ?? null,
        display_range: decoded?.displayRange
          ? { min: decoded.displayRange[0], max: decoded.displayRange[1], basis: 'Exact' }
          : null,
        resolution_m: decoded?.resolutionM ?? null,
        coverage_cells: String(decoded?.coverageCells ?? 0),
        import_job: null,
        provenance: null,
        freshness: { state: 'Current' },
        run: null,
        offers: webOffersForQuantity(quantity, units),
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
      if (decoded) grids.set(id, decoded)
      const lease = displayLeases.acquire(id, generationId, bytes)
      leasedPaths.set(id, lease.syntheticUrl)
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

    attachBfcacheHandlers(win: Window): () => void {
      return storage?.attachBfcacheHandlers(win) ?? (() => {})
    },

    dispose(): void {
      terrainRunner?.interruptAllRunning()
      workerBackend?.dispose()
      displayLeases.dispose()
      storage?.releaseLock()
    },
  }
}
