// editions/web/library-geotiff.ts: Real GeoTIFF decoding, WGS84 bounds/grid sampling, and minimal
// GeoTIFF encoding for derived Web terrain analyses (2.1.3 N5e-2, 2.1-Q122).

import { fromArrayBuffer } from 'geotiff'
import * as geokeysToProj4 from 'geotiff-geokeys-to-proj4'
import proj4 from 'proj4'

export interface DecodedRasterGrid {
  readonly width: number
  readonly height: number
  readonly bounds: [number, number, number, number]
  readonly resolutionM: number
  readonly cellXMetres: number
  readonly cellYMetres: number
  readonly nodata: number | null
  readonly values: Float32Array
  readonly valueRange: [number, number] | null
  readonly displayRange: [number, number] | null
  readonly coverageCells: number
}

function computeStats(values: Float32Array, nodata: number | null): {
  readonly valueRange: [number, number] | null
  readonly displayRange: [number, number] | null
  readonly coverageCells: number
} {
  let min = Number.POSITIVE_INFINITY
  let max = Number.NEGATIVE_INFINITY
  let count = 0
  for (let i = 0; i < values.length; i++) {
    const v = values[i]!
    if (!Number.isFinite(v)) continue
    if (nodata !== null && v === nodata) continue
    if (v < min) min = v
    if (v > max) max = v
    count += 1
  }
  if (count === 0) return { valueRange: null, displayRange: null, coverageCells: 0 }
  return { valueRange: [min, max], displayRange: [min, max], coverageCells: count }
}

function toWgs84Bounds(
  rawBbox: readonly number[],
  geoKeys: Record<string, unknown> | null,
): { readonly bounds: [number, number, number, number]; readonly isProjected: boolean } {
  const [minX = 0, minY = 0, maxX = 0, maxY = 0] = rawBbox
  if (geoKeys) {
    try {
      const projObj = geokeysToProj4.toProj4(geoKeys)
      if (projObj.proj4 && !projObj.proj4.includes('+proj=longlat')) {
        const sw = proj4(projObj.proj4, 'EPSG:4326', [minX, minY])
        const ne = proj4(projObj.proj4, 'EPSG:4326', [maxX, maxY])
        return {
          bounds: [Math.min(sw[0]!, ne[0]!), Math.min(sw[1]!, ne[1]!), Math.max(sw[0]!, ne[0]!), Math.max(sw[1]!, ne[1]!)],
          isProjected: true,
        }
      }
    } catch {
      // Fall through to raw bbox when CRS metadata is already geographic or minimal.
    }
  }
  return { bounds: [minX, minY, maxX, maxY], isProjected: false }
}

/** Decodes a GeoTIFF buffer into a Float32 grid with WGS84 bounds and finite value stats. */
export async function decodeGeoTiffBytes(bytes: Uint8Array): Promise<DecodedRasterGrid> {
  const buf = new Uint8Array(bytes).buffer
  const tiff = await fromArrayBuffer(buf)
  const image = await tiff.getImage()
  const width = image.getWidth()
  const height = image.getHeight()
  const rawBbox = image.getBoundingBox()
  const geoKeys = image.getGeoKeys()
  const { bounds, isProjected } = toWgs84Bounds(rawBbox, geoKeys ?? null)
  const nodata = image.getGDALNoData()
  const rasters = await image.readRasters({ samples: [0] })
  const band = rasters[0] as ArrayLike<number>
  const values = new Float32Array(width * height)
  for (let i = 0; i < values.length; i++) {
    values[i] = Number(band[i])
  }
  const rawRes = image.getResolution()
  let cellXMetres = Math.abs(rawRes[0]!)
  let cellYMetres = Math.abs(rawRes[1]!)
  if (!isProjected) {
    const midLon = (bounds[0] + bounds[2]) / 2
    const midLat = (bounds[1] + bounds[3]) / 2
    const [x0, y0] = proj4('EPSG:4326', 'EPSG:3857', [midLon, midLat])
    const [x1] = proj4('EPSG:4326', 'EPSG:3857', [midLon + cellXMetres, midLat])
    const [, y1] = proj4('EPSG:4326', 'EPSG:3857', [midLon, midLat + cellYMetres])
    cellXMetres = Math.max(1e-3, Math.abs(x1 - x0))
    cellYMetres = Math.max(1e-3, Math.abs(y1 - y0))
  }
  const resolutionM = (cellXMetres + cellYMetres) / 2
  const stats = computeStats(values, nodata)
  return {
    width,
    height,
    bounds,
    resolutionM,
    cellXMetres,
    cellYMetres,
    nodata,
    values,
    ...stats,
  }
}

