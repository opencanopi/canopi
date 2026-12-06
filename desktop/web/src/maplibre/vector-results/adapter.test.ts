import { describe, expect, it, vi } from 'vitest'
import {
  createVectorResultsDisplay,
  type VectorDisplayLayer,
} from './adapter'

const VECTOR_RESULTS_SOURCE_PREFIX = 'canopi-vector-'

function makeFakeMap() {
  const sources = new Map<string, unknown>()
  const layers = new Map<string, Record<string, unknown>>()
  const layerOrder: string[] = []
  let renderedFeatures: Array<{ layer?: { id: string }; properties?: Record<string, unknown> }> = []

  const map = {
    getSource: vi.fn((id: string) => sources.get(id)),
    addSource: vi.fn((id: string, spec: unknown) => {
      sources.set(id, spec)
    }),
    removeSource: vi.fn((id: string) => {
      sources.delete(id)
    }),
    getLayer: vi.fn((id: string) => layers.get(id)),
    addLayer: vi.fn((spec: Record<string, unknown> & { id: string }, beforeId?: string) => {
      layers.set(spec.id, spec)
      const insertIdx = beforeId ? layerOrder.indexOf(beforeId) : -1
      if (insertIdx >= 0) layerOrder.splice(insertIdx, 0, spec.id)
      else layerOrder.push(spec.id)
    }),
    removeLayer: vi.fn((id: string) => {
      layers.delete(id)
      const idx = layerOrder.indexOf(id)
      if (idx >= 0) layerOrder.splice(idx, 1)
    }),
    setPaintProperty: vi.fn(),
    queryRenderedFeatures: vi.fn(() => renderedFeatures),
  }
  return {
    map,
    sources,
    layers,
    layerOrder,
    setRenderedFeatures(next: typeof renderedFeatures) {
      renderedFeatures = next
    },
  }
}

const EMPTY_FC = { type: 'FeatureCollection' as const, features: [] }

