import { describe, expect, it, vi } from 'vitest'
import { createBrowserDataLibraryPort } from './data-library'
import { decodeGeoTiffBytes, encodeSimpleGeoTiff, sampleGridPoint } from './library-geotiff'
import { createSharedSiteDataMapCapabilities, readSharedSiteDataAdditions } from '../../app/canvas-map-surface/workspace-map-contribution-adapter'
import { createWorkspaceShellCapabilities } from '../../app/workspace-commands/capabilities'

describe('Web DataLibraryPort browser adapter (2.1-M132, 2.1-Q114, 2.1-Q122)', () => {
  it('admits an import under the size limit, tracks disk usage, and resolves DisplayAsset URLs', async () => {
    const port = createBrowserDataLibraryPort({
      maxImportBytes: 1024,
      quotaBytes: 4096,
      now: () => '2026-12-03T06:00:00.000Z',
    })

    const receipt = await port.admitImportBytes('North DEM', new Uint8Array(256), 'GroundElevation')
    expect(receipt.byteLength).toBe(256)
    expect(await port.diskUsage()).toBe(256)

    const snapshot = await port.listLibrary()
    expect(snapshot.items.map((item) => item.name)).toEqual(['North DEM'])

    port.registerDisplayAsset('display/north.png', { kind: 'blob', url: 'blob:canopi/north', byteLength: 128 })
    expect(port.resolveAssetUrl('display/north.png')).toBe('blob:canopi/north')

    await port.renameItem(receipt.itemId, 'North DEM (renamed)')
    expect((await port.listLibrary()).items[0]?.name).toBe('North DEM (renamed)')

    await port.deleteItem(receipt.itemId)
    expect(await port.diskUsage()).toBe(0)
  })

  it('2.1-Q122: refuses an import over the Web size limit with the stated limit', async () => {
    const port = createBrowserDataLibraryPort({ maxImportBytes: 1024 * 1024 })
    let caught: unknown
    try {
      await port.admitImportBytes('Huge DEM', new Uint8Array(1024 * 1024 + 1), 'GroundElevation')
    } catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(Error)
    expect((caught as Error).message).toContain('1 MiB')
    expect((caught as { kind?: string; maxBytes?: number }).kind).toBe('too_large')
    expect((caught as { maxBytes?: number }).maxBytes).toBe(1024 * 1024)
    expect(await port.diskUsage()).toBe(0)
  })

  it('refuses an import when browser storage quota is full without losing existing items', async () => {
    const port = createBrowserDataLibraryPort({ maxImportBytes: 1024, quotaBytes: 512 })
    await port.admitImportBytes('First', new Uint8Array(400), 'GroundElevation')

    let caught: unknown
    try {
      await port.admitImportBytes('Second', new Uint8Array(200), 'GroundElevation')
    } catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(Error)
    expect((caught as { kind?: string; store?: string }).kind).toBe('quota_refused')
    expect((caught as { store?: string }).store).toBe('library')
    expect((await port.listLibrary()).items.map((item) => item.name)).toEqual(['First'])
  })

  it('decodes a real GeoTIFF, exposes displayDescriptor, samples points, and runs real terrain analysis (2.1.3 N5e-2)', async () => {
    const port = createBrowserDataLibraryPort({
      terrainBackend: {
        slopeWindow: async (elevations) => {
          const out = new Float32Array(elevations.length)
          for (let i = 0; i < elevations.length; i++) out[i] = elevations[i]! * 0.5
          return out
        },
        aspectWindow: async (elevations) => new Float32Array(elevations.length).fill(180),
        frostPocketsWindow: async (elevations) => new Float32Array(elevations.length).fill(0.25),
      },
    })

    // 3x3 real Float32 GeoTIFF over [10, 45, 13, 48] with distinct elevations 10..90
    const elevations = new Float32Array([10, 20, 30, 40, 50, 60, 70, 80, 90])
    const geotiffBytes = encodeSimpleGeoTiff(elevations, 3, 3, [10, 45, 13, 48])
    const { itemId } = await port.admitImportBytes('Orchard DEM', geotiffBytes, 'GroundElevation')

    const snapshot = await port.listLibrary()
    const item = snapshot.items.find((i) => i.id === itemId)!
    expect(item.bounds).toEqual([10, 45, 13, 48])
    expect(item.value_range).toEqual([10, 90])
    expect(item.coverage_cells).toBe('9')

    const descriptor = await port.displayDescriptor({
      kind: 'Source',
      entity_id: itemId,
      expected_generation_id: item.generation_id!,
      relief: false,
      retry: false,
    })
    expect(descriptor.state).toBe('Ready')
    expect(descriptor.assets).toHaveLength(1)
    expect(descriptor.assets[0]!.bounds).toEqual([10, 45, 13, 48])

    // Center cell (11.5, 46.5) -> row 1, col 1 -> 50; outside bounds (0, 0) -> null
    const sampled = await port.samplePoints({
      targets: [{ kind: 'Source', entity_id: itemId, expected_generation_id: item.generation_id! }],
      points: [[11.5, 46.5], [0, 0]],
    })
    expect(sampled[0]).toEqual({ Values: { values: [50, null] } })

    // Run real terrain analysis against the decoded source grid
    const receipt = await port.createAnalysis({
      analysis_id: 'terrain.slope',
      name: 'Orchard Slope',
      inputs: [{ key: 'dem', item_id: itemId }],
      parameters: [],
      outputs: [],
    })
    expect(receipt.item_ids).toHaveLength(1)
    const derivedId = receipt.item_ids[0]!
    const derived = (await port.listLibrary()).items.find((i) => i.id === derivedId)!
    expect(derived.name).toBe('Orchard Slope')
    expect(derived.item_type).toEqual({ kind: 'Raster', quantity: 'Slope' })
    expect(derived.bounds).toEqual([10, 45, 13, 48])
    expect(derived.value_range).toEqual([5, 45])
    expect(derived.provenance?.analysis_id).toBe('terrain.slope')

    const derivedSample = await port.samplePoints({
      targets: [{ kind: 'Derived', entity_id: derivedId, expected_generation_id: derived.generation_id! }],
      points: [[11.5, 46.5]],
    })
    expect(derivedSample[0]).toEqual({ Values: { values: [25] } })

    // Exercise remaining DataLibraryPort lifecycle methods + missing-item paths
    expect(await port.importCoverage(['missing.tif'])).toEqual({ bounds: null, unreadable_files: 1 })
    const emptyReceipt = await port.importItem('Empty', 'GroundElevation', { label: null, unknown: false }, [])
    expect(emptyReceipt.layer_id).toBeTruthy()
    expect((await port.retryImport(emptyReceipt.layer_id)).layer_id).toBe(emptyReceipt.layer_id)
    await port.cancelImport(emptyReceipt.job_id)
    await port.dismissImport(emptyReceipt.layer_id)
    expect((await port.rerunAnalysis(receipt.definition_id)).definition_id).toBe(receipt.definition_id)
    await port.cancelAnalysisJob(receipt.job_id)
    expect((await port.processingHistory(receipt.definition_id)).runs).toEqual([])
    expect((await port.layerCollection(itemId)).member_count).toBe(1)
    expect((await port.displayDescriptor({
      kind: 'Source',
      entity_id: 'missing',
      expected_generation_id: 'g0',
      relief: false,
      retry: false,
    })).state).toBe('Unavailable')
    expect(await port.samplePoints({
      targets: [{ kind: 'Source', entity_id: 'missing', expected_generation_id: 'g0' }],
      points: [[0, 0]],
    })).toEqual([{ Unavailable: { reason: 'MissingGeneration' } }])

    // Exercise aspect & frost_pockets analyses + NaN cell sampling
    const aspectReceipt = await port.createAnalysis({
      analysis_id: 'terrain.aspect',
      name: '',
      inputs: [{ key: 'dem', item_id: itemId }],
      parameters: [],
      outputs: [],
    })
    expect(aspectReceipt.item_ids).toHaveLength(1)
    const frostReceipt = await port.createAnalysis({
      analysis_id: 'terrain.frost-pockets',
      name: 'Frost',
      inputs: [{ key: 'dem', item_id: itemId }],
      parameters: [],
      outputs: [],
    })
    expect(frostReceipt.item_ids).toHaveLength(1)

    // OPFS reload: reopen a fresh port over the same backing storage and verify lazy hydration
    const storedBytes = new Map<string, Uint8Array>()
    let storedIndex: Array<{ item: typeof item; byteLength: number }> = []
    const memStorage = {
      acquireLock: async () => {},
      sweepUnclaimed: async () => [],
      readIndex: async () => storedIndex,
      writeIndex: async (entries: Array<{ item: typeof item; byteLength: number }>) => {
        storedIndex = entries
      },
      writeItemBytes: async (id: string, bytes: Uint8Array) => {
        storedBytes.set(id, bytes)
      },
      readItemBytes: async (id: string) => storedBytes.get(id) ?? null,
      deleteItemBytes: async (id: string) => {
        storedBytes.delete(id)
      },
      attachBfcacheHandlers: () => () => {},
      releaseLock: () => {},
    }
    const opfsPort1 = createBrowserDataLibraryPort({ storage: memStorage as never })
    await opfsPort1.open()
    const { itemId: opfsId } = await opfsPort1.admitImportBytes('Persisted DEM', geotiffBytes, 'GroundElevation')
    const detach = opfsPort1.attachBfcacheHandlers({} as Window)
    detach()
    opfsPort1.dispose()

    const opfsPort2 = createBrowserDataLibraryPort({ storage: memStorage as never })
    await opfsPort2.open()
    const reloadedDesc = await opfsPort2.displayDescriptor({
      kind: 'Source',
      entity_id: opfsId,
      expected_generation_id: `${opfsId}-g1`,
      relief: false,
      retry: false,
    })
    expect(reloadedDesc.state).toBe('Ready')
    expect(reloadedDesc.assets).toHaveLength(1)
    const reloadedSample = await opfsPort2.samplePoints({
      targets: [{ kind: 'Source', entity_id: opfsId, expected_generation_id: `${opfsId}-g1` }],
      points: [[11.5, 46.5]],
    })
    expect(reloadedSample[0]).toEqual({ Values: { values: [50] } })
    await expect(opfsPort2.createAnalysis({
      analysis_id: 'terrain.slope',
      name: 'No Runner',
      inputs: [{ key: 'dem', item_id: opfsId }],
      parameters: [],
      outputs: [],
    })).rejects.toThrow('Web terrain runner is not configured')
    opfsPort2.dispose()

    // Exercise pickGeotiffFiles (no document + cancel + picked) -> importCoverage -> importItem
    expect(await port.pickGeotiffFiles()).toEqual({ kind: 'cancelled' })
    const listeners = new Map<string, () => void>()
    const fakeFile = { name: 'site.tif', arrayBuffer: async () => new Uint8Array(geotiffBytes).buffer }
    let mode: 'cancel' | 'pick' = 'cancel'
    vi.stubGlobal('document', {
      createElement: () => ({
        type: '',
        accept: '',
        multiple: false,
        files: mode === 'pick' ? [fakeFile] : [],
        addEventListener: (ev: string, fn: () => void) => listeners.set(ev, fn),
        click: () => {
          listeners.get(mode === 'pick' ? 'change' : 'cancel')?.()
        },
      }),
    })
    try {
      expect(await port.pickGeotiffFiles()).toEqual({ kind: 'cancelled' })
      mode = 'pick'
      const picked = await port.pickGeotiffFiles()
      expect(picked.kind).toBe('picked')
      if (picked.kind === 'picked') {
        const cov = await port.importCoverage([...picked.paths, 'missing.tif'])
        expect(cov.bounds).toEqual([10, 45, 13, 48])
        expect(cov.unreadable_files).toBe(1)
        const imp = await port.importItem('Picked DEM', 'GroundElevation', { label: 'm', unknown: false }, picked.paths)
        expect(imp.layer_id).toBeTruthy()
      }
    } finally {
      vi.unstubAllGlobals()
    }

    // Exercise NaN cell sampling, empty-library analysis error, and shared Site data map capabilities
    const nanBytes = encodeSimpleGeoTiff(new Float32Array([Number.NaN, Number.NaN, Number.NaN, Number.NaN]), 2, 2, [0, 0, 2, 2])
    const nanGrid = await decodeGeoTiffBytes(nanBytes)
    expect(nanGrid.valueRange).toBeNull()
    expect(sampleGridPoint(nanGrid, 1, 1)).toBeNull()
    const emptyPort = createBrowserDataLibraryPort()
    await expect(emptyPort.createAnalysis({
      analysis_id: 'terrain.slope',
      name: 'Empty',
      inputs: [],
      parameters: [],
      outputs: [],
    })).rejects.toThrow('no source raster item')
    expect(readSharedSiteDataAdditions().lidar).toEqual([])
    const mapCaps = createSharedSiteDataMapCapabilities()
    expect(mapCaps.readSiteHover?.()).toBeNull()

    // Exercise renameItem, deleteImpact, active-job delete guard, resolveAssetUrl Gone, and layerCollection missing
    await port.renameItem(itemId, 'Renamed Orchard')
    expect((await port.listLibrary()).items.find((i) => i.id === itemId)?.name).toBe('Renamed Orchard')
    expect(await port.deleteImpact(itemId)).toEqual({ dependent_item_ids: [] })
    port.markJobActive(itemId, 'job-active-1')
    await expect(port.deleteItem(itemId)).rejects.toThrow('active job')
    port.markJobFinished(itemId, 'job-active-1')
    await port.deleteItem(itemId)
    expect((await port.layerCollection(itemId)).member_count).toBe(0)
    expect(() => port.resolveAssetUrl('canopi-display://asset/gone.tif')).toThrow('DisplayAsset Gone')
    expect(port.resolveAssetUrl('https://example.com/plain.tif')).toBe('https://example.com/plain.tif')

    // Exercise 2-file unionBounds + corrupt file in importCoverage, nodata sampling, and shared shell capabilities
    const fakeFile2 = { name: 'site2.tif', arrayBuffer: async () => new Uint8Array(encodeSimpleGeoTiff(elevations, 3, 3, [12, 44, 15, 49])).buffer }
    const corruptFile = { name: 'bad.tif', arrayBuffer: async () => new Uint8Array([1, 2, 3, 4]).buffer }
    vi.stubGlobal('document', {
      createElement: () => ({
        type: '',
        accept: '',
        multiple: false,
        files: [fakeFile, fakeFile2, corruptFile],
        addEventListener: (ev: string, fn: () => void) => listeners.set(ev, fn),
        click: () => listeners.get('change')?.(),
      }),
    })
    try {
      const picked3 = await port.pickGeotiffFiles()
      if (picked3.kind === 'picked') {
        const cov3 = await port.importCoverage(picked3.paths)
        expect(cov3.bounds).toEqual([10, 44, 15, 49])
        expect(cov3.unreadable_files).toBe(1)
      }
    } finally {
      vi.unstubAllGlobals()
    }
    expect(sampleGridPoint({ ...nanGrid, nodata: -9999, values: new Float32Array([-9999, 1, 2, 3]) }, 0.1, 1.9)).toBeNull()
    expect(sampleGridPoint(nanGrid, 5, 1)).toBeNull()
    expect(sampleGridPoint(nanGrid, 1, -5)).toBeNull()
    expect(sampleGridPoint(nanGrid, 1, 5)).toBeNull()
    const wsCaps = createWorkspaceShellCapabilities()
    expect(wsCaps.addData.isExecutionDisabled({ hasDesign: false, revertAvailable: false, sidePanel: null })).toBe(true)
    expect(wsCaps.startProfile.isExecutionDisabled({ hasDesign: false, revertAvailable: false, sidePanel: null })).toBe(true)
    wsCaps.openDataLibrary.execute()
    wsCaps.startProfile.execute()

    // Exercise remaining branches: emptyPort.open, missing-path importItem, registerDisplayAsset, empty-files change, writeIndex rollback, non-GeoTIFF analysis error
    expect(await emptyPort.open()).toEqual([])
    const syn = await emptyPort.importItem('Synthetic', 'GroundElevation', { label: null, unknown: false }, ['missing.tif'])
    await expect(emptyPort.createAnalysis({
      analysis_id: 'terrain.slope',
      name: 'Syn',
      inputs: [{ key: 'dem', item_id: syn.layer_id }],
      parameters: [],
      outputs: [],
    })).rejects.toThrow('no decoded raster grid')
    emptyPort.registerDisplayAsset('custom://a', { kind: 'url', url: 'blob:custom' })
    expect(emptyPort.resolveAssetUrl('custom://a')).toBe('blob:custom')
    expect(sampleGridPoint({ ...nanGrid, width: 0 }, 1, 1)).toBeNull()
    vi.stubGlobal('document', {
      createElement: () => ({
        type: '',
        accept: '',
        multiple: false,
        files: [],
        addEventListener: (ev: string, fn: () => void) => listeners.set(ev, fn),
        click: () => listeners.get('change')?.(),
      }),
    })
    try {
      expect(await emptyPort.pickGeotiffFiles()).toEqual({ kind: 'cancelled' })
    } finally {
      vi.unstubAllGlobals()
    }
    const failingStorage = {
      ...memStorage,
      writeIndex: async () => {
        throw new Error('disk full')
      },
    }
    const rollbackPort = createBrowserDataLibraryPort({ storage: failingStorage as never })
    await expect(rollbackPort.admitImportBytes('Fail', geotiffBytes, 'GroundElevation')).rejects.toThrow('disk full')

    const missingBytesStorage = { ...memStorage, readItemBytes: async () => null }
    const missingBytesPort = createBrowserDataLibraryPort({ storage: missingBytesStorage as never })
    await missingBytesPort.open()
    expect((await missingBytesPort.displayDescriptor({
      kind: 'Source',
      entity_id: opfsId,
      expected_generation_id: `${opfsId}-g1`,
      relief: false,
      retry: false,
    })).state).toBe('Unavailable')
    const corruptBytesStorage = { ...memStorage, readItemBytes: async () => new Uint8Array([1, 2, 3, 4]) }
    const corruptBytesPort = createBrowserDataLibraryPort({ storage: corruptBytesStorage as never })
    await corruptBytesPort.open()
    expect((await corruptBytesPort.displayDescriptor({
      kind: 'Source',
      entity_id: opfsId,
      expected_generation_id: `${opfsId}-g1`,
      relief: false,
      retry: false,
    })).state).toBe('Ready')

    // Storage-backed derived analysis persistence, terrainRunner getter, no-storage bfcache, and nodata/OOB sampling
    const opfsRunnerPort = createBrowserDataLibraryPort({
      storage: memStorage as never,
      terrainBackend: {
        slopeWindow: async (elev) => new Float32Array(elev.length).fill(12),
        aspectWindow: async (elev) => new Float32Array(elev.length).fill(90),
        frostPocketsWindow: async (elev) => new Float32Array(elev.length).fill(0),
      },
    })
    expect(opfsRunnerPort.terrainRunner).not.toBeNull()
    await opfsRunnerPort.open()
    const persistedDerived = await opfsRunnerPort.createAnalysis({
      analysis_id: 'terrain.slope',
      name: '',
      inputs: [{ key: 'dem', item_id: opfsId }, { key: 'extra', item_id: 'missing' }],
      parameters: [],
      outputs: [],
    })
    expect(persistedDerived.item_ids).toHaveLength(1)
    expect(storedBytes.has(persistedDerived.item_ids[0]!)).toBe(true)
    await opfsRunnerPort.renameItem(opfsId, 'Renamed DEM')
    await opfsRunnerPort.renameItem('missing-id', 'No-op')
    opfsRunnerPort.markJobActive(opfsId, 'j1')
    opfsRunnerPort.markJobActive(opfsId, 'j2')
    opfsRunnerPort.markJobFinished('unknown-item', 'j0')
    opfsRunnerPort.markJobFinished(opfsId, 'j1')
    opfsRunnerPort.markJobFinished(opfsId, 'j2')
    await opfsRunnerPort.deleteItem('missing-id')
    await opfsRunnerPort.deleteItem(persistedDerived.item_ids[0]!)
    opfsRunnerPort.dispose()

    const nullIndexPort = createBrowserDataLibraryPort({
      storage: { ...memStorage, readIndex: async () => null } as never,
    })
    await nullIndexPort.open()
    nullIndexPort.dispose()
    const sparseIndexPort = createBrowserDataLibraryPort({
      storage: { ...memStorage, readIndex: async () => [null] } as never,
    })
    await sparseIndexPort.open()
    sparseIndexPort.dispose()
    expect((await port.displayDescriptor({
      kind: 'Source',
      entity_id: itemId,
      expected_generation_id: 'wrong-gen',
      relief: false,
      retry: false,
    })).state).toBe('Unavailable')
    expect(await port.samplePoints({
      targets: [{ kind: 'Source', entity_id: itemId, expected_generation_id: 'wrong-gen' }],
      points: [[11.5, 46.5]],
    })).toEqual([{ Unavailable: { reason: 'MissingGeneration' } }])
    expect((await port.layerCollection('missing-id')).member_count).toBe(0)

    const failingRunnerPort = createBrowserDataLibraryPort({
      storage: memStorage as never,
      terrainBackend: {
        slopeWindow: async () => {
          throw new Error('wasm failure')
        },
        aspectWindow: async () => new Float32Array(),
        frostPocketsWindow: async () => new Float32Array(),
      },
    })
    await failingRunnerPort.open()
    await expect(failingRunnerPort.createAnalysis({
      analysis_id: 'terrain.slope',
      name: 'Fail Slope',
      inputs: [{ key: 'dem', item_id: opfsId }],
      parameters: [],
      outputs: [],
    })).rejects.toThrow('did not succeed')
    failingRunnerPort.dispose()

    const useOpfsPort = createBrowserDataLibraryPort({ useOpfs: true })
    useOpfsPort.dispose()
    const workerOpfsPort = createBrowserDataLibraryPort({
      useOpfs: true,
      createTerrainWorker: () => ({
        postMessage() {},
        addEventListener() {},
        removeEventListener() {},
        terminate() {},
      }),
    })
    workerOpfsPort.dispose()

    emptyPort.attachBfcacheHandlers({} as Window)()
    expect(sampleGridPoint({ ...nanGrid, nodata: 5, values: new Float32Array([5, 5, 5, 5]) }, 1, 1)).toBeNull()
    expect(sampleGridPoint(nanGrid, -1, 1)).toBeNull()
    expect(sampleGridPoint(nanGrid, 3, 1)).toBeNull()
    expect(sampleGridPoint(nanGrid, 1, -1)).toBeNull()
    expect(sampleGridPoint(nanGrid, 1, 3)).toBeNull()
  })
})
