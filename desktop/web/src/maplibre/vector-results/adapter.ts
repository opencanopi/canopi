/**
 * MapLibre Vector-Results Renderer (`v2.2.0` Stream A1-map).
 *
 * One owner per live map (Workspace on Desktop & Web, plus Saved View / PDF
 * snapshots) for the GeoJSON sources and layers of visible derived vector
 * items: Contours, Streams, and Catchments.
 *
 * `queryFeatureAt(point)` inspects rendered vector features for Site data
 * pointer/pin readouts. `dispose()` removes every owned layer and source so
 * WebKit never leaks WebGL/MapLibre resources.
 */
import type { VectorFeature } from '../../generated/contracts'

const VECTOR_RESULTS_SOURCE_PREFIX = 'canopi-vector-'

interface VectorGeoJsonCollection {
  readonly type: 'FeatureCollection'
  readonly features: readonly unknown[]
}

export interface VectorDisplayLayer {
  /** Stable layer identity; changes when the underlying asset generation changes. */
  readonly id: string
  /** Library item id, returned by `queryFeatureAt`. */
  readonly itemId: string
  /** Feature kind: Contours, Streams, or Catchments. */
  readonly feature: VectorFeature
  /** GeoJSON FeatureCollection or URL to pass to MapLibre's geojson source. */
  readonly data: VectorGeoJsonCollection | string
  /** Layer opacity in `0..1`. */
  readonly opacity: number
  /** Whether this item is currently hovered or selected (highlights catchment outline in ochre). */
  readonly highlighted?: boolean
}

export interface VectorDisplayOptions {
  /** Called whenever the adapter adds, replaces, or removes MapLibre layers. */
  readonly onLayersChanged?: () => void
}

export interface VectorFeatureHit {
  readonly itemId: string
  readonly feature: VectorFeature
  readonly elevationM?: number
  readonly order?: number
  readonly outlet?: string
  readonly areaM2?: number
}

export interface VectorResultsDisplay {
  sync(
    layers: readonly VectorDisplayLayer[],
    beforeId?: string,
    options?: { readonly darkBackdrop?: boolean },
  ): void
  layerIds(): readonly string[]
  queryFeatureAt(point: readonly [number, number]): VectorFeatureHit | null
  dispose(): void
}

type VectorDisplayMap = {
  getSource(id: string): unknown
  addSource(id: string, source: never): unknown
  removeSource(id: string): unknown
  getLayer(id: string): unknown
  addLayer(layer: never, beforeId?: string): unknown
  removeLayer(id: string): unknown
  queryRenderedFeatures?(
    point: readonly [number, number],
    options?: { readonly layers?: readonly string[] },
  ): ReadonlyArray<{ readonly layer?: { readonly id?: string }; readonly properties?: Record<string, unknown> }>
}

interface OwnedVectorEntry {
  readonly spec: VectorDisplayLayer
  readonly sourceId: string
  readonly layerIds: readonly string[]
  readonly darkBackdrop: boolean
}

const FEATURE_Z_ORDER: Readonly<Record<VectorFeature, number>> = {
  Contours: 0,
  Streams: 1,
  Catchments: 2,
}

const OCHRE_HIGHLIGHT = '#9C5A16'
const STREAM_BLUE_LIGHT = '#1d6fa5'
const STREAM_BLUE_DARK = '#60b4e8'
const CATCHMENT_BLUE_FILL = '#2580c2'
const CATCHMENT_BLUE_STROKE_LIGHT = '#175a8a'
const CATCHMENT_BLUE_STROKE_DARK = '#7cc4f0'
const CONTOUR_INK_LIGHT = '#4a3f35'
const CONTOUR_INK_DARK = '#f3ece0'
const HALO_LIGHT = '#fbf8f2'
const HALO_DARK = '#1f1b17'

type LayerSpec = Record<string, unknown> & { readonly id: string }

function buildContourLayers(sourceId: string, opacity: number, darkBackdrop: boolean): LayerSpec[] {
  const lineColor = darkBackdrop ? CONTOUR_INK_DARK : CONTOUR_INK_LIGHT
  const textHalo = darkBackdrop ? HALO_DARK : HALO_LIGHT
  const isIndex = ['==', ['%', ['round', ['coalesce', ['get', 'elevation_m'], 0]], 5], 0]
  return [
    {
      id: `${sourceId}-minor`,
      type: 'line',
      source: sourceId,
      filter: ['!', isIndex],
      paint: { 'line-color': lineColor, 'line-width': 1, 'line-opacity': opacity * 0.65 },
    },
    {
      id: `${sourceId}-index`,
      type: 'line',
      source: sourceId,
      filter: isIndex,
      paint: { 'line-color': lineColor, 'line-width': 1.85, 'line-opacity': opacity * 0.92 },
    },
    {
      id: `${sourceId}-labels`,
      type: 'symbol',
      source: sourceId,
      filter: isIndex,
      layout: {
        'symbol-placement': 'line',
        'text-field': ['concat', ['to-string', ['round', ['coalesce', ['get', 'elevation_m'], 0]]], ' m'],
        'text-size': 11,
        'text-max-angle': 30,
        'symbol-spacing': 260,
      },
      paint: { 'text-color': lineColor, 'text-halo-color': textHalo, 'text-halo-width': 1.5, 'text-opacity': opacity },
    },
  ]
}