/** Samples a decoded raster grid at WGS84 (lon, lat); returns null outside bounds or on nodata. */
export function sampleGridPoint(grid: DecodedRasterGrid, lon: number, lat: number): number | null {
  const [west, south, east, north] = grid.bounds
  if (lon < west || lon > east || lat < south || lat > north) return null
  if (east <= west || north <= south || grid.width <= 0 || grid.height <= 0) return null
  const col = Math.min(grid.width - 1, Math.max(0, Math.floor(((lon - west) / (east - west)) * grid.width)))
  const row = Math.min(grid.height - 1, Math.max(0, Math.floor(((north - lat) / (north - south)) * grid.height)))
  const v = grid.values[row * grid.width + col]!
  if (!Number.isFinite(v)) return null
  if (grid.nodata !== null && v === grid.nodata) return null
  return v
}

/** Encodes a Float32 grid + WGS84 bounds into a minimal uncompressed 32-bit float GeoTIFF. */
export function encodeSimpleGeoTiff(
  values: Float32Array,
  width: number,
  height: number,
  bounds: readonly [number, number, number, number],
): Uint8Array {
  const [west, south, east, north] = bounds
  const scaleX = (east - west) / width
  const scaleY = (north - south) / height
  return encodeGeoTiffWithTiepoint(values, width, height, west, north, scaleX, scaleY)
}

function encodeGeoTiffWithTiepoint(
  values: Float32Array,
  width: number,
  height: number,
  west: number,
  north: number,
  scaleX: number,
  scaleY: number,
): Uint8Array {
  const numEntries = 12
  const ifdOffset = 8
  const ifdSize = 2 + numEntries * 12 + 4
  const scaleOffset = ifdOffset + ifdSize
  const tiepointOffset = scaleOffset + 24
  const dataOffset = tiepointOffset + 48
  const dataBytes = width * height * 4
  const out = new Uint8Array(dataOffset + dataBytes)
  const view = new DataView(out.buffer)

  out[0] = 0x49
  out[1] = 0x49
  view.setUint16(2, 42, true)
  view.setUint32(4, ifdOffset, true)

  let pos = ifdOffset
  view.setUint16(pos, numEntries, true)
  pos += 2
  const writeTag = (tag: number, type: number, count: number, value: number) => {
    view.setUint16(pos, tag, true)
    view.setUint16(pos + 2, type, true)
    view.setUint32(pos + 4, count, true)
    if (type === 3 && count === 1) {
      view.setUint16(pos + 8, value, true)
    } else {
      view.setUint32(pos + 8, value, true)
    }
    pos += 12
  }

  writeTag(256, 4, 1, width)
  writeTag(257, 4, 1, height)
  writeTag(258, 3, 1, 32)
  writeTag(259, 3, 1, 1)
  writeTag(262, 3, 1, 1)
  writeTag(273, 4, 1, dataOffset)
  writeTag(277, 3, 1, 1)
  writeTag(278, 4, 1, height)
  writeTag(279, 4, 1, dataBytes)
  writeTag(339, 3, 1, 3)
  writeTag(33550, 12, 3, scaleOffset)
  writeTag(33922, 12, 6, tiepointOffset)

  // ModelPixelScaleTag: [scaleX, scaleY, 0]
  view.setFloat64(scaleOffset, scaleX, true)
  view.setFloat64(scaleOffset + 8, scaleY, true)
  view.setFloat64(scaleOffset + 16, 0, true)

  // ModelTiepointTag: [0, 0, 0, west, north, 0]
  view.setFloat64(tiepointOffset + 24, west, true)
  view.setFloat64(tiepointOffset + 32, north, true)

  // Float32 pixel data
  for (let i = 0; i < values.length; i++) {
    view.setFloat32(dataOffset + i * 4, values[i]!, true)
  }
  return out
}
