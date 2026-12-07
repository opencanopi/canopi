import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it, vi } from 'vitest'
import { fromArrayBuffer } from 'geotiff'
import { ANALYSIS_REGISTRY } from '../../generated/analysis-registry'
import { createBrowserDataLibraryPort } from './data-library'
import { decodeGeoTiffBytes, encodeSimpleGeoTiff, sampleGridPoint } from './library-geotiff'
import { createOpfsLibraryStorage } from './library-opfs'
import { lidarFailureMessage } from '../../app/data-library/lidar-failures'
import { storeHealth } from '../../failures/health'

describe('Wave 3 Web OPFS seams', () => {
  it('emits non-empty Elevation offers and honours OtherContinuous unit', async () => {
    const port = createBrowserDataLibraryPort()
    const bytes = encodeSimpleGeoTiff(new Float32Array([10, 20, 30, 40]), 2, 2, [10, 45, 11, 46])
    const { itemId } = await port.admitImportBytes('Site DEM', bytes, 'GroundElevation')
    const { itemId: otherId } = await port.admitImportBytes('Soil pH', bytes, 'OtherContinuous', { label: 'pH', unknown: false })
    const snap = await port.listLibrary()
    const dem = snap.items.find((i) => i.id === itemId)!
    const other = snap.items.find((i) => i.id === otherId)!
    expect(dem.offers.length).toBe(ANALYSIS_REGISTRY.length)
    for (const entry of ANALYSIS_REGISTRY) {
      const offer = dem.offers.find((o) => o.analysis_id === entry.id)
      expect(offer).toEqual({ analysis_id: entry.id, unavailable: null })
    }
    expect(other.units).toBe('pH')
    expect(other.offers.every((o) => o.unavailable?.reason === 'WrongInput')).toBe(true)

    const { itemId: feetId } = await port.admitImportBytes('Feet DEM', bytes, 'GroundElevation', { label: 'ft', unknown: false })
    const { itemId: unknownId } = await port.admitImportBytes('Unknown DEM', bytes, 'GroundElevation', { label: null, unknown: true })
    const snap2 = await port.listLibrary()
    const feetDem = snap2.items.find((i) => i.id === feetId)!
    const unknownDem = snap2.items.find((i) => i.id === unknownId)!
    expect(feetDem.offers.some((o) => o.unavailable?.reason === 'ValuesNotMetres')).toBe(true)
    expect(unknownDem.units).toBe('')
    port.dispose()
  })

  it('encodes multi-tile GeoTIFF (>256px wide) and samples projected grids via inverse projection', async () => {
    const multi = encodeSimpleGeoTiff(new Float32Array(270 * 2).fill(42), 270, 2, [2.0, 48.0, 2.1, 48.01])
    const decoded = await decodeGeoTiffBytes(multi)
    expect(decoded.width).toBe(270)
    expect(decoded.values[269]).toBeCloseTo(42, 3)

    const { sampleGridPoint } = await import('./library-geotiff')
    const projectedGrid = {
      ...decoded,
      proj4Def: '+proj=merc +a=6378137 +b=6378137 +lat_ts=0 +lon_0=0 +x_0=0 +y_0=0 +k=1 +units=m +nadgrids=@null +no_defs',
      rawBounds: [222638, 6106854, 233770, 6108520] as [number, number, number, number],
    }
    expect(sampleGridPoint(projectedGrid, 2.05, 48.005)).toBeCloseTo(42, 3)
    expect(sampleGridPoint(projectedGrid, -10, -10)).toBeNull()
  })

  it('refuses missing input IDs in createAnalysis instead of falling back', async () => {
    const port = createBrowserDataLibraryPort()
    const bytes = encodeSimpleGeoTiff(new Float32Array([10, 20, 30, 40]), 2, 2, [10, 45, 11, 46])
    await port.admitImportBytes('Site DEM', bytes, 'GroundElevation')
    await expect(port.createAnalysis({
      analysis_id: 'slope',
      name: 'Slope',
      inputs: [{ key: 'dem', item_id: 'non-existent-id' }],
      parameters: [],
      outputs: ['slope'],
    })).rejects.toThrow(/no source raster item/)
    port.dispose()
  })

  it('retries openLibrary after failure and reports library_catalogue storeHealth', async () => {
    let attempts = 0
    const storage = {
      isLockHeld: false,
      acquireLock: vi.fn(async () => {
        attempts += 1
        if (attempts === 1) throw new Error('lock unavailable')
      }),
      releaseLock: vi.fn(),
      readIndex: vi.fn(async () => [] as never),
      writeIndex: vi.fn(async () => undefined),
      writeItemBytes: vi.fn(async () => undefined),
      writeItemStream: vi.fn(async () => 0),
      readItemBytes: vi.fn(async () => null),
      readItemRange: vi.fn(async () => null),
      deleteItemBytes: vi.fn(async () => undefined),
      sweepUnclaimed: vi.fn(async () => []),
      attachBfcacheHandlers: () => () => undefined,
    }
    const port = createBrowserDataLibraryPort({ storage })
    await expect(port.open()).rejects.toThrow('lock unavailable')
    expect(storeHealth.peek().library_catalogue?.status.kind).toBe('unavailable')

    await expect(port.open()).resolves.toEqual([])
    expect(storeHealth.peek().library_catalogue?.status.kind).toBe('ready')
    expect(attempts).toBe(2)
    port.dispose()
  })

  it('encodes tiled GeoTIFF with GeoKeys accepted by cog-tiler-wasm and rewrites finite -9999 GDALNoData to NaN', async () => {
    const input = new Float32Array([100, -9999, 120, 130])
    const bytes = encodeSimpleGeoTiff(input, 2, 2, [2.0, 48.0, 2.01, 48.01])
    const tiff = await fromArrayBuffer(new Uint8Array(bytes).buffer)
    const image = await tiff.getImage()
    expect(image.isTiled).toBe(true)
    expect(image.getGeoKeys()?.GeographicTypeGeoKey).toBe(4326)
    expect(Number.isNaN(image.getGDALNoData() ?? Number.NaN)).toBe(true)

    // Verify cog-tiler-wasm openCog accepts our tiled GeoTIFF without throwing "image is striped, not tiled".
    vi.stubGlobal('fetch', async (input: RequestInfo | URL) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
      const data = readFileSync(fileURLToPath(url))
      return new Response(new Uint8Array(data), { headers: { 'content-type': 'application/wasm' } })
    })
    try {
      const cogMod = await import('cog-tiler-wasm')
      await cogMod.init()
      const cog = await cogMod.openCog(bytes)
      expect(cog).toBeTruthy()
    } finally {
      vi.unstubAllGlobals()
    }

    // Patch GDAL_NODATA tag inline from "nan\0" to "-99\0" (finite numeric nodata) and verify decode rewrites -99 -> NaN.
    const withFiniteNoData = encodeSimpleGeoTiff(new Float32Array([100, -99, 120, 130]), 2, 2, [2.0, 48.0, 2.01, 48.01])
    for (let i = 0; i < withFiniteNoData.length - 4; i++) {
      if (withFiniteNoData[i] === 0x6e && withFiniteNoData[i + 1] === 0x61 && withFiniteNoData[i + 2] === 0x6e && withFiniteNoData[i + 3] === 0x00) {
        withFiniteNoData[i] = 0x2d     // '-'
        withFiniteNoData[i + 1] = 0x39 // '9'
        withFiniteNoData[i + 2] = 0x39 // '9'
        withFiniteNoData[i + 3] = 0x00
        break
      }
    }
    const decoded = await decodeGeoTiffBytes(withFiniteNoData)
    expect(decoded.width).toBe(2)
    expect(decoded.height).toBe(2)
    expect(decoded.nodata).toBe(-99)
    expect(Number.isNaN(decoded.values[1]!)).toBe(true)
    expect(decoded.values[0]).toBeCloseTo(100, 3)
    expect(decoded.coverageCells).toBe(3)
  })

  it('maps all 4 Web library error codes in lidarFailureMessage', () => {
    const overLimit = lidarFailureMessage(Object.assign(new Error('too big'), { code: 'over_web_limit', limit: 50 * 1024 * 1024 }), false)
    const quota = lidarFailureMessage(Object.assign(new Error('quota'), { code: 'quota_refused' }), false)
    const held = lidarFailureMessage(Object.assign(new Error('held'), { code: 'library_held_elsewhere' }), false)
    const unavail = lidarFailureMessage(Object.assign(new Error('unavail'), { code: 'library_storage_unavailable' }), false)
    expect(overLimit).not.toBe('')
    expect(quota).toBe(held)
    expect(held).toBe(unavail)
    expect(overLimit).not.toBe(quota)
  })

  it('preserves quota_refused across OPFS worker postMessage and recovers after worker onerror', async () => {
    let spawned = 0
    const storage = createOpfsLibraryStorage({
      locks: null,
      createOpfsWorker: () => {
        spawned += 1
        const instance = spawned
        const msgListeners = new Set<(e: MessageEvent) => void>()
        const errListeners = new Set<(e: Event) => void>()
        return {
          postMessage(msg: { id: number; op: string }) {
            queueMicrotask(() => {
              if (instance === 1 && msg.op === 'writeIndex') {
                for (const fn of errListeners) fn(new Event('error'))
              } else if (msg.op === 'writeIndex') {
                for (const fn of msgListeners) {
                  fn({ data: { id: msg.id, ok: false, error: 'disk full', errorCode: 'quota_refused' } } as MessageEvent)
                }
              } else {
                for (const fn of msgListeners) fn({ data: { id: msg.id, ok: true, result: [] } } as MessageEvent)
              }
            })
          },
          addEventListener(type: string, fn: never) {
            if (type === 'message') msgListeners.add(fn)
            else errListeners.add(fn)
          },
          removeEventListener(type: string, fn: never) {
            if (type === 'message') msgListeners.delete(fn)
            else errListeners.delete(fn)
          },
          terminate: vi.fn(),
        }
      },
    })

    await expect(storage.writeIndex([])).rejects.toThrow(/crashed/)
    expect(spawned).toBe(1)

    await expect(storage.writeIndex([])).rejects.toMatchObject({ code: 'quota_refused' })
    expect(spawned).toBe(2)
  })

  it('honours frost_pockets radius_m Number param and rolls back OPFS blob if writeIndex fails', async () => {
    const deleteItemBytes = vi.fn(async () => undefined)
    let writes = 0
    const storage = {
      isLockHeld: true,
      acquireLock: vi.fn(async () => undefined),
      releaseLock: vi.fn(),
      readIndex: vi.fn(async () => [] as never),
      writeIndex: vi.fn(async () => {
        writes += 1
        if (writes === 2) throw new Error('index write failed')
      }),
      writeItemBytes: vi.fn(async () => undefined),
      writeItemStream: vi.fn(async () => 0),
      readItemBytes: vi.fn(async () => null),
      readItemRange: vi.fn(async () => null),
      deleteItemBytes,
      sweepUnclaimed: vi.fn(async () => []),
      attachBfcacheHandlers: () => () => undefined,
    }
    const receivedRadius: number[] = []
    const port = createBrowserDataLibraryPort({
      storage,
      terrainBackend: {
        slopeWindow: (_e, w, h) => new Float32Array(w * h).fill(1),
        aspectWindow: (_e, w, h) => new Float32Array(w * h).fill(1),
        frostPocketsWindow: (_e, w, h, radiusCells) => {
          receivedRadius.push(radiusCells)
          return new Float32Array(w * h).fill(1)
        },
      },
    })
    const bytes = encodeSimpleGeoTiff(new Float32Array([10, 20, 30, 40]), 2, 2, [2.0, 48.0, 2.0002, 48.0002])
    const { itemId } = await port.admitImportBytes('Site DEM', bytes, 'GroundElevation')
    await expect(port.createAnalysis({
      analysis_id: 'terrain.frost-pockets',
      name: 'Frost',
      inputs: [{ key: 'dem', item_id: itemId }],
      parameters: [{ key: 'radius_m', value: { Number: 30 } }],
      outputs: ['frost_pockets'],
    })).rejects.toThrow('index write failed')
    expect(receivedRadius[0]).toBeGreaterThan(1)
    expect(deleteItemBytes).toHaveBeenCalledTimes(1)
    expect(await port.diskUsage()).toBeGreaterThan(0)
    expect(await port.deleteImpact(itemId)).toEqual({ dependent_item_ids: [] })
    expect((await port.layerCollection(itemId)).member_count).toBe(1)
    expect((await port.processingHistory('def-1')).runs).toEqual([])
    expect((await port.rerunAnalysis('def-1')).definition_id).toBe('def-1')
    await port.cancelImport('job-1')
    await port.cancelAnalysisJob('job-1')
    await port.retryImport(itemId)
    await port.renameItem(itemId, 'Renamed DEM')
    await port.displayDescriptor({ kind: 'Source', entity_id: itemId, expected_generation_id: null, relief: false })
    await port.samplePoints({ targets: [{ kind: 'Source', entity_id: itemId, expected_generation_id: '' }], points: [[2.0001, 48.0001]] })
    port.registerDisplayAsset('custom://x', { kind: 'url', url: 'https://example.test/x' })
    expect(port.resolveAssetUrl('custom://x')).toBe('https://example.test/x')
    expect(port.resolveAssetUrl('https://example.test/y')).toBe('https://example.test/y')
    expect((await port.importCoverage(['missing'])).unreadable_files).toBe(1)
    port.attachBfcacheHandlers({ addEventListener: vi.fn(), removeEventListener: vi.fn() } as unknown as Window)()
    port.dispose()
  })

  it('reprojects projected EPSG:3857 GeoTIFF corners to WGS84 and inverse-projects sampleGridPoint', async () => {
    const values = new Float32Array([10, 20, 30, 40])
    const tif = encodeSimpleGeoTiff(values, 2, 2, [222638.98, 6106854.83, 222738.98, 6106954.83])
    // Patch GeoKeyDirectoryTag in the encoded TIFF from Geographic EPSG:4326 to Projected EPSG:3857:
    // geoKeys sits at ifdOffset(8) + ifdSize(2+15*12+4=186) + scale(24) + tiepoint(48) = 266.
    const view = new DataView(tif.buffer, tif.byteOffset, tif.byteLength)
    const geoKeysOffset = 266
    view.setUint16(geoKeysOffset + 7 * 2, 1, true) // GTModelTypeGeoKey = 1 (ModelTypeProjected)
    view.setUint16(geoKeysOffset + 12 * 2, 3072, true) // ProjectedCSTypeGeoKey
    view.setUint16(geoKeysOffset + 15 * 2, 3857, true) // EPSG:3857
    const grid = await decodeGeoTiffBytes(tif)
    expect(grid.proj4Def).toBeTruthy()
    expect(grid.bounds[0]).toBeCloseTo(2.0, 2)
    expect(grid.bounds[1]).toBeCloseTo(48.0, 2)
    expect(sampleGridPoint(grid, 2.0002, 48.0005)).toBe(10)
    expect(sampleGridPoint(grid, 2.0007, 48.0001)).toBe(40)
  })
})
