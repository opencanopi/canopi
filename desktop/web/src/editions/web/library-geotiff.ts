// editions/web/library-geotiff.ts: Real GeoTIFF decoding, WGS84 bounds/grid sampling, and minimal
// GeoTIFF encoding for derived Web terrain analyses (2.1.3 N5e-2, 2.1-Q122).

import { fromArrayBuffer } from 'geotiff'
import * as geokeysToProj4 from 'geotiff-geokeys-to-proj4'
import proj4 from 'proj4'

export interface DecodedRasterGrid {
  readonly width: number
  readonly height: number
  readonly bounds: [number, number, number, number]
  readonly rawBounds?: [number, number, number, number]
  readonly proj4Def?: string | null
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
): { readonly bounds: [number, number, number, number]; readonly isProjected: boolean; readonly proj4Def: string | null } {
  const [minX = 0, minY = 0, maxX = 0, maxY = 0] = rawBbox
  if (geoKeys) {
    try {
      const projObj = geokeysToProj4.toProj4(geoKeys)
      if (projObj.proj4 && !projObj.proj4.includes('+proj=longlat')) {
        const corners = [
          proj4(projObj.proj4, 'EPSG:4326', [minX, minY]),
          proj4(projObj.proj4, 'EPSG:4326', [maxX, minY]),
          proj4(projObj.proj4, 'EPSG:4326', [minX, maxY]),
          proj4(projObj.proj4, 'EPSG:4326', [maxX, maxY]),
        ]
        const lons = corners.map((c) => c[0]!)
        const lats = corners.map((c) => c[1]!)
        return {
          bounds: [Math.min(...lons), Math.min(...lats), Math.max(...lons), Math.max(...lats)],
          isProjected: true,
          proj4Def: projObj.proj4,
        }
      }
    } catch {
      // Fall through to raw bbox when CRS metadata is already geographic or minimal.
    }
  }
  return { bounds: [minX, minY, maxX, maxY], isProjected: false, proj4Def: null }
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
  const { bounds, isProjected, proj4Def } = toWgs84Bounds(rawBbox, geoKeys ?? null)
  const nodata = image.getGDALNoData()
  const rasters = await image.readRasters({ samples: [0] })
  const band = rasters[0] as ArrayLike<number>
  const values = new Float32Array(width * height)
  for (let i = 0; i < values.length; i++) {
    const v = Number(band[i])
    values[i] = nodata !== null && v === nodata ? Number.NaN : v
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
  const stats = computeStats(values, null)
  return {
    width,
    height,
    bounds,
    rawBounds: [rawBbox[0] ?? 0, rawBbox[1] ?? 0, rawBbox[2] ?? 0, rawBbox[3] ?? 0],
    proj4Def,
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
  if (grid.width <= 0 || grid.height <= 0) return null
  let x = lon
  let y = lat
  let [west, south, east, north] = grid.bounds
  if (grid.proj4Def && grid.rawBounds) {
    try {
      const projected = proj4('EPSG:4326', grid.proj4Def, [lon, lat])
      x = projected[0]!
      y = projected[1]!
      ;[west, south, east, north] = grid.rawBounds
    } catch {
      // Fall back to geographic bounds if inverse projection fails.
    }
  }
  if (x < west || x > east || y < south || y > north) return null
  if (east <= west || north <= south) return null
  const col = Math.min(grid.width - 1, Math.max(0, Math.floor(((x - west) / (east - west)) * grid.width)))
  const row = Math.min(grid.height - 1, Math.max(0, Math.floor(((north - y) / (north - south)) * grid.height)))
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
  const tileW = Math.min(256, Math.max(16, Math.ceil(width / 16) * 16))
  const tileH = Math.min(256, Math.max(16, Math.ceil(height / 16) * 16))
  const tilesAcross = Math.max(1, Math.ceil(width / tileW))
  const tilesDown = Math.max(1, Math.ceil(height / tileH))
  const tileCount = tilesAcross * tilesDown
  const tileByteCount = tileW * tileH * 4
  const geoKeys = [1, 1, 0, 3, 1024, 0, 1, 2, 1025, 0, 1, 1, 2048, 0, 1, 4326]

  const numEntries = 15
  const ifdOffset = 8
  const ifdSize = 2 + numEntries * 12 + 4
  const scaleOffset = ifdOffset + ifdSize
  const tiepointOffset = scaleOffset + 24
  const geoKeysOffset = tiepointOffset + 48
  const tileOffsetsArrayOffset = geoKeysOffset + geoKeys.length * 2
  const tileByteCountsArrayOffset = tileOffsetsArrayOffset + (tileCount > 1 ? tileCount * 4 : 0)
  const dataOffset = tileByteCountsArrayOffset + (tileCount > 1 ? tileCount * 4 : 0)
  const totalBytes = dataOffset + tileCount * tileByteCount
  const out = new Uint8Array(totalBytes)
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
  writeTag(277, 3, 1, 1)
  writeTag(322, 4, 1, tileW)
  writeTag(323, 4, 1, tileH)
  writeTag(324, 4, tileCount, tileCount > 1 ? tileOffsetsArrayOffset : dataOffset)
  writeTag(325, 4, tileCount, tileCount > 1 ? tileByteCountsArrayOffset : tileByteCount)
  writeTag(339, 3, 1, 3)
  writeTag(33550, 12, 3, scaleOffset)
  writeTag(33922, 12, 6, tiepointOffset)
  writeTag(34735, 3, geoKeys.length, geoKeysOffset)
  // GDAL_NODATA (42113): "nan\0" inline in 4 bytes
  view.setUint16(pos, 42113, true)
  view.setUint16(pos + 2, 2, true)
  view.setUint32(pos + 4, 4, true)
  out[pos + 8] = 0x6e // 'n'
  out[pos + 9] = 0x61 // 'a'
  out[pos + 10] = 0x6e // 'n'
  out[pos + 11] = 0x00
  pos += 12

  // ModelPixelScaleTag: [scaleX, scaleY, 0]
  view.setFloat64(scaleOffset, scaleX, true)
  view.setFloat64(scaleOffset + 8, scaleY, true)
  view.setFloat64(scaleOffset + 16, 0, true)

  // ModelTiepointTag: [0, 0, 0, west, north, 0]
  view.setFloat64(tiepointOffset + 24, west, true)
  view.setFloat64(tiepointOffset + 32, north, true)

  // GeoKeyDirectoryTag: Geographic EPSG:4326, PixelIsArea
  for (let i = 0; i < geoKeys.length; i++) {
    view.setUint16(geoKeysOffset + i * 2, geoKeys[i]!, true)
  }

  for (let ty = 0; ty < tilesDown; ty++) {
    for (let tx = 0; tx < tilesAcross; tx++) {
      const tileIndex = ty * tilesAcross + tx
      const tileOffset = dataOffset + tileIndex * tileByteCount
      if (tileCount > 1) {
        view.setUint32(tileOffsetsArrayOffset + tileIndex * 4, tileOffset, true)
        view.setUint32(tileByteCountsArrayOffset + tileIndex * 4, tileByteCount, true)
      }
      for (let py = 0; py < tileH; py++) {
        const sy = ty * tileH + py
        for (let px = 0; px < tileW; px++) {
          const sx = tx * tileW + px
          const v = sx < width && sy < height ? values[sy * width + sx]! : Number.NaN
          view.setFloat32(tileOffset + (py * tileW + px) * 4, v, true)
        }
      }
    }
  }
  return out
}
