import { gzipSync } from 'node:zlib'
import { describe, expect, it, vi } from 'vitest'
import { scheduleIdleCatalogPrewarm } from './catalog-prewarm'
import { prewarmWebCatalogAssets } from './duckdb-wasm-catalog'

describe('Web catalog idle pre-warm & gzipped DuckDB-WASM', () => {
  it('skips scheduling pre-warm on saveData or 2g/slow-2g connections', () => {
    for (const nav of [
      { connection: { saveData: true, effectiveType: '4g' } },
      { connection: { saveData: false, effectiveType: '2g' } },
      { connection: { effectiveType: 'slow-2g' } },
    ]) {
      const requestIdleCallback = vi.fn(() => 1)
      const runPrewarm = vi.fn(async () => {})
      const dispose = scheduleIdleCatalogPrewarm(runPrewarm, { navigator: nav, requestIdleCallback })
      dispose()
      expect(requestIdleCallback).not.toHaveBeenCalled()
      expect(runPrewarm).not.toHaveBeenCalled()
    }
  })

  it('schedules pre-warm via requestIdleCallback on 4g and cancels cleanly on dispose', () => {
    let scheduledCb: (() => void) | null = null
    const cancelIdleCallback = vi.fn()
    const runPrewarm = vi.fn(async () => {})

    const dispose = scheduleIdleCatalogPrewarm(runPrewarm, {
      navigator: { connection: { saveData: false, effectiveType: '4g' } },
      requestIdleCallback: (cb) => {
        scheduledCb = cb
        return 42
      },
      cancelIdleCallback,
    })

    expect(runPrewarm).not.toHaveBeenCalled()
    scheduledCb!()
    expect(runPrewarm).toHaveBeenCalledTimes(1)

    dispose()
    expect(cancelIdleCallback).toHaveBeenCalledWith(42)
  })

  it('pre-warms duckdb-eh.wasm.gz and manifest.json same-origin and decompresses gzip via DecompressionStream', async () => {
    const rawWasm = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00])
    const gzBytes = gzipSync(rawWasm)
    const fetchMock = vi.fn<typeof fetch>(async (url) => {
      const href = String(url)
      if (href.endsWith('.wasm.gz')) {
        return new Response(gzBytes, { status: 200, headers: { 'content-type': 'application/gzip' } })
      }
      return new Response('{"version":1}', { status: 200, headers: { 'content-type': 'application/json' } })
    })

    const controller = new AbortController()
    await prewarmWebCatalogAssets(controller.signal, {
      wasmGzUrl: new URL('https://web.projectcanopi.com/assets/duckdb-eh.wasm.gz'),
      manifestUrl: new URL('https://web.projectcanopi.com/assets/catalog/abc/manifest.json'),
      fetchImpl: fetchMock,
    })
    expect(fetchMock).toHaveBeenCalledTimes(2)

    const decompressed = new Response(gzBytes).body!.pipeThrough(new DecompressionStream('gzip'))
    const out = new Uint8Array(await new Response(decompressed).arrayBuffer())
    expect(Array.from(out)).toEqual(Array.from(rawWasm))
  })
})
