// app/lidar/site-values.ts
//
// Owns the values Site data rows show (canopi-f47t.42, spec §1.10, §3.8; stream C builds them): while the panel is open,
// each shown, ready row's value under the pointer over the map, otherwise at the pin, sampled only through `sampler.ts`.
// Touch never hovers, so touch reads values through the pin. An eye toggle, a new generation or a list change re-samples
// at once. Rows are read in the order the panel draws them (front first, each result under its source, the outputs of one
// analysis together), so the first batch answers the rows the user sees first.

import { computed, effect, signal, type ReadonlySignal } from '@preact/signals'
import { currentCanvasQuerySurface } from '../../canvas/session'
import type { LidarSampleTarget } from '../../generated/contracts'
import type { GeoPoint } from '../../types/design'
import { sidePanel } from '../shell/state'
import { siteDataLines } from './analysis-groups'
import { isReadableSiteDataItem, readCurrentLidarPresentation } from './library-store'
import { referenceRows } from './reference-tree'
import { siteSampler } from './sampler'
import { catchmentPick, catchmentPickState } from './catchment-pick'
import { pin, setPin } from './site-transients'

/** One row's value: a number in the item's own units, no data at that point, or a failed read. */
export type SiteRowValue =
  | { readonly kind: 'value'; readonly value: number }
  | { readonly kind: 'no-data' }
  | { readonly kind: 'read-failed' }

/** The values the rows show, by entry id, and where they were read; a row with no entry shows no value. */
export interface SiteValues {
  readonly at: 'pointer' | 'pin'
  readonly rows: ReadonlyMap<string, SiteRowValue>
}

const values = signal<SiteValues | null>(null)

/** The rows' values; null while nothing is read (the panel closed, no pointer and no pin, or no row to read). */
export const siteValues: ReadonlySignal<SiteValues | null> = values

/** Values are read only while Site data is the open side panel over the Canvas, in site mode (as site-transients.ts). */
const reading = computed(() =>
  sidePanel.value === 'site-data'
  && currentCanvasQuerySurface.value?.view.mode.value !== 'overview')

/** The mouse or pen over the map, in WGS84; null off the map. Touch never hovers. */
const pointer = signal<GeoPoint | null>(null)

effect(() => {
  const surface = currentCanvasQuerySurface.value
  pointer.value = null
  if (!surface) return
  const offPointer = surface.subscribePointerWorld((point) => {
    // A finger never hovers: it ends a mouse's hover, so the rows read the pin it taps.
    if (point?.pointerKind === 'touch') {
      pointer.value = null
      return
    }
    const plane = surface.sessionPlane.peek()
    const geo = point && plane ? plane.toGeo(point.world) : null
    pointer.value = geo && Number.isFinite(geo.lon) && Number.isFinite(geo.lat) ? { lon: geo.lon, lat: geo.lat } : null
  })
  // 2.1-Q364: While Site data is open in site mode, an unused Select empty-ground tap or Pan tap pins that point.
  const offTap = surface.subscribeEmptyGroundTap?.((world) => {
    if (reading.peek()) pinSiteDataPoint(world)
  })
  return () => {
    offPointer()
    offTap?.()
  }
})

let askedKey: string | null = null

/**
 * The rows being read since reading last started; null while nothing is read. A batch lands only into the reading it
 * was asked in, and only for rows still read, so a late answer never brings values back after reading stopped or a row
 * was hidden. A new point keeps the reading, so the running key's later batches still land (sampler.ts).
 */
let read: { ids: ReadonlySet<string> } | null = null

/**
 * A refused read (the backend busy, say) asks again on its own, after RETRY_FIRST_MS doubling, at most RETRY_LIMIT
 * times for one key, so a pin the user never moves still gets its values; the effect reads `retry` to ask again.
 */
const RETRY_FIRST_MS = 250
const RETRY_LIMIT = 5
const retry = signal(0)
let retryTimer: ReturnType<typeof setTimeout> | null = null
let refused: { key: string; count: number } | null = null

