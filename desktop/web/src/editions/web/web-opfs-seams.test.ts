// @vitest-environment jsdom

import { describe, expect, it, vi } from 'vitest'
import { fromArrayBuffer } from 'geotiff'
import { createBrowserDataLibraryPort } from './data-library'
import { decodeGeoTiffBytes, encodeSimpleGeoTiff } from './library-geotiff'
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
    expect(dem.offers.length).toBeGreaterThan(0)
    expect(dem.offers.some((o) => o.analysis_id === 'slope' && o.unavailable === null)).toBe(true)
    expect(other.units).toBe('pH')
    expect(other.offers).toEqual([])
    port.dispose()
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
    })).rejects.toThrow(/not found/)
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

  it('encodes tiled GeoTIFF with GeoKeys and GDAL_NODATA and rewrites nodata to NaN on decode', async () => {
    const input = new Float32Array([100, Number.NaN, 120, 130])
    const bytes = encodeSimpleGeoTiff(input, 2, 2, [2.0, 48.0, 2.01, 48.01])
    const tiff = await fromArrayBuffer(new Uint8Array(bytes).buffer)
    const image = await tiff.getImage()
    expect(image.isTiled).toBe(true)
    expect(image.getGeoKeys()?.GeographicTypeGeoKey).toBe(4326)
    expect(Number.isNaN(image.getGDALNoData() ?? Number.NaN)).toBe(true)

    const decoded = await decodeGeoTiffBytes(bytes)
    expect(decoded.width).toBe(2)
    expect(decoded.height).toBe(2)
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
})
