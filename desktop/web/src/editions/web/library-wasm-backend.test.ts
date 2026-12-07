import { describe, expect, it } from 'vitest'
import { createWasmTerrainWorkerBackend } from './library-wasm-backend'

type WorkerLike = ReturnType<Parameters<typeof createWasmTerrainWorkerBackend>[0]>

function createFakeTerrainWorker(options?: { readonly failOp?: string }): WorkerLike & { readonly terminated: boolean } {
  const listeners = new Map<string, Set<(event: MessageEvent | ErrorEvent) => void>>()
  let terminated = false

  return {
    get terminated(): boolean {
      return terminated
    },
    addEventListener(type, listener) {
      let set = listeners.get(type)
      if (!set) {
        set = new Set()
        listeners.set(type, set)
      }
      set.add(listener)
    },
    removeEventListener(type, listener) {
      listeners.get(type)?.delete(listener)
    },
    postMessage(message) {
      queueMicrotask(() => {
        if (terminated) return
        if (options?.failOp === message.op) {
          for (const fn of listeners.get('message') ?? []) {
            fn({ data: { id: message.id, ok: false, error: `${message.op} failed` } } as MessageEvent)
          }
          return
        }
        const fill = message.op === 'slope' ? 45 : message.op === 'aspect' ? 90 : 2
        const values = new Float32Array(message.elevations.length).fill(fill)
        for (const fn of listeners.get('message') ?? []) {
          fn({ data: { id: message.id, ok: true, values } } as MessageEvent)
        }
      })
    },
    terminate() {
      terminated = true
    },
  }
}