function cancelRetry(): void {
  if (retryTimer !== null) clearTimeout(retryTimer)
  retryTimer = null
}

function stopReading(): void {
  cancelRetry()
  refused = null
  askedKey = null
  read = null
  values.value = null
}

// One request per change of the point or of the rows to read: an eye, a new generation, an added, removed or reordered
// item. The sampler keeps one in flight and drops what a newer key replaced.
effect(() => {
  void retry.value
  if (!reading.value) {
    stopReading()
    return
  }
  const hovered = pointer.value
  const at = hovered ? 'pointer' : 'pin'
  const point = hovered ?? pin.value
  // The batches go in the panel's list order (front first, each result under its source, the outputs of one analysis
  // together), as SiteData.tsx draws its lines.
  const rows = siteDataLines(referenceRows(readCurrentLidarPresentation()))
    .flatMap((line) => (line.kind === 'item' ? [line.row] : []))
    .filter(isReadableSiteDataItem)
  if (!point || rows.length === 0) {
    stopReading()
    return
  }
  const targets: LidarSampleTarget[] = rows.map((row) => ({
    kind: row.kind,
    entity_id: row.id,
    expected_generation_id: row.generationId,
  }))
  const key = JSON.stringify([at, point.lon, point.lat, targets])
  if (key === askedKey) return
  cancelRetry()
  if (refused?.key !== key) refused = null
  askedKey = key
  const ids = new Set(rows.map((row) => row.id))
  if (read) read.ids = ids
  else read = { ids }
  const asked = read
  void siteSampler.request('values', key, targets, [[point.lon, point.lat]], (first, series) => {
    if (read !== asked) return
    // Rows a later batch answers keep their last value until it lands; rows no longer read are dropped.
    const merged = new Map([...(values.peek()?.rows ?? [])].filter(([id]) => asked.ids.has(id)))
    series.forEach((answer, index) => {
      const id = rows[first + index]!.id
      if (!asked.ids.has(id)) return
      if ('Values' in answer) {
        const value = answer.Values.values[0]
        merged.set(id, value === null || value === undefined ? { kind: 'no-data' } : { kind: 'value', value })
      } else if (answer.Unavailable.reason === 'ReadFailed') {
        merged.set(id, { kind: 'read-failed' })
      } else {
        // A moved or missing head shows no value; the next snapshot re-aims the row.
        merged.delete(id)
      }
    })
    values.value = { at, rows: merged }
  }).then((outcome) => {
    if (askedKey !== key) return
    refused = null
    // Still the newest key, yet superseded: the Design session changed (a reopen with the same rows and a resting
    // pointer builds the same key), so ask again for the open session.
    if (outcome === 'superseded') {
      askedKey = null
      retry.value += 1
    }
  }, () => {
    // Only the newest key's refusal counts: a newer key asked meanwhile has its own answer coming.
    if (askedKey !== key) return
    askedKey = null
    // What is shown was read at another point, or only partly at this one: show nothing rather than stale values.
    if (read === asked) values.value = null
    const count = (refused?.key === key ? refused.count : 0) + 1
    refused = { key, count }
    if (count > RETRY_LIMIT) return
    retryTimer = setTimeout(() => {
      retryTimer = null
      retry.value += 1
    }, RETRY_FIRST_MS * 2 ** (count - 1))
  })
})
/**
 * The pin hand-off: a tapped point, in session-plane metres, pinned as the WGS84
 * point the canvas drew there, so a re-origin never moves it.
 */
function pinSiteDataPoint(point: { readonly x: number; readonly y: number }): void {
  const plane = currentCanvasQuerySurface.peek()?.sessionPlane.peek()
  if (!plane) return
  const geo = plane.toGeo(point)
  if (catchmentPickState.peek().kind === 'picking') {
    catchmentPick.add({ point: geo })
    return
  }
  setPin(geo)
}
