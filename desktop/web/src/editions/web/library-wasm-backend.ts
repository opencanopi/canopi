// editions/web/library-wasm-backend.ts: Async child-worker bridge implementing TerrainKernelBackend
// over postMessage with transferable Float32Array buffers and clean termination (2.1.3 N5c, 2.1-M151).

import type { createWebTerrainEngineRunner } from './library-engine'

type TerrainKernelBackend = Parameters<typeof createWebTerrainEngineRunner>[0]['backend']

interface TerrainWorkerRequest {
  readonly id: number
  readonly op: 'slope' | 'aspect' | 'frost_pockets' | 'contours' | 'water_flow' | 'catchments'
  readonly elevations: Float32Array
  readonly width: number
  readonly height: number
  readonly cellX?: number
  readonly cellY?: number
  readonly radiusCells?: number
  readonly options?: Float64Array
  readonly outletsXy?: Float64Array
}

interface TerrainWorkerResponse {
  readonly id: number
  readonly ok: boolean
  readonly values?: Float32Array
  readonly geojson?: string
  readonly error?: string
}

interface WorkerPortLike {
  postMessage(message: TerrainWorkerRequest, transfer?: Transferable[]): void
  addEventListener(type: 'message' | 'error', listener: (event: MessageEvent | ErrorEvent) => void): void
  removeEventListener(type: 'message' | 'error', listener: (event: MessageEvent | ErrorEvent) => void): void
  terminate(): void
}

interface WasmTerrainWorkerBackend extends TerrainKernelBackend {
  contoursWholeGrid(
    elevations: Float32Array,
    width: number,
    height: number,
    options: Float64Array,
  ): Promise<string>
  waterFlowWholeGrid(
    elevations: Float32Array,
    width: number,
    height: number,
    options: Float64Array,
  ): Promise<string>
  catchmentsWholeGrid(
    elevations: Float32Array,
    width: number,
    height: number,
    options: Float64Array,
    outletsXy: Float64Array,
  ): Promise<string>
  dispose(): void
}

export function createWasmTerrainWorkerBackend(createWorker: () => WorkerPortLike): WasmTerrainWorkerBackend {
  let worker: WorkerPortLike | null = null
  let nextId = 1
  const pending = new Map<
    number,
    { resolve: (v: Float32Array | string) => void; reject: (e: Error) => void }
  >()

  const onMessage = (event: MessageEvent | ErrorEvent): void => {
    const data = (event as MessageEvent<TerrainWorkerResponse>).data
    if (!data || typeof data.id !== 'number') return
    const entry = pending.get(data.id)
    if (!entry) return
    pending.delete(data.id)
    if (data.ok && data.values) {
      entry.resolve(data.values)
    } else if (data.ok && typeof data.geojson === 'string') {
      entry.resolve(data.geojson)
    } else {
      entry.reject(new Error(data.error ?? 'Terrain worker execution failed'))
    }
  }

  const onError = (event: MessageEvent | ErrorEvent): void => {
    const message = (event as ErrorEvent).message || 'Terrain worker crashed'
    const err = new Error(message)
    if (worker) {
      worker.removeEventListener('message', onMessage)
      worker.removeEventListener('error', onError)
      worker.terminate()
      worker = null
    }
    for (const entry of pending.values()) {
      entry.reject(err)
    }
    pending.clear()
  }

  function ensureWorker(): WorkerPortLike {
    if (!worker) {
      worker = createWorker()
      worker.addEventListener('message', onMessage)
      worker.addEventListener('error', onError)
    }
    return worker
  }

  function dispatch(request: Omit<TerrainWorkerRequest, 'id'>): Promise<Float32Array> {
    return dispatchRaw(request) as Promise<Float32Array>
  }

  function dispatchGeoJson(request: Omit<TerrainWorkerRequest, 'id'>): Promise<string> {
    return dispatchRaw(request) as Promise<string>
  }

  function dispatchRaw(request: Omit<TerrainWorkerRequest, 'id'>): Promise<Float32Array | string> {
    const w = ensureWorker()
    const id = nextId++
    const copy = new Float32Array(request.elevations.length)
    copy.set(request.elevations)
    return new Promise<Float32Array | string>((resolve, reject) => {
      pending.set(id, { resolve, reject })
      try {
        w.postMessage({ ...request, id, elevations: copy }, [copy.buffer])
      } catch (postError) {
        pending.delete(id)
        reject(postError instanceof Error ? postError : new Error(String(postError)))
      }
    })
  }

  return {
    slopeWindow(elevations, width, height, cellX, cellY) {
      return dispatch({ op: 'slope', elevations, width, height, cellX, cellY })
    },
    aspectWindow(elevations, width, height, cellX, cellY) {
      return dispatch({ op: 'aspect', elevations, width, height, cellX, cellY })
    },
    frostPocketsWindow(elevations, width, height, radiusCells) {
      return dispatch({ op: 'frost_pockets', elevations, width, height, radiusCells })
    },
    contoursWholeGrid(elevations, width, height, options) {
      return dispatchGeoJson({ op: 'contours', elevations, width, height, options })
    },
    waterFlowWholeGrid(elevations, width, height, options) {
      return dispatchGeoJson({ op: 'water_flow', elevations, width, height, options })
    },
    catchmentsWholeGrid(elevations, width, height, options, outletsXy) {
      return dispatchGeoJson({ op: 'catchments', elevations, width, height, options, outletsXy })
    },
    dispose(): void {
      if (worker) {
        worker.removeEventListener('message', onMessage)
        worker.removeEventListener('error', onError)
        worker.terminate()
        worker = null
      }
      const err = new Error('Terrain worker disposed')
      for (const entry of pending.values()) {
        entry.reject(err)
      }
      pending.clear()
    },
  }
}
