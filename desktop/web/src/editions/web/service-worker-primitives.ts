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

const CATALOG_PATH_MARKER = '/assets/catalog/'

interface CanopiSwCacheStorage {
  open(cacheName: string): Promise<unknown>
  keys(): Promise<string[]>
  delete(cacheName: string): Promise<boolean>
}

export interface CanopiSwScope {
  readonly location: { readonly origin: string }
  readonly caches: CanopiSwCacheStorage
  readonly clients: { claim(): Promise<void> }
  skipWaiting(): Promise<void>
  addEventListener(type: string, listener: (event: unknown) => void): void
}

interface CanopiSwFetchEvent {
  readonly request: {
    readonly method: string
    readonly url: string
    readonly headers: { get(name: string): string | null }
  }
  respondWith(response: Response | Promise<Response>): void
}

interface CanopiSwExtendableEvent {
  waitUntil(promise: Promise<unknown>): void
}

interface CanopiSwMessageEvent {
  readonly data: unknown
}

export type CanopiSwMessage =
  | { readonly type: 'SKIP_WAITING' }
  | { readonly type: 'SET_KEEP_CATALOG'; readonly enabled: boolean }
  | { readonly type: 'KILL_SWITCH' }
  | {
      readonly type: 'CACHE_CATALOG_FILE'
      readonly path: string
      readonly bytes: ArrayBuffer | Uint8Array
      readonly contentType?: string
    }

function extractCatalogPath(urlString: string, origin: string): string | null {
  try {
    const url = new URL(urlString)
    if (url.origin !== origin) return null
    const idx = url.pathname.indexOf(CATALOG_PATH_MARKER)
    if (idx < 0) return null
    const rest = url.pathname.slice(idx + CATALOG_PATH_MARKER.length)
    return rest.length > 0 ? rest : null
  } catch { // Malformed request URL; fall through to network fetch.
    return null
  }
}

export function attachCanopiServiceWorker(scope: CanopiSwScope, releaseId: string) {
  const runtime = createServiceWorkerRuntime()
  const cacheName = runtime.releaseCacheName(releaseId)

  const onInstall = (rawEvent: unknown): void => {
    const event = rawEvent as CanopiSwExtendableEvent
    event.waitUntil(scope.caches.open(cacheName).then(() => undefined))
  }

  const onActivate = (rawEvent: unknown): void => {
    const event = rawEvent as CanopiSwExtendableEvent
    event.waitUntil((async () => {
      const keys = await scope.caches.keys()
      const toDelete = runtime.isKillSwitchActive()
        ? runtime.cleanupCachesOnReload(keys)
        : keys.filter((key) => runtime.isReleaseCacheName(key) && key !== cacheName)
      await Promise.all(toDelete.map((key) => scope.caches.delete(key)))
      await scope.clients.claim()
    })())
  }

  const onMessage = (rawEvent: unknown): void => {
    const event = rawEvent as CanopiSwMessageEvent
    const data = event.data as Partial<CanopiSwMessage> | null | undefined
    if (!data || typeof data !== 'object' || typeof data.type !== 'string') return
    if (data.type === 'SKIP_WAITING') {
      void scope.skipWaiting()
      return
    }
    if (data.type === 'SET_KEEP_CATALOG' && typeof data.enabled === 'boolean') {
      runtime.setKeepCatalog(data.enabled)
      return
    }
    if (data.type === 'KILL_SWITCH') {
      runtime.activateKillSwitch(releaseId)
      return
    }
    if (data.type === 'CACHE_CATALOG_FILE' && typeof data.path === 'string' && data.bytes) {
      const bytes = data.bytes instanceof Uint8Array ? data.bytes : new Uint8Array(data.bytes)
      runtime.putCatalogFile(data.path, bytes, data.contentType)
    }
  }

  const onFetch = (rawEvent: unknown): void => {
    const event = rawEvent as CanopiSwFetchEvent
    const method = event.request.method.toUpperCase()
    if (method !== 'GET' && method !== 'HEAD') return
    if (!runtime.isKeepCatalogEnabled()) return
    const catalogPath = extractCatalogPath(event.request.url, scope.location.origin)
    if (catalogPath === null) return
    const rangeHeader = event.request.headers.get('range')
    const result = runtime.handleCatalogRequest(method, catalogPath, rangeHeader)
    if (result.status === 404) return
    const body = result.body === null ? null : new Uint8Array(result.body)
    event.respondWith(new Response(body, { status: result.status, headers: result.headers }))
  }

  scope.addEventListener('install', onInstall)
  scope.addEventListener('activate', onActivate)
  scope.addEventListener('message', onMessage)
  scope.addEventListener('fetch', onFetch)

  return { runtime, cacheName, onInstall, onActivate, onMessage, onFetch }
}