function buildStreamLayers(sourceId: string, opacity: number, darkBackdrop: boolean): LayerSpec[] {
  return [
    {
      id: `${sourceId}-streams`,
      type: 'line',
      source: sourceId,
      layout: { 'line-cap': 'round', 'line-join': 'round' },
      paint: {
        'line-color': darkBackdrop ? STREAM_BLUE_DARK : STREAM_BLUE_LIGHT,
        'line-width': ['interpolate', ['linear'], ['coalesce', ['get', 'order'], 1], 1, 1.25, 2, 2.2, 3, 3.4, 4, 4.8],
        'line-opacity': [
          '*', opacity,
          ['interpolate', ['linear'], ['coalesce', ['get', 'order'], 1], 1, 0.55, 2, 0.72, 3, 0.88, 4, 1],
        ],
      },
    },
  ]
}

function buildCatchmentLayers(
  sourceId: string,
  opacity: number,
  highlighted: boolean,
  darkBackdrop: boolean,
): LayerSpec[] {
  const strokeColor = highlighted
    ? OCHRE_HIGHLIGHT
    : (darkBackdrop ? CATCHMENT_BLUE_STROKE_DARK : CATCHMENT_BLUE_STROKE_LIGHT)
  const textInk = darkBackdrop ? CONTOUR_INK_DARK : CONTOUR_INK_LIGHT
  const textHalo = darkBackdrop ? HALO_DARK : HALO_LIGHT
  return [
    {
      id: `${sourceId}-fill`,
      type: 'fill',
      source: sourceId,
      paint: { 'fill-color': CATCHMENT_BLUE_FILL, 'fill-opacity': opacity * (highlighted ? 0.28 : 0.16) },
    },
    {
      id: `${sourceId}-outline`,
      type: 'line',
      source: sourceId,
      paint: { 'line-color': strokeColor, 'line-width': highlighted ? 2.5 : 1.75, 'line-dasharray': [4, 2], 'line-opacity': opacity * 0.95 },
    },
    {
      id: `${sourceId}-label`,
      type: 'symbol',
      source: sourceId,
      layout: {
        'text-field': [
          'case',
          ['>=', ['coalesce', ['get', 'area_m2'], 0], 10000],
          ['concat', ['to-string', ['/', ['round', ['/', ['coalesce', ['get', 'area_m2'], 0], 1000]], 10]], ' ha'],
          ['concat', ['to-string', ['round', ['coalesce', ['get', 'area_m2'], 0]]], ' m²'],
        ],
        'text-size': 12,
      },
      paint: { 'text-color': textInk, 'text-halo-color': textHalo, 'text-halo-width': 1.75, 'text-opacity': opacity },
    },
  ]
}

function buildLayerSpecs(spec: VectorDisplayLayer, sourceId: string, darkBackdrop: boolean): LayerSpec[] {
  const opacity = Math.max(0, Math.min(1, spec.opacity))
  if (spec.feature === 'Contours') return buildContourLayers(sourceId, opacity, darkBackdrop)
  if (spec.feature === 'Streams') return buildStreamLayers(sourceId, opacity, darkBackdrop)
  return buildCatchmentLayers(sourceId, opacity, Boolean(spec.highlighted), darkBackdrop)
}

function sameVectorSpec(left: VectorDisplayLayer, right: VectorDisplayLayer): boolean {
  return left.id === right.id
    && left.itemId === right.itemId
    && left.feature === right.feature
    && left.data === right.data
    && left.opacity === right.opacity
    && Boolean(left.highlighted) === Boolean(right.highlighted)
}

function extractFeatureHit(
  entry: OwnedVectorEntry,
  props: Record<string, unknown>,
): VectorFeatureHit {
  const elevationM = typeof props.elevation_m === 'number' ? props.elevation_m : undefined
  const order = typeof props.order === 'number' ? props.order : undefined
  const outlet = typeof props.outlet === 'string'
    ? props.outlet
    : (typeof props.outlet === 'number' ? String(props.outlet) : undefined)
  const areaM2 = typeof props.area_m2 === 'number' ? props.area_m2 : undefined
  return {
    itemId: entry.spec.itemId,
    feature: entry.spec.feature,
    ...(elevationM !== undefined ? { elevationM } : {}),
    ...(order !== undefined ? { order } : {}),
    ...(outlet !== undefined ? { outlet } : {}),
    ...(areaM2 !== undefined ? { areaM2 } : {}),
  }
}

