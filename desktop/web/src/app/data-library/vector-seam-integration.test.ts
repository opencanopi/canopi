// @vitest-environment jsdom

import { h, render } from 'preact'
import { describe, expect, it, vi } from 'vitest'
import { ANALYSIS_REGISTRY } from '../../generated/analysis-registry'
import type { LidarDisplayDescriptor } from '../../platform/library'
import { createBrowserDataLibraryPort } from '../../editions/web/data-library'
import { encodeSimpleGeoTiff } from '../../editions/web/library-geotiff'
import { buildAnalysisRequest, initialForm, validateForm } from '../analyses/model'
import { RasterDisplayControls } from '../../components/panels/lidar/RasterDisplayControls'
import { lidarDisplayLayers, lidarVectorDisplayLayers } from './display'
import { legendGradient } from './display-legend'
import { itemTypeStyle } from './item-types'
import { isReadableSiteDataItem, type LidarPresentationItem } from './library-store'

function vectorItem(feature: 'Contours' | 'Streams' | 'Catchments'): LidarPresentationItem {
  return {
    id: `vec-${feature.toLowerCase()}`,
    kind: 'Derived',
    name: feature,
    availability: 'present',
    itemType: { kind: 'Vector', feature },
    units: '',
    state: 'Ready',
    shown: true,
    visible: true,
    opacity: 0.85,
    order: 0,
    parentId: 'dem-1',
    inputId: 'dem-1',
    depth: 1,
    definitionId: 'def-1',
    analysisId: 'hydrology.water-flow',
    outputKey: feature.toLowerCase(),
    generationId: 'gen-1',
    bounds: [2.3, 48.8, 2.4, 48.9],
    displayRange: null,
    ramp: null,
    reversed: false,
    range: null,
    freshness: { state: 'Current' },
    run: null,
  }
}

