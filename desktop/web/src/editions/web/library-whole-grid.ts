import { WGS84_SEMI_MAJOR_AXIS_M } from '../../generated/canopi-design-format'
import type { AnalysisParamValue, AnalysisRequest, LibraryItemSummary } from '../../generated/contracts'
import type { DecodedRasterGrid } from './library-geotiff'
import type { createWasmTerrainWorkerBackend } from './library-wasm-backend'

const WEB_MAX_WHOLE_GRID_CELLS = 4_000_000
const MERCATOR_MAX_LAT_DEG = 85

function projectLonLatTo3857(lon: number, lat: number): readonly [number, number] {
  const clampedLat = Math.max(-MERCATOR_MAX_LAT_DEG, Math.min(MERCATOR_MAX_LAT_DEG, lat))
  const radLon = (lon * Math.PI) / 180
  const radLat = (clampedLat * Math.PI) / 180
  return [radLon * WGS84_SEMI_MAJOR_AXIS_M, Math.asinh(Math.tan(radLat)) * WGS84_SEMI_MAJOR_AXIS_M]
}

export function isWholeGridAnalysis(analysisId: string): boolean {
  return analysisId === 'terrain.contours'
    || analysisId === 'hydrology.water-flow'
    || analysisId === 'hydrology.catchment'
}

function readNum(params: readonly AnalysisParamValue[], key: string, fallback: number): number {
  const found = params.find((p) => p.key === key)?.value
  if (found && 'Number' in found && Number.isFinite(found.Number)) return found.Number
  if (found && 'Integer' in found && Number.isFinite(found.Integer)) return found.Integer
  return fallback
}

function readChoice(params: readonly AnalysisParamValue[], key: string, fallback: string): string {
  const found = params.find((p) => p.key === key)?.value
  return found && 'Choice' in found ? found.Choice : fallback
}

function readOutletsXy(params: readonly AnalysisParamValue[]): Float64Array {
  const raw = readChoice(params, 'outlets', '[]')
  try {
    const parsed: unknown = JSON.parse(raw)
    if (!Array.isArray(parsed)) return new Float64Array(0)
    const flat: number[] = []
    for (const pair of parsed) {
      if (Array.isArray(pair) && pair.length >= 2 && typeof pair[0] === 'number' && typeof pair[1] === 'number') {
        const [x, y] = projectLonLatTo3857(pair[0], pair[1])
        flat.push(x, y)
      }
    }
    return new Float64Array(flat)
  } catch {
    // Malformed outlets JSON yields no pour points.
    return new Float64Array(0)
  }
}

export async function runWebWholeGridAnalysis(args: {
  readonly request: AnalysisRequest
  readonly workerBackend: ReturnType<typeof createWasmTerrainWorkerBackend>
  readonly sourceGrid: DecodedRasterGrid
  readonly derivedId: string
  readonly definitionId: string
  readonly jobId: string
  readonly nowIso: string
  readonly resolveInput: (itemId: string) => { readonly name: string; readonly generationId: string }
}): Promise<{ readonly item: LibraryItemSummary; readonly vectorBytes: Uint8Array; readonly generationId: string }> {
  const { request, workerBackend, sourceGrid, derivedId, definitionId, jobId, nowIso, resolveInput } = args
  const [minLon, minLat, maxLon, maxLat] = sourceGrid.bounds
  const [minX, minY] = projectLonLatTo3857(minLon, minLat)
  const [maxX, maxY] = projectLonLatTo3857(maxLon, maxLat)
  const cellX = Math.max(0.01, (maxX - minX) / Math.max(1, sourceGrid.width))
  const cellY = Math.max(0.01, (maxY - minY) / Math.max(1, sourceGrid.height))
  const originX = minX + 0.5 * cellX
  const originY = maxY - 0.5 * cellY
  const baseMeta = [originX, originY, cellX, cellY, Number.NaN, 3857]
  const depressions = readChoice(request.parameters, 'depressions', 'breach') === 'fill' ? 1 : 0
  const maxBreachCells = Math.max(1, Math.round(readNum(request.parameters, 'max_breach_m', 50) / cellX))

  let geojson: string
  let feature: 'Contours' | 'Streams' | 'Catchments'
  if (request.analysis_id === 'terrain.contours') {
    const interval = readNum(request.parameters, 'interval', 1)
    const base = readNum(request.parameters, 'base', 0)
    const smooth = readNum(request.parameters, 'smooth', 9)
    const tolerance = readNum(request.parameters, 'tolerance', 10)
    // 11 elements: [origin_x, origin_y, cell_x, cell_y, nodata, crs_epsg, interval, base, smooth, tolerance, max_web_cells]
    const options = new Float64Array([...baseMeta, interval, base, smooth, tolerance, WEB_MAX_WHOLE_GRID_CELLS])
    geojson = await workerBackend.contoursWholeGrid(sourceGrid.values, sourceGrid.width, sourceGrid.height, options)
    feature = 'Contours'
  } else if (request.analysis_id === 'hydrology.water-flow') {
    const streamAreaM2 = readNum(request.parameters, 'stream_area_m2', 5000)
    // 10 elements: [origin_x, origin_y, cell_x, cell_y, nodata, crs_epsg, conditioning_mode, max_dist_cells, stream_area_m2, max_web_cells]
    const options = new Float64Array([...baseMeta, depressions, maxBreachCells, streamAreaM2, WEB_MAX_WHOLE_GRID_CELLS])
    geojson = await workerBackend.waterFlowWholeGrid(sourceGrid.values, sourceGrid.width, sourceGrid.height, options)
    feature = 'Streams'
  } else {
    const snapM = readNum(request.parameters, 'snap_m', 10)
    // 10 elements: [origin_x, origin_y, cell_x, cell_y, nodata, crs_epsg, conditioning_mode, max_dist_cells, snap_m, max_web_cells]
    const options = new Float64Array([...baseMeta, depressions, maxBreachCells, snapM, WEB_MAX_WHOLE_GRID_CELLS])
    const outletsXy = readOutletsXy(request.parameters)
    geojson = await workerBackend.catchmentsWholeGrid(sourceGrid.values, sourceGrid.width, sourceGrid.height, options, outletsXy)
    feature = 'Catchments'
  }

  const generationId = `${derivedId}-g1`
  const vectorBytes = new TextEncoder().encode(geojson)
  const item: LibraryItemSummary = {
    id: derivedId,
    name: request.name || request.analysis_id,
    role: 'Derived',
    item_type: { kind: 'Vector', feature },
    units: '',
    state: 'Ready',
    generation_id: generationId,
    bounds: sourceGrid.bounds,
    value_range: null,
    display_range: null,
    resolution_m: sourceGrid.resolutionM,
    coverage_cells: String(sourceGrid.coverageCells),
    import_job: null,
    provenance: {
      definition_id: definitionId,
      analysis_id: request.analysis_id,
      output_key: feature.toLowerCase(),
      recipe_version: 1,
      tool: null,
      parameters: request.parameters,
      job_id: jobId,
      created_at: nowIso,
      inputs: request.inputs.map((inp) => {
        const info = resolveInput(inp.item_id)
        return { key: inp.key, item_id: inp.item_id, item_name: info.name, generation_id: info.generationId }
      }),
    },
    freshness: { state: 'Current' },
    run: null,
    offers: [],
    dependents: 0,
    created_at: nowIso,
  }
  return { item, vectorBytes, generationId }
}
