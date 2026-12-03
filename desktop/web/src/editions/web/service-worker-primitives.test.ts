import { describe, expect, it, vi } from 'vitest'
import { createServiceWorkerRuntime } from './service-worker-primitives'

describe('W1 service worker & offline primitives (ADR 0029)', () => {
  it('names per-release `canopi-sw` caches and answers HEAD and Range requests for cached catalog files', () => {
    const sw = createServiceWorkerRuntime()
    expect(sw.releaseCacheName('2.1.0')).toBe('canopi-sw-2.1.0')
    expect(sw.isReleaseCacheName('canopi-sw-2.1.0')).toBe(true)
    expect(sw.isReleaseCacheName('other-cache')).toBe(false)

    const bytes = new Uint8Array([10, 20, 30, 40, 50, 60])
    sw.putCatalogFile('species/species-0000.parquet', bytes, 'application/octet-stream')

    const head = sw.handleCatalogRequest('HEAD', 'species/species-0000.parquet', null)
    expect(head.status).toBe(200)
    expect(head.headers['content-length']).toBe('6')
    expect(head.headers['accept-ranges']).toBe('bytes')
    expect(head.body).toBeNull()

    const partial = sw.handleCatalogRequest('GET', 'species/species-0000.parquet', 'bytes=1-3')
    expect(partial.status).toBe(206)
    expect(partial.headers['content-range']).toBe('bytes 1-3/6')
    expect(partial.headers['content-length']).toBe('3')
    expect(Array.from(partial.body ?? [])).toEqual([20, 30, 40])

    const suffix = sw.handleCatalogRequest('GET', 'species/species-0000.parquet', 'bytes=-2')
    expect(suffix.status).toBe(206)
    expect(Array.from(suffix.body ?? [])).toEqual([50, 60])

    const badRange = sw.handleCatalogRequest('GET', 'species/species-0000.parquet', 'bytes=99-120')
    expect(badRange.status).toBe(416)
    expect(badRange.headers['content-range']).toBe('bytes */6')
  })

  it('clears cached catalog blocks when keep_catalog is disabled and ignores new puts', () => {
    const sw = createServiceWorkerRuntime()
    sw.putCatalogFile('names/names-en.parquet', new Uint8Array([1, 2, 3]))
    expect(sw.isKeepCatalogEnabled()).toBe(true)

    sw.setKeepCatalog(false)
    expect(sw.isKeepCatalogEnabled()).toBe(false)
    expect(sw.handleCatalogRequest('HEAD', 'names/names-en.parquet', null).status).toBe(404)

    sw.putCatalogFile('names/names-fr.parquet', new Uint8Array([4, 5]))
    expect(sw.handleCatalogRequest('HEAD', 'names/names-fr.parquet', null).status).toBe(404)
  })

  it('hands off waiting-worker Reload via SKIP_WAITING and clears all `canopi-sw` caches on kill-switch reload', () => {
    const sw = createServiceWorkerRuntime()
    const skipWaiting = vi.fn()
    expect(sw.requestReload()).toBe(false)

    sw.onWaitingWorker('2.1.1', skipWaiting)
    expect(sw.waitingRelease()).toBe('2.1.1')
    expect(sw.requestReload()).toBe(true)
    expect(skipWaiting).toHaveBeenCalledTimes(1)
    expect(sw.waitingRelease()).toBeNull()

    sw.putCatalogFile('species/species-0000.parquet', new Uint8Array([1, 2]))
    sw.activateKillSwitch('2.1.0')
    expect(sw.isKillSwitchActive()).toBe(true)
    // Open tab stays served until reload.
    expect(sw.handleCatalogRequest('HEAD', 'species/species-0000.parquet', null).status).toBe(200)

    const deleted = sw.cleanupCachesOnReload(['canopi-sw-2.1.0', 'canopi-sw-2.1.1', 'unrelated'])
    expect(deleted).toEqual(['canopi-sw-2.1.0', 'canopi-sw-2.1.1'])
    expect(sw.handleCatalogRequest('HEAD', 'species/species-0000.parquet', null).status).toBe(404)
  })
})
