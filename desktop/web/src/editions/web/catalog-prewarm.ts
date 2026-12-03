// editions/web/catalog-prewarm.ts: idle background pre-warm scheduler for Web Edition catalog assets
// (`duckdb-eh.wasm.gz` + `manifest.json`) after canvas mount, respecting `saveData` and `2g`/`slow-2g` connections.

interface NetworkConnectionLike {
  readonly saveData?: boolean
  readonly effectiveType?: string
}

interface NavigatorConnectionHost {
  readonly connection?: NetworkConnectionLike | null
}

const SLOW_EFFECTIVE_TYPES = new Set(['2g', 'slow-2g'])
const DEFAULT_FALLBACK_DELAY_MS = 1500

function shouldPrewarmWebCatalog(
  nav: NavigatorConnectionHost | undefined = typeof navigator !== 'undefined'
    ? (navigator as unknown as NavigatorConnectionHost)
    : undefined,
): boolean {
  const connection = nav?.connection
  if (!connection) return true
  if (connection.saveData === true) return false
  if (typeof connection.effectiveType === 'string' && SLOW_EFFECTIVE_TYPES.has(connection.effectiveType)) {
    return false
  }
  return true
}

export interface IdlePrewarmSchedulerOptions {
  readonly navigator?: NavigatorConnectionHost
  readonly requestIdleCallback?: (cb: () => void) => number
  readonly cancelIdleCallback?: (id: number) => void
  readonly setTimeout?: (cb: () => void, ms: number) => ReturnType<typeof setTimeout>
  readonly clearTimeout?: (id: ReturnType<typeof setTimeout>) => void
  readonly fallbackDelayMs?: number
}

export function scheduleIdleCatalogPrewarm(
  runPrewarm: (signal: AbortSignal) => Promise<void>,
  options: IdlePrewarmSchedulerOptions = {},
): () => void {
  if (!shouldPrewarmWebCatalog(options.navigator)) {
    return () => {}
  }

  const abort = new AbortController()
  let cancelled = false
  let idleId: number | null = null
  let timerId: ReturnType<typeof setTimeout> | null = null

  const trigger = () => {
    if (cancelled || abort.signal.aborted) return
    void runPrewarm(abort.signal).catch(() => {
      // Pre-warm is best-effort; offline or aborted fetches are silent.
    })
  }

  const ric = options.requestIdleCallback
    ?? (typeof globalThis.requestIdleCallback === 'function'
      ? (cb: () => void) => globalThis.requestIdleCallback(cb)
      : null)
  const cic = options.cancelIdleCallback
    ?? (typeof globalThis.cancelIdleCallback === 'function'
      ? (id: number) => globalThis.cancelIdleCallback(id)
      : null)

  if (ric) {
    idleId = ric(trigger)
  } else {
    const scheduleTimer = options.setTimeout ?? ((cb: () => void, ms: number) => globalThis.setTimeout(cb, ms))
    timerId = scheduleTimer(trigger, options.fallbackDelayMs ?? DEFAULT_FALLBACK_DELAY_MS)
  }

  return () => {
    cancelled = true
    abort.abort()
    if (idleId !== null && cic) cic(idleId)
    if (timerId !== null) {
      const clearTimer = options.clearTimeout ?? ((id: ReturnType<typeof setTimeout>) => globalThis.clearTimeout(id))
      clearTimer(timerId)
    }
  }
}
