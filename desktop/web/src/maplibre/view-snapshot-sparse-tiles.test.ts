// @vitest-environment jsdom

import { describe, expect, it, vi } from 'vitest'
import { createViewSnapshotMap, VIEW_SNAPSHOT_SCENE_LAYER_ID, type ViewSnapshotRequest } from './view-snapshot-map'
import type { SceneHostLayer } from './scene-host-layer'

function makeFakeMap() {
  const listeners = new Map<string, Set<(event?: unknown) => void>>()
  const canvas = document.createElement('canvas')
  canvas.width = 200
  canvas.height = 100
  Object.defineProperties(canvas, {
    getContext: { configurable: true, value: () => ({}) },
    clientWidth: { get: () => 200 },
    clientHeight: { get: () => 100 },
  })
  const layers = new Map<string, unknown>()
  const canvasContainer = document.createElement('div')
  return {
    getCanvas: () => canvas,
    getCanvasContainer: () => canvasContainer,
    getCenter: () => ({ lng: 13, lat: 23 }),
    getZoom: () => 18,
    getBearing: () => 0,
    getPitch: () => 0,
    project: () => ({ x: 100, y: 50 }),
    unproject: () => ({ lng: 13, lat: 23 }),
    jumpTo: vi.fn(),
    setTransformConstrain: vi.fn(),
    stop: vi.fn(),
    resize: vi.fn(),
    triggerRepaint: vi.fn(),
    redraw: vi.fn(),
    remove: vi.fn(),
    loaded: () => true,
    areTilesLoaded: () => true,
    addLayer: vi.fn((layer: { id: string }) => { layers.set(layer.id, layer) }),
    getLayer: (id: string) => layers.get(id),
    getSource: () => undefined,
    addSource: vi.fn(),
    removeLayer: vi.fn(),
    removeSource: vi.fn(),
    setTerrain: vi.fn(),
    on(type: string, fn: (event?: unknown) => void) {
      let set = listeners.get(type)
      if (!set) { set = new Set(); listeners.set(type, set) }
      set.add(fn)
    },
    off(type: string, fn: (event?: unknown) => void) {
      listeners.get(type)?.delete(fn)
    },
    fire(type: string, event?: unknown) {
      for (const fn of [...(listeners.get(type) ?? [])]) fn(event)
    },
  }
}

function makeRequest(overrides: Partial<ViewSnapshotRequest<string>> = {}): ViewSnapshotRequest<string> {
  return {
    camera: { lon: 13, lat: 23, zoom: 18, bearing: 0 },
    width: 200,
    height: 100,
    background: { kind: 'none', opacity: 1, locale: 'en' } as unknown as ViewSnapshotRequest<string>['background'],
    scene: { origin: { lon: 13, lat: 23 }, build: () => 'snap' },
    timeoutMs: 2_000,
    ...overrides,
  }
}

describe('view-snapshot-map sparse tiles and lidar rasters', () => {
  it('ignores 404/204 tile errors and syncs lidar rasters before scene layer', async () => {
    const fakeMap = makeFakeMap()
    const syncCalls: Array<{ layers: readonly unknown[]; beforeId: string | undefined }> = []
    const disposeRaster = vi.fn()

    const owner = createViewSnapshotMap<string>({
      readSatelliteConfig: () => ({ apiKey: '', mapType: 'satellite' }) as never,
      loadMapLibre: async () => ({
        Map: function MockMap() {
          queueMicrotask(() => fakeMap.fire('load'))
          return fakeMap
        } as never,
        addProtocol: vi.fn(),
      }),
      mountBackground: () => ({
        update: vi.fn(),
        retry: vi.fn(),
        isApplied: () => true,
        attribution: () => [],
        claimMapError: () => false,
        setAttributionCompact: vi.fn(),
        dispose: vi.fn(),
      }),
      createSceneLayer: () => ({
        layer: { id: VIEW_SNAPSHOT_SCENE_LAYER_ID, type: 'custom', render: vi.fn() },
        initialize: () => Promise.resolve(),
        setSnapshot: vi.fn(),
        presentFor: () => Promise.resolve(),
        hasPresented: () => true,
        dispose: () => Promise.resolve(),
      }) as unknown as SceneHostLayer<string, never>,
      createRasterDisplay: () => ({
        sync: (layers, beforeId) => { syncCalls.push({ layers, beforeId }) },
        dispose: disposeRaster,
      }),
      readFrame: () => ({
        width: 200,
        height: 100,
        encode: async () => new Blob(['ok'], { type: 'image/png' }),
      }),
    })

    const lidarLayer = { id: 'lidar-1', name: 'Elevation' }
    const pending = owner.capture(makeRequest({ lidar: [lidarLayer] }))
    await vi.waitFor(() => expect(syncCalls.length).toBe(1))
    fakeMap.fire('error', { error: { status: 404 } })
    fakeMap.fire('error', { error: { status: 204 } })
    fakeMap.fire('idle')
    const result = await pending

    expect(result.missingTiles).toBe(false)
    expect(syncCalls[0]).toEqual({ layers: [lidarLayer], beforeId: VIEW_SNAPSHOT_SCENE_LAYER_ID })

    await owner.dispose()
    expect(disposeRaster).toHaveBeenCalledTimes(1)
  })
})