describe('Web Data library WASM child-worker terrain backend (2.1.3 N5c)', () => {
  it('dispatches slope, aspect, and frost_pockets over postMessage and terminates cleanly on dispose', async () => {
    let workerInstance: (WorkerLike & { readonly terminated: boolean }) | null = null
    const backend = createWasmTerrainWorkerBackend(() => {
      workerInstance = createFakeTerrainWorker()
      return workerInstance
    })

    const dem = new Float32Array(9)
    expect((await backend.slopeWindow(dem, 3, 3, 1, 1))[4]).toBe(45)
    expect((await backend.aspectWindow(dem, 3, 3, 1, 1))[4]).toBe(90)
    expect((await backend.frostPocketsWindow(dem, 3, 3, 1))[4]).toBe(2)

    backend.dispose()
    expect(workerInstance!.terminated).toBe(true)
  })

  it('propagates worker errors and rejects in-flight requests on dispose', async () => {
    const failing = createWasmTerrainWorkerBackend(() => createFakeTerrainWorker({ failOp: 'slope' }))
    await expect(failing.slopeWindow(new Float32Array(9), 3, 3, 1, 1)).rejects.toThrow('slope failed')
    failing.dispose()

    const pendingBackend = createWasmTerrainWorkerBackend(() => ({
      addEventListener() {},
      removeEventListener() {},
      postMessage() {},
      terminate() {},
    }))
    const inFlight = pendingBackend.slopeWindow(new Float32Array(9), 3, 3, 1, 1)
    pendingBackend.dispose()
    await expect(inFlight).rejects.toThrow('Terrain worker disposed')
  })

  it('terminates and respawns a fresh worker after a crash error event', async () => {
    let spawnCount = 0
    const backend = createWasmTerrainWorkerBackend(() => {
      spawnCount += 1
      if (spawnCount === 1) {
        const listeners = new Map<string, Set<(event: MessageEvent | ErrorEvent) => void>>()
        return {
          addEventListener(type, fn) {
            let set = listeners.get(type)
            if (!set) {
              set = new Set()
              listeners.set(type, set)
            }
            set.add(fn)
          },
          removeEventListener(type, fn) {
            listeners.get(type)?.delete(fn)
          },
          postMessage() {
            queueMicrotask(() => {
              for (const fn of listeners.get('error') ?? []) {
                fn({ message: 'WASM trap' } as ErrorEvent)
              }
            })
          },
          terminate() {},
        }
      }
      return createFakeTerrainWorker()
    })

    await expect(backend.slopeWindow(new Float32Array(9), 3, 3, 1, 1)).rejects.toThrow('WASM trap')
    expect((await backend.slopeWindow(new Float32Array(9), 3, 3, 1, 1))[4]).toBe(45)
    expect(spawnCount).toBe(2)
    backend.dispose()
  })

  it('rejects cleanly when postMessage throws and ignores malformed or unknown responses', async () => {
    const throwingBackend = createWasmTerrainWorkerBackend(() => ({
      addEventListener() {},
      removeEventListener() {},
      postMessage() {
        throw new Error('DataCloneError')
      },
      terminate() {},
    }))
    await expect(throwingBackend.slopeWindow(new Float32Array(4), 2, 2, 1, 1)).rejects.toThrow('DataCloneError')
    throwingBackend.dispose()

    const listeners = new Map<string, Set<(event: MessageEvent | ErrorEvent) => void>>()
    const fallbackBackend = createWasmTerrainWorkerBackend(() => ({
      addEventListener(type, fn) {
        let set = listeners.get(type)
        if (!set) {
          set = new Set()
          listeners.set(type, set)
        }
        set.add(fn)
      },
      removeEventListener(type, fn) {
        listeners.get(type)?.delete(fn)
      },
      postMessage(message) {
        queueMicrotask(() => {
          for (const fn of listeners.get('message') ?? []) {
            fn({ data: null } as MessageEvent)
            fn({ data: { id: 9999, ok: true, values: new Float32Array(1) } } as MessageEvent)
            fn({ data: { id: message.id, ok: false } } as MessageEvent)
          }
        })
      },
      terminate() {},
    }))
    await expect(fallbackBackend.slopeWindow(new Float32Array(4), 2, 2, 1, 1)).rejects.toThrow(
      'Terrain worker execution failed',
    )
    fallbackBackend.dispose()
  })

  it('dispatches contours, water_flow, and catchments whole-grid ops and surfaces over_web_limit errors', async () => {
    const listeners = new Map<string, Set<(event: MessageEvent | ErrorEvent) => void>>()
    const ops: string[] = []
    const backend = createWasmTerrainWorkerBackend(() => ({
      addEventListener(type, fn) {
        let set = listeners.get(type)
        if (!set) {
          set = new Set()
          listeners.set(type, set)
        }
        set.add(fn)
      },
      removeEventListener(type, fn) {
        listeners.get(type)?.delete(fn)
      },
      postMessage(message) {
        ops.push(message.op)
        queueMicrotask(() => {
          for (const fn of listeners.get('message') ?? []) {
            if (message.op === 'water_flow' && (message.options?.[9] ?? 0) < message.width * message.height) {
              fn({ data: { id: message.id, ok: false, error: 'over_web_limit{limit=10}' } } as MessageEvent)
            } else {
              fn({
                data: {
                  id: message.id,
                  ok: true,
                  geojson: `{"type":"FeatureCollection","op":"${message.op}","features":[]}`,
                },
              } as MessageEvent)
            }
          }
        })
      },
      terminate() {},
    }))

    const dem = new Float32Array(16)
    const c = await backend.contoursWholeGrid(dem, 4, 4, new Float64Array(11))
    expect(c).toContain('"op":"contours"')
    const w = await backend.waterFlowWholeGrid(dem, 4, 4, new Float64Array([0, 0, 1, 1, Number.NaN, 3857, 1, 10, 5, 100]))
    expect(w).toContain('"op":"water_flow"')
    const ws = await backend.catchmentsWholeGrid(
      dem,
      4,
      4,
      new Float64Array([0, 0, 1, 1, Number.NaN, 3857, 1, 10, 5, 100]),
      new Float64Array([2, 2]),
    )
    expect(ws).toContain('"op":"catchments"')
    await expect(
      backend.waterFlowWholeGrid(dem, 4, 4, new Float64Array([0, 0, 1, 1, Number.NaN, 3857, 1, 10, 5, 10])),
    ).rejects.toThrow('over_web_limit{limit=10}')
    expect(ops).toEqual(['contours', 'water_flow', 'catchments', 'water_flow'])
    backend.dispose()
  })
})
