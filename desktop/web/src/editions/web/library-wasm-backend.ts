// editions/web/library-wasm-backend.ts: Async child-worker bridge implementing TerrainKernelBackend
// over postMessage with transferable Float32Array buffers and clean termination (2.1.3 N5c, 2.1-M151).

import type { createWebTerrainEngineRunner } from './library-engine'

type TerrainKernelBackend = Parameters<typeof createWebTerrainEngineRunner>[0]['backend']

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

interface TerrainWorkerResponse {
  readonly id: number
  readonly ok: boolean
  readonly values?: Float32Array
  readonly error?: string
}

interface WorkerPortLike {
  postMessage(message: TerrainWorkerRequest, transfer?: Transferable[]): void
  addEventListener(type: 'message' | 'error', listener: (event: MessageEvent | ErrorEvent) => void): void
  removeEventListener(type: 'message' | 'error', listener: (event: MessageEvent | ErrorEvent) => void): void
  terminate(): void
}

interface WasmTerrainWorkerBackend extends TerrainKernelBackend {
  dispose(): void
}

export function createWasmTerrainWorkerBackend(createWorker: () => WorkerPortLike): WasmTerrainWorkerBackend {
  let worker: WorkerPortLike | null = null
  let nextId = 1
  const pending = new Map<number, { resolve: (v: Float32Array) => void; reject: (e: Error) => void }>()

  const onMessage = (event: MessageEvent | ErrorEvent): void => {
    const data = (event as MessageEvent<TerrainWorkerResponse>).data
    if (!data || typeof data.id !== 'number') return
    const entry = pending.get(data.id)
    if (!entry) return
    pending.delete(data.id)
    if (data.ok && data.values) {
      entry.resolve(data.values)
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
    const w = ensureWorker()
    const id = nextId++
    const copy = new Float32Array(request.elevations.length)
    copy.set(request.elevations)
    return new Promise<Float32Array>((resolve, reject) => {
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
