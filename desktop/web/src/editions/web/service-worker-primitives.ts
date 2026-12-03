// editions/web/service-worker-primitives.ts: W1 service-worker & offline primitives (ADR 0029, 2.1-M25, 2.1-M29,
// 2.1-M34, 2.1-M36, 2.1-M45, 2.1-Q83, 2.1-Q116). Pure, testable core for per-release `canopi-sw-*` cache naming,
// per-file catalog block cache answering `HEAD` and `Range`, `keep_catalog` toggle, waiting-worker `Reload` handoff,
// and kill-switch rollback that keeps open tabs served until reload then clears 2.1 caches.

const SW_CACHE_PREFIX = 'canopi-sw-'

interface CatalogBlockResponse {
  readonly status: 200 | 206 | 404 | 416
  readonly headers: Readonly<Record<string, string>>
  readonly body: Uint8Array | null
}

interface ServiceWorkerRuntime {
  releaseCacheName(releaseId: string): string
  isReleaseCacheName(name: string): boolean
  putCatalogFile(path: string, bytes: Uint8Array, contentType?: string): void
  handleCatalogRequest(method: 'HEAD' | 'GET', path: string, rangeHeader: string | null): CatalogBlockResponse
  isKeepCatalogEnabled(): boolean
  setKeepCatalog(enabled: boolean): void
  onWaitingWorker(releaseId: string, postSkipWaiting: () => void): void
  waitingRelease(): string | null
  requestReload(): boolean
  activateKillSwitch(currentReleaseId: string): void
  isKillSwitchActive(): boolean
  cleanupCachesOnReload(cacheNames: readonly string[]): string[]
}

function parseByteRange(header: string, total: number): { start: number; end: number } | 'unsatisfiable' | null {
  const trimmed = header.trim()
  if (!trimmed.startsWith('bytes=')) return null
  const spec = trimmed.slice('bytes='.length).split(',')[0]?.trim() ?? ''
  const dash = spec.indexOf('-')
  if (dash < 0) return null
  const startRaw = spec.slice(0, dash).trim()
  const endRaw = spec.slice(dash + 1).trim()
  if (total <= 0) return 'unsatisfiable'

  if (startRaw === '') {
    const suffix = Number(endRaw)
    if (!Number.isInteger(suffix) || suffix <= 0) return 'unsatisfiable'
    const start = Math.max(0, total - suffix)
    return { start, end: total - 1 }
  }

  const start = Number(startRaw)
  const end = endRaw === '' ? total - 1 : Math.min(Number(endRaw), total - 1)
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || start > end || start >= total) {
    return 'unsatisfiable'
  }
  return { start, end }
}

/** Creates the W1 service-worker runtime state for cache naming, catalog HEAD/Range, keep_catalog, and rollback. */
export function createServiceWorkerRuntime(): ServiceWorkerRuntime {
  const catalogBlocks = new Map<string, { readonly bytes: Uint8Array; readonly contentType: string }>()
  let keepCatalog = true
  let waiting: { readonly releaseId: string; readonly postSkipWaiting: () => void } | null = null
  let killSwitch = false
  let servedReleaseDuringKillSwitch: string | null = null

  return {
    releaseCacheName(releaseId: string): string {
      return `${SW_CACHE_PREFIX}${releaseId}`
    },

    isReleaseCacheName(name: string): boolean {
      return name.startsWith(SW_CACHE_PREFIX)
    },

    putCatalogFile(path: string, bytes: Uint8Array, contentType = 'application/octet-stream'): void {
      if (!keepCatalog) return
      catalogBlocks.set(path, { bytes, contentType })
    },

    handleCatalogRequest(method: 'HEAD' | 'GET', path: string, rangeHeader: string | null): CatalogBlockResponse {
      const entry = catalogBlocks.get(path)
      if (!entry) return { status: 404, headers: {}, body: null }
      const total = entry.bytes.byteLength
      const baseHeaders = {
        'accept-ranges': 'bytes',
        'content-type': entry.contentType,
      }
      if (method === 'HEAD') {
        return {
          status: 200,
          headers: { ...baseHeaders, 'content-length': String(total) },
          body: null,
        }
      }
      if (rangeHeader !== null) {
        const parsed = parseByteRange(rangeHeader, total)
        if (parsed === 'unsatisfiable') {
          return {
            status: 416,
            headers: { ...baseHeaders, 'content-range': `bytes */${total}` },
            body: null,
          }
        }
        if (parsed !== null) {
          const slice = entry.bytes.subarray(parsed.start, parsed.end + 1)
          return {
            status: 206,
            headers: {
              ...baseHeaders,
              'content-length': String(slice.byteLength),
              'content-range': `bytes ${parsed.start}-${parsed.end}/${total}`,
            },
            body: slice,
          }
        }
      }
      return {
        status: 200,
        headers: { ...baseHeaders, 'content-length': String(total) },
        body: entry.bytes,
      }
    },

    isKeepCatalogEnabled(): boolean {
      return keepCatalog
    },

    setKeepCatalog(enabled: boolean): void {
      keepCatalog = enabled
      if (!enabled) catalogBlocks.clear()
    },

    onWaitingWorker(releaseId: string, postSkipWaiting: () => void): void {
      waiting = { releaseId, postSkipWaiting }
    },

    waitingRelease(): string | null {
      return waiting?.releaseId ?? null
    },

    requestReload(): boolean {
      if (!waiting) return false
      const current = waiting
      waiting = null
      current.postSkipWaiting()
      return true
    },

    activateKillSwitch(currentReleaseId: string): void {
      killSwitch = true
      servedReleaseDuringKillSwitch = currentReleaseId
    },

    isKillSwitchActive(): boolean {
      return killSwitch
    },

    cleanupCachesOnReload(cacheNames: readonly string[]): string[] {
      const toDelete = cacheNames.filter((name) => name.startsWith(SW_CACHE_PREFIX))
      if (killSwitch) {
        catalogBlocks.clear()
        servedReleaseDuringKillSwitch = null
        return toDelete
      }
      if (servedReleaseDuringKillSwitch === null) return []
      return toDelete.filter((name) => name !== `${SW_CACHE_PREFIX}${servedReleaseDuringKillSwitch}`)
    },
  }
}