export function createVectorResultsDisplay(
  map: VectorDisplayMap,
  options: VectorDisplayOptions = {},
): VectorResultsDisplay {
  const owned = new Map<string, OwnedVectorEntry>()
  let disposed = false

  function removeEntry(entry: OwnedVectorEntry): void {
    for (const layerId of entry.layerIds) {
      if (map.getLayer(layerId)) map.removeLayer(layerId)
    }
    if (map.getSource(entry.sourceId)) map.removeSource(entry.sourceId)
  }

  function addEntry(spec: VectorDisplayLayer, beforeId: string | undefined, darkBackdrop: boolean): OwnedVectorEntry {
    const sourceId = `${VECTOR_RESULTS_SOURCE_PREFIX}${spec.id}`
    if (!map.getSource(sourceId)) {
      map.addSource(sourceId, { type: 'geojson', data: spec.data } as never)
    }
    const layerSpecs = buildLayerSpecs(spec, sourceId, darkBackdrop)
    const layerIds: string[] = []
    for (const layerSpec of layerSpecs) {
      map.addLayer(layerSpec as never, beforeId)
      layerIds.push(layerSpec.id)
    }
    return { spec, sourceId, layerIds, darkBackdrop }
  }

  return {
    sync(layers, beforeId, syncOptions) {
      if (disposed) return
      const darkBackdrop = Boolean(syncOptions?.darkBackdrop)
      const ordered = [...layers].sort((a, b) => FEATURE_Z_ORDER[a.feature] - FEATURE_Z_ORDER[b.feature])
      const nextIds = new Set(ordered.map((layer) => layer.id))
      let changed = false

      for (const [id, entry] of [...owned.entries()]) {
        if (!nextIds.has(id)) {
          removeEntry(entry)
          owned.delete(id)
          changed = true
        }
      }

      for (let i = 0; i < ordered.length; i += 1) {
        const spec = ordered[i]!
        const existing = owned.get(spec.id)
        if (existing && existing.darkBackdrop === darkBackdrop && sameVectorSpec(existing.spec, spec)) {
          continue
        }
        if (existing) {
          removeEntry(existing)
          owned.delete(spec.id)
        }
        let insertBefore = beforeId
        for (let j = i + 1; j < ordered.length; j += 1) {
          const nextOwned = owned.get(ordered[j]!.id)
          if (nextOwned && nextOwned.layerIds.length > 0) {
            insertBefore = nextOwned.layerIds[0]
            break
          }
        }
        owned.set(spec.id, addEntry(spec, insertBefore, darkBackdrop))
        changed = true
      }

      if (changed) options.onLayersChanged?.()
    },

    layerIds() {
      const ids: string[] = []
      const entries = [...owned.values()].sort((a, b) => FEATURE_Z_ORDER[a.spec.feature] - FEATURE_Z_ORDER[b.spec.feature])
      for (const entry of entries) ids.push(...entry.layerIds)
      return ids
    },

    queryFeatureAt(point) {
      if (disposed || owned.size === 0 || typeof map.queryRenderedFeatures !== 'function') return null
      const layerToEntry = new Map<string, OwnedVectorEntry>()
      const queryLayers: string[] = []
      for (const entry of owned.values()) {
        for (const layerId of entry.layerIds) {
          if (map.getLayer(layerId)) {
            queryLayers.push(layerId)
            layerToEntry.set(layerId, entry)
          }
        }
      }
      if (queryLayers.length === 0) return null
      const features = map.queryRenderedFeatures(point, { layers: queryLayers })
      for (const rendered of features) {
        const layerId = rendered.layer?.id
        const entry = layerId ? layerToEntry.get(layerId) : undefined
        if (entry) return extractFeatureHit(entry, rendered.properties ?? {})
      }
      return null
    },

    dispose() {
      if (disposed) return
      disposed = true
      for (const entry of owned.values()) removeEntry(entry)
      owned.clear()
    },
  }
}

/** Syncs optional vector results onto a snapshot map without adding complexity to `view-snapshot-map.ts`. */
export function syncSnapshotVectorResults(
  current: { readonly map: VectorDisplayMap; vectors: VectorResultsDisplay | null },
  request: { readonly lidarVectors?: readonly VectorDisplayLayer[]; readonly terrain?: { readonly isDark: boolean } },
  beforeId: string,
): void {
  const layers = request.lidarVectors
  if (layers && layers.length > 0) {
    current.vectors ??= createVectorResultsDisplay(current.map)
    current.vectors.sync(layers, beforeId, { darkBackdrop: request.terrain?.isDark ?? false })
  } else if (current.vectors) {
    current.vectors.sync([], beforeId)
  }
}
