import { describe, expect, it, vi } from 'vitest'

let failInitOnce = true

vi.mock('../../../../../canopi-library-wasm/glue.js', () => ({
  default: vi.fn(async () => {
    if (failInitOnce) {
      failInitOnce = false
      throw new Error('transient wasm fetch error')
    }
  }),
  moduleUrl: 'mock://canopi_library_wasm_bg.wasm',
  slope_window: vi.fn((elevs: Float32Array) => new Float32Array(elevs.length).fill(30)),
  aspect_window: vi.fn((elevs: Float32Array) => {
    const out = new Float32Array(elevs.length).fill(90)
    out[0] = -1.0
    return out
  }),
  frost_pockets_window: vi.fn((elevs: Float32Array) => new Float32Array(elevs.length).fill(1.5)),
  contours_whole_grid: vi.fn(() => '{"type":"FeatureCollection","op":"contours","features":[]}'),
  water_flow_whole_grid: vi.fn(() => '{"type":"FeatureCollection","op":"water_flow","features":[]}'),
  catchments_whole_grid: vi.fn(() => '{"type":"FeatureCollection","op":"catchments","features":[]}'),
}))

describe('library-terrain.worker.ts (2.1.3 N5d)', () => {
  it('retries after a transient init failure, maps aspect -1.0 to NaN, and handles slope/frost_pockets', async () => {
    const listeners: Array<(event: MessageEvent) => void> = []
    const posted: Array<{ data: { id: number; ok: boolean; values?: Float32Array; geojson?: string; error?: string }; transfer?: unknown }> = []

    vi.stubGlobal('self', {
      addEventListener: (type: string, fn: EventListenerOrEventListenerObject) => {
        if (type === 'message' && typeof fn === 'function') listeners.push(fn as (event: MessageEvent) => void)
      },
      postMessage: (data: unknown, options?: unknown) => {
        posted.push({ data: data as { id: number; ok: boolean; values?: Float32Array; error?: string }, transfer: options })
      },
    })

    try {
      await import('./library-terrain.worker')
      expect(listeners).toHaveLength(1)
      const send = async (data: unknown) => {
        listeners[0]!({ data } as MessageEvent)
        await new Promise((r) => setTimeout(r, 0))
      }

      // Invalid message ignored
      await send(null)
      expect(posted).toHaveLength(0)

      // First call fails init -> readyPromise resets -> error posted
      await send({ id: 1, op: 'slope', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[0]!.data).toMatchObject({ id: 1, ok: false, error: 'transient wasm fetch error' })

      // Second call succeeds (retry works)
      await send({ id: 2, op: 'slope', elevations: new Float32Array(4), width: 2, height: 2, cellX: 1, cellY: 1 })
      expect(posted[1]!.data.ok).toBe(true)
      expect(posted[1]!.data.values?.[0]).toBe(30)

      // Aspect maps -1.0 -> NaN
      await send({ id: 3, op: 'aspect', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[2]!.data.ok).toBe(true)
      expect(Number.isNaN(posted[2]!.data.values?.[0])).toBe(true)
      expect(posted[2]!.data.values?.[1]).toBe(90)

      // Frost pockets (default radiusCells)
      await send({ id: 4, op: 'frost_pockets', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[3]!.data.ok).toBe(true)
      expect(posted[3]!.data.values?.[0]).toBe(1.5)

      // Slope with default cellX/cellY
      await send({ id: 5, op: 'slope', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[4]!.data.ok).toBe(true)

      // Whole-grid contours, water_flow, catchments (with and without options/outletsXy)
      await send({ id: 6, op: 'contours', elevations: new Float32Array(4), width: 2, height: 2, options: new Float64Array(11) })
      expect(posted[5]!.data.geojson).toContain('"contours"')
      await send({ id: 7, op: 'contours', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[6]!.data.ok).toBe(true)
      await send({ id: 8, op: 'water_flow', elevations: new Float32Array(4), width: 2, height: 2, options: new Float64Array(10) })
      expect(posted[7]!.data.geojson).toContain('"water_flow"')
      await send({ id: 9, op: 'water_flow', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[8]!.data.ok).toBe(true)
      await send({ id: 10, op: 'catchments', elevations: new Float32Array(4), width: 2, height: 2, options: new Float64Array(10), outletsXy: new Float64Array([1, 2]) })
      expect(posted[9]!.data.geojson).toContain('"catchments"')
      await send({ id: 11, op: 'catchments', elevations: new Float32Array(4), width: 2, height: 2 })
      expect(posted[10]!.data.ok).toBe(true)
    } finally {
      vi.unstubAllGlobals()
    }
  })
})
