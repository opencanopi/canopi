import { describe, expect, it, vi } from 'vitest'
import { attachCanopiServiceWorker, type CanopiSwScope } from './service-worker-primitives'

function createMockScope(initialCaches: string[] = []) {
  const cachesSet = new Set(initialCaches)
  const listeners = new Map<string, (event: unknown) => void>()
  const skipWaiting = vi.fn(async () => {})
  const claim = vi.fn(async () => {})

  const scope: CanopiSwScope = {
    location: { origin: 'https://web.projectcanopi.com' },
    caches: {
      open: vi.fn(async (name: string) => {
        cachesSet.add(name)
        return {}
      }),
      keys: vi.fn(async () => [...cachesSet]),
      delete: vi.fn(async (name: string) => cachesSet.delete(name)),
    },
    clients: { claim },
    skipWaiting,
    addEventListener(type, listener) {
      listeners.set(type, listener)
    },
  }

  return { scope, cachesSet, listeners, skipWaiting, claim }
}

describe('live `canopi-sw` service worker (ADR 0029, 2.1-Q116)', () => {
  it('opens per-release cache on install without auto skipWaiting and cleans stale caches on activate', async () => {
    const { scope, cachesSet, skipWaiting, claim } = createMockScope([
      'canopi-sw-2.1.0',
      'unrelated-cache',
    ])
    const sw = attachCanopiServiceWorker(scope, '2.1.1')

    const installPromises: Promise<unknown>[] = []
    sw.onInstall({ waitUntil: (p: Promise<unknown>) => installPromises.push(p) })
    await Promise.all(installPromises)
    expect(cachesSet.has('canopi-sw-2.1.1')).toBe(true)
    expect(skipWaiting).not.toHaveBeenCalled()

    const activatePromises: Promise<unknown>[] = []
    sw.onActivate({ waitUntil: (p: Promise<unknown>) => activatePromises.push(p) })
    await Promise.all(activatePromises)
    expect(cachesSet.has('canopi-sw-2.1.0')).toBe(false)
    expect(cachesSet.has('canopi-sw-2.1.1')).toBe(true)
    expect(cachesSet.has('unrelated-cache')).toBe(true)
    expect(claim).toHaveBeenCalledTimes(1)
  })

  it('answers HEAD and Range requests for cached catalog files and passes through misses', async () => {
    const { scope } = createMockScope()
    const sw = attachCanopiServiceWorker(scope, '2.1.1')

    sw.onMessage({
      data: {
        type: 'CACHE_CATALOG_FILE',
        path: 'abc123/species/species-0000.parquet',
        bytes: new Uint8Array([10, 20, 30, 40, 50, 60]),
        contentType: 'application/vnd.apache.parquet',
      },
    })

    let headResponse: Response | null = null
    sw.onFetch({
      request: {
        method: 'HEAD',
        url: 'https://web.projectcanopi.com/assets/catalog/abc123/species/species-0000.parquet',
        headers: new Headers(),
      },
      respondWith: (res: Response) => { headResponse = res },
    })
    expect(headResponse).not.toBeNull()
    expect(headResponse!.status).toBe(200)
    expect(headResponse!.headers.get('content-length')).toBe('6')
    expect(headResponse!.headers.get('accept-ranges')).toBe('bytes')

    let rangeResponse: Response | null = null
    sw.onFetch({
      request: {
        method: 'GET',
        url: 'https://web.projectcanopi.com/assets/catalog/abc123/species/species-0000.parquet',
        headers: new Headers({ range: 'bytes=1-3' }),
      },
      respondWith: (res: Response) => { rangeResponse = res },
    })
    expect(rangeResponse).not.toBeNull()
    expect(rangeResponse!.status).toBe(206)
    expect(rangeResponse!.headers.get('content-range')).toBe('bytes 1-3/6')
    expect(Array.from(new Uint8Array(await rangeResponse!.arrayBuffer()))).toEqual([20, 30, 40])

    const missRespond = vi.fn()
    sw.onFetch({
      request: {
        method: 'GET',
        url: 'https://web.projectcanopi.com/assets/catalog/abc123/missing.parquet',
        headers: new Headers(),
      },
      respondWith: missRespond,
    })
    expect(missRespond).not.toHaveBeenCalled()
  })

  it('respects keep_catalog toggle, SKIP_WAITING, and kill-switch rollback cache cleanup', async () => {
    const { scope, cachesSet, skipWaiting } = createMockScope(['canopi-sw-2.1.1', 'other'])
    const sw = attachCanopiServiceWorker(scope, '2.1.1')

    sw.onMessage({
      data: {
        type: 'CACHE_CATALOG_FILE',
        path: 'abc123/names/en.parquet',
        bytes: new Uint8Array([1, 2, 3]),
      },
    })
    sw.onMessage({ data: { type: 'SET_KEEP_CATALOG', enabled: false } })
    const respondAfterDisable = vi.fn()
    sw.onFetch({
      request: {
        method: 'HEAD',
        url: 'https://web.projectcanopi.com/assets/catalog/abc123/names/en.parquet',
        headers: new Headers(),
      },
      respondWith: respondAfterDisable,
    })
    expect(respondAfterDisable).not.toHaveBeenCalled()

    sw.onMessage({ data: { type: 'SKIP_WAITING' } })
    expect(skipWaiting).toHaveBeenCalledTimes(1)

    sw.onMessage({ data: { type: 'KILL_SWITCH' } })
    const activatePromises: Promise<unknown>[] = []
    sw.onActivate({ waitUntil: (p: Promise<unknown>) => activatePromises.push(p) })
    await Promise.all(activatePromises)
    expect(cachesSet.has('canopi-sw-2.1.1')).toBe(false)
    expect(cachesSet.has('other')).toBe(true)
  })
})