describe('createVectorResultsDisplay', () => {
  it('renders contours, streams, and catchments in semantic z-order (contours < streams < catchments)', () => {
    const fake = makeFakeMap()
    const onLayersChanged = vi.fn()
    const display = createVectorResultsDisplay(fake.map, { onLayersChanged })

    const layers: VectorDisplayLayer[] = [
      { id: 'cat-1', itemId: 'item-cat', feature: 'Catchments', data: EMPTY_FC, opacity: 0.9 },
      { id: 'str-1', itemId: 'item-str', feature: 'Streams', data: EMPTY_FC, opacity: 0.85 },
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 0.8 },
    ]
    display.sync(layers, 'scene-layer', { darkBackdrop: false })

    expect(onLayersChanged).toHaveBeenCalledOnce()
    const ids = display.layerIds()
    // Contours (minor, index, labels) -> Streams -> Catchments (fill, outline, label)
    expect(ids).toEqual([
      `${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-minor`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-index`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-labels`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}str-1-streams`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-fill`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-outline`,
      `${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-label`,
    ])

    // Streams scale width & opacity by Strahler order.
    const streamLayer = fake.layers.get(`${VECTOR_RESULTS_SOURCE_PREFIX}str-1-streams`)!
    expect(JSON.stringify(streamLayer.paint)).toContain('"order"')

    // Updating a lower-Z layer (Contours) keeps it strictly below Catchments in MapLibre layer order.
    display.sync([
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 0.5 },
      { id: 'cat-1', itemId: 'item-cat', feature: 'Catchments', data: EMPTY_FC, opacity: 0.9 },
    ], 'scene-layer', { darkBackdrop: false })
    expect(fake.layerOrder.indexOf(`${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-labels`))
      .toBeLessThan(fake.layerOrder.indexOf(`${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-fill`))

    // Catchments use ochre highlight when highlighted is toggled on.
    display.sync([
      { id: 'cat-1', itemId: 'item-cat', feature: 'Catchments', data: EMPTY_FC, opacity: 0.9, highlighted: true },
    ], 'scene-layer', { darkBackdrop: true })
    const outline = fake.layers.get(`${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-outline`)!
    expect((outline.paint as Record<string, unknown>)['line-color']).toBe('#9C5A16')
    // Removed contours and streams cleanly.
    expect(fake.sources.has(`${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1`)).toBe(false)
    expect(fake.sources.has(`${VECTOR_RESULTS_SOURCE_PREFIX}str-1`)).toBe(false)
  })

  it('queries rendered vector features and formats plain-language readouts', () => {
    const fake = makeFakeMap()
    const display = createVectorResultsDisplay(fake.map)
    display.sync([
      { id: 'str-1', itemId: 'item-str', feature: 'Streams', data: EMPTY_FC, opacity: 1 },
      { id: 'cat-1', itemId: 'item-cat', feature: 'Catchments', data: EMPTY_FC, opacity: 1 },
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 1 },
    ])

    fake.setRenderedFeatures([
      { layer: { id: `${VECTOR_RESULTS_SOURCE_PREFIX}str-1-streams` }, properties: { order: 3 } },
    ])
    const streamHit = display.queryFeatureAt([10, 20])
    expect(streamHit).toEqual({ itemId: 'item-str', feature: 'Streams', order: 3 })

    fake.setRenderedFeatures([
      { layer: { id: `${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-fill` }, properties: { outlet: 'outlet-1', area_m2: 24_000 } },
    ])
    const catchmentHit = display.queryFeatureAt([10, 20])
    expect(catchmentHit).toEqual({ itemId: 'item-cat', feature: 'Catchments', outlet: 'outlet-1', areaM2: 24_000 })

    fake.setRenderedFeatures([
      { layer: { id: `${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-index` }, properties: { elevation_m: 132 } },
    ])
    const contourHit = display.queryFeatureAt([10, 20])
    expect(contourHit).toEqual({ itemId: 'item-cnt', feature: 'Contours', elevationM: 132 })
  })

  it('tears down all owned layers and sources on dispose with zero leaks', () => {
    const fake = makeFakeMap()
    const display = createVectorResultsDisplay(fake.map)
    display.sync([
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 1 },
    ])
    expect(fake.sources.size).toBe(1)
    expect(fake.layers.size).toBe(3)

    display.dispose()
    expect(fake.sources.size).toBe(0)
    expect(fake.layers.size).toBe(0)
    expect(display.layerIds()).toEqual([])
    expect(display.queryFeatureAt([0, 0])).toBeNull()

    // Post-dispose sync is a safe no-op, and repeated dispose is idempotent.
    display.sync([{ id: 'cnt-2', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 1 }])
    display.dispose()
    expect(fake.sources.size).toBe(0)
  })

  it('covers dark-backdrop palettes, unchanged syncs, numeric outlets, and empty/missing query hits', () => {
    const fake = makeFakeMap()
    const onLayersChanged = vi.fn()
    const display = createVectorResultsDisplay(fake.map, { onLayersChanged })

    const layers: VectorDisplayLayer[] = [
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 0.8 },
      { id: 'str-1', itemId: 'item-str', feature: 'Streams', data: EMPTY_FC, opacity: 0.9 },
      { id: 'cat-1', itemId: 'item-cat', feature: 'Catchments', data: EMPTY_FC, opacity: 0.7 },
    ]
    display.sync(layers, undefined, { darkBackdrop: true })
    expect(onLayersChanged).toHaveBeenCalledTimes(1)
    expect((fake.layers.get(`${VECTOR_RESULTS_SOURCE_PREFIX}cnt-1-minor`)!.paint as Record<string, unknown>)['line-color']).toBe('#f3ece0')
    expect((fake.layers.get(`${VECTOR_RESULTS_SOURCE_PREFIX}str-1-streams`)!.paint as Record<string, unknown>)['line-color']).toBe('#60b4e8')
    expect((fake.layers.get(`${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-outline`)!.paint as Record<string, unknown>)['line-color']).toBe('#7cc4f0')

    // Re-syncing identical specs is a no-op and does not notify onLayersChanged.
    display.sync(layers, undefined, { darkBackdrop: true })
    expect(onLayersChanged).toHaveBeenCalledTimes(1)

    // Numeric outlet coerces to string; unknown/empty hits return null.
    fake.setRenderedFeatures([
      { layer: { id: 'unrelated-layer' }, properties: {} },
      { layer: { id: `${VECTOR_RESULTS_SOURCE_PREFIX}cat-1-outline` }, properties: { outlet: 7 } },
    ])
    expect(display.queryFeatureAt([5, 5])).toEqual({ itemId: 'item-cat', feature: 'Catchments', outlet: '7' })

    fake.setRenderedFeatures([{ properties: {} }])
    expect(display.queryFeatureAt([5, 5])).toBeNull()

    // Map without queryRenderedFeatures safely returns null.
    const { queryRenderedFeatures: _ignored, ...headlessMap } = fake.map
    const headlessDisplay = createVectorResultsDisplay(headlessMap)
    headlessDisplay.sync([
      { id: 'cnt-1', itemId: 'item-cnt', feature: 'Contours', data: EMPTY_FC, opacity: 0.8 },
    ])
    expect(headlessDisplay.queryFeatureAt([0, 0])).toBeNull()
  })
})