describe('v2.2.0 vector seam integration', () => {
  it('never crashes legendGradient, itemTypeStyle, or RasterDisplayControls for Vector items and excludes them from raster sampling', () => {
    for (const feature of ['Contours', 'Streams', 'Catchments'] as const) {
      const item = vectorItem(feature)
      const style = itemTypeStyle(item.itemType!, {
        units: '',
        displayRange: null,
        ramp: null,
        reversed: false,
        range: null,
      })
      expect(style.ramp).toBe(feature === 'Contours' ? 'Gray' : 'Blues')
      expect(() => legendGradient(style.ramp, false)).not.toThrow()
      expect(isReadableSiteDataItem(item)).toBe(false)
    }

    const host = document.createElement('div')
    document.body.appendChild(host)
    try {
      expect(() => render(h(RasterDisplayControls, { item: vectorItem('Streams') }), host)).not.toThrow()
      expect(host.textContent).toContain('Opacity')
      expect(host.textContent).not.toContain('Colors')
    } finally {
      render(null, host)
      host.remove()
    }
  })

  it('projects visible Vector items into lidarVectorDisplayLayers and excludes them from lidarDisplayLayers', () => {
    const item = vectorItem('Streams')
    const descriptor: LidarDisplayDescriptor = {
      kind: 'Derived',
      entity_id: 'vec-streams',
      profile: 'default',
      relief: false,
      state: 'Ready',
      generation_id: 'gen-1',
      assets: [{ path: 'display-vector/abc.geojson', bounds: [2.3, 48.8, 2.4, 48.9] }],
      prepared_assets: 1,
      total_assets: 1,
      message: null,
    }
    const descriptors = new Map<string, LidarDisplayDescriptor>([
      ['Derived/vec-streams/gen-1', descriptor],
    ])

    expect(lidarDisplayLayers([item], descriptors, null, (p) => `asset://${p}`)).toEqual([])
    expect(lidarVectorDisplayLayers([item], descriptors, null, (p) => `asset://${p}`)).toEqual([{
      id: 'vec-streams-gen-1',
      itemId: 'vec-streams',
      feature: 'Streams',
      data: 'asset://display-vector/abc.geojson',
      opacity: 0.85,
    }])
  })

  it('validates and serializes hydrology.catchment points parameter', () => {
    const entry = ANALYSIS_REGISTRY.find((candidate) => candidate.id === 'hydrology.catchment')!
    const form = initialForm(entry, 'DEM', 'Catchments', 'en', 'metric')
    expect(validateForm(entry, form, 'en', 'metric').params.outlets).toEqual({ code: 'required' })

    const withOutlets = { ...form, values: { ...form.values, outlets: '[[2.35,48.85]]' } }
    expect(validateForm(entry, withOutlets, 'en', 'metric').params).toEqual({})
    const req = buildAnalysisRequest(entry, { id: 'dem-1' }, withOutlets, 'en', 'metric')
    expect(req?.parameters.find((p) => p.key === 'outlets')).toEqual({
      key: 'outlets',
      value: { Choice: '[[2.35,48.85]]' },
    })
  })

  it('dispatches Web createAnalysis for contours, water-flow, and catchment with exact EPSG:3857 WASM ABI options', async () => {
    const calls: Array<{
      readonly op: string
      readonly optionsLen: number
      readonly epsg: number
      readonly outletsLen: number
      readonly firstOutletX?: number
    }> = []
    const library = createBrowserDataLibraryPort({
      createTerrainWorker: () => {
        const listeners = new Set<(event: MessageEvent) => void>()
        return {
          postMessage(msg: { readonly id: number; readonly op: string; readonly options?: Float64Array; readonly outletsXy?: Float64Array }) {
            calls.push({
              op: msg.op,
              optionsLen: msg.options?.length ?? 0,
              epsg: msg.options?.[5] ?? 0,
              outletsLen: msg.outletsXy?.length ?? 0,
              ...(msg.outletsXy && msg.outletsXy.length > 0 ? { firstOutletX: Math.round(msg.outletsXy[0]!) } : {}),
            })
            const response = { id: msg.id, ok: true, geojson: '{"type":"FeatureCollection","features":[]}' }
            for (const fn of listeners) fn({ data: response } as MessageEvent)
          },
          addEventListener(_type: string, fn: (event: MessageEvent | ErrorEvent) => void) {
            listeners.add(fn as (event: MessageEvent) => void)
          },
          removeEventListener(_type: string, fn: (event: MessageEvent | ErrorEvent) => void) {
            listeners.delete(fn as (event: MessageEvent) => void)
          },
          terminate: vi.fn(),
        }
      },
    })

    const tiffBytes = encodeSimpleGeoTiff(new Float32Array([10, 12, 14, 16]), 2, 2, [2.3, 48.8, 2.301, 48.801])
    const imported = await library.admitImportBytes('Test DEM', tiffBytes, 'GroundElevation')

    await library.createAnalysis({
      analysis_id: 'terrain.contours',
      name: 'Contours',
      inputs: [{ key: 'dem', item_id: imported.itemId }],
      parameters: [{ key: 'interval', value: { Number: 2 } }],
      outputs: [],
    })
    await library.createAnalysis({
      analysis_id: 'hydrology.water-flow',
      name: 'Water flow',
      inputs: [{ key: 'dem', item_id: imported.itemId }],
      parameters: [{ key: 'depressions', value: { Choice: 'fill' } }],
      outputs: [],
    })
    await library.createAnalysis({
      analysis_id: 'hydrology.catchment',
      name: 'Catchments',
      inputs: [{ key: 'dem', item_id: imported.itemId }],
      parameters: [{ key: 'outlets', value: { Choice: '[[2.35,48.85]]' } }],
      outputs: [],
    })

    expect(calls).toEqual([
      { op: 'contours', optionsLen: 11, epsg: 3857, outletsLen: 0 },
      { op: 'water_flow', optionsLen: 10, epsg: 3857, outletsLen: 0 },
      { op: 'catchments', optionsLen: 10, epsg: 3857, outletsLen: 2, firstOutletX: 261601 },
    ])
  })
})
