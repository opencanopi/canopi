// Owner of the canopi-library-wasm terrain worker glue boundary (wasm-glue-only-in-adapter, ADR 0022, 2.1-M151).
// Invariants: only this worker imports canopi-library-wasm/glue.js; resets readyPromise on init failure;
// maps ASPECT_FLAT_SENTINEL (-1.0) to NaN for Desktop parity (2.1-Q65, 2.1-M44); transfers Float32Array results.

import init, {
  aspect_window,
  frost_pockets_window,
  moduleUrl,
  slope_window,
} from '../../../../../canopi-library-wasm/glue.js'

interface TerrainWorkerRequest {
  readonly id: number
  readonly op: 'slope' | 'aspect' | 'frost_pockets'
  readonly elevations: Float32Array
  readonly width: number
  readonly height: number
  readonly cellX?: number
  readonly cellY?: number
  readonly radiusCells?: number
}

let readyPromise: Promise<unknown> | null = null

const ASPECT_FLAT_SENTINEL = -1.0

function ensureInitialized(): Promise<unknown> {
  if (!readyPromise) {
    readyPromise = init(moduleUrl).catch((error) => {
      readyPromise = null
      throw error
    })
  }
  return readyPromise
}

self.addEventListener('message', (event: MessageEvent<TerrainWorkerRequest>) => {
  const req = event.data
  if (!req || typeof req.id !== 'number') return
  void (async () => {
    try {
      await ensureInitialized()
      let values: Float32Array
      if (req.op === 'slope') {
        values = slope_window(req.elevations, req.width, req.height, req.cellX ?? 1, req.cellY ?? 1)
      } else if (req.op === 'aspect') {
        values = aspect_window(req.elevations, req.width, req.height, req.cellX ?? 1, req.cellY ?? 1)
        for (let i = 0; i < values.length; i++) {
          if (values[i] === ASPECT_FLAT_SENTINEL) values[i] = Number.NaN
        }
      } else {
        values = frost_pockets_window(req.elevations, req.width, req.height, req.radiusCells ?? 1)
      }
      self.postMessage({ id: req.id, ok: true, values }, { transfer: [values.buffer] })
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      self.postMessage({ id: req.id, ok: false, error: message })
    }
  })()
})
