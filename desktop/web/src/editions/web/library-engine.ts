// editions/web/library-engine.ts: Child engine runner, measured Web limit probe,
// and job lifecycle (Queued -> Running -> Settling -> Succeeded/Failed/Cancelled/Interrupted)
// for Web Site data terrain analyses (2.1.3 N5b, 2.1-Q65, 2.1-Q114, 2.1-Q122, 2.1-M151).

type TerrainAnalysisKind = 'slope' | 'aspect' | 'frost_pockets'

type WebJobState =
  | 'Queued'
  | 'Running'
  | 'Settling'
  | 'Succeeded'
  | 'Failed'
  | 'Cancelled'
  | 'Interrupted'

interface WebLibraryLimitProbe {
  readonly maxImportBytes: number
  readonly maxWholeGridCells: number
  readonly quotaBytes: number | null
  readonly measuredAt: string
}

interface TerrainKernelBackend {
  slopeWindow(elevations: Float32Array, width: number, height: number, cellX: number, cellY: number): Float32Array | Promise<Float32Array>
  aspectWindow(elevations: Float32Array, width: number, height: number, cellX: number, cellY: number): Float32Array | Promise<Float32Array>
  frostPocketsWindow(elevations: Float32Array, width: number, height: number, radiusCells: number): Float32Array | Promise<Float32Array>
}

interface WebAnalysisJobInput {
  readonly jobId: string
  readonly sourceItemId: string
  readonly kind: TerrainAnalysisKind
  readonly elevations: Float32Array
  readonly width: number
  readonly height: number
  readonly cellX: number
  readonly cellY: number
  readonly radiusCells?: number
}

interface WebAnalysisJobResult {
  readonly jobId: string
  readonly state: WebJobState
  readonly values?: Float32Array
  readonly error?: Error
}

const DEFAULT_MAX_IMPORT_BYTES = 100 * 1024 * 1024
const DEFAULT_MAX_WHOLE_GRID_CELLS = 25_000_000

/**
 * Probes the browser's available storage quota and computes the effective Web
 * import & whole-grid limits (2.1-Q122, 2.1-M151).
 */
export async function probeWebLibraryLimit(options?: {
  readonly estimate?: () => Promise<{ quota?: number; usage?: number }>
  readonly maxImportBytes?: number
  readonly maxWholeGridCells?: number
  readonly now?: () => string
}): Promise<WebLibraryLimitProbe> {
  const capBytes = options?.maxImportBytes ?? DEFAULT_MAX_IMPORT_BYTES
  const capCells = options?.maxWholeGridCells ?? DEFAULT_MAX_WHOLE_GRID_CELLS
  const now = options?.now ?? (() => new Date().toISOString())
  let quotaBytes: number | null = null
  const estimateFn = options?.estimate ?? (
    typeof navigator !== 'undefined' && navigator.storage && typeof navigator.storage.estimate === 'function'
      ? () => navigator.storage.estimate()
      : null
  )
  if (estimateFn) {
    try {
      const est = await estimateFn()
      if (typeof est.quota === 'number' && Number.isFinite(est.quota) && est.quota > 0) {
        quotaBytes = est.quota
      }
    } catch (estimateError) {
      void estimateError
    }
  }
  const effectiveMaxImportBytes = quotaBytes !== null
    ? Math.min(capBytes, Math.floor(quotaBytes * 0.25))
    : capBytes
  return {
    maxImportBytes: Math.max(0, effectiveMaxImportBytes),
    maxWholeGridCells: capCells,
    quotaBytes,
    measuredAt: now(),
  }
}

export function createWebTerrainEngineRunner(options: {
  readonly backend: TerrainKernelBackend
  readonly maxWholeGridCells?: number
  readonly onJobStart?: (sourceItemId: string, jobId: string) => void
  readonly onJobFinish?: (sourceItemId: string, jobId: string) => void
  readonly onStateChange?: (jobId: string, state: WebJobState) => void
}) {
  const maxCells = options.maxWholeGridCells ?? DEFAULT_MAX_WHOLE_GRID_CELLS
  const states = new Map<string, WebJobState>()
  const cancelRequested = new Set<string>()

  function setState(jobId: string, next: WebJobState): void {
    states.set(jobId, next)
    options.onStateChange?.(jobId, next)
  }

  return {
    getState(jobId: string): WebJobState | null {
      return states.get(jobId) ?? null
    },

    cancel(jobId: string): boolean {
      const current = states.get(jobId)
      if (!current || current === 'Settling' || current === 'Succeeded' || current === 'Failed' || current === 'Cancelled' || current === 'Interrupted') {
        return false
      }
      cancelRequested.add(jobId)
      if (current === 'Queued') {
        setState(jobId, 'Cancelled')
      }
      return true
    },

    interruptAllRunning(): string[] {
      const interrupted: string[] = []
      for (const [jobId, state] of states.entries()) {
        if (state === 'Queued' || state === 'Running') {
          setState(jobId, 'Interrupted')
          interrupted.push(jobId)
        }
      }
      return interrupted
    },

    async run(
      input: WebAnalysisJobInput,
      hooks?: { readonly beforeCompute?: () => Promise<void>; readonly beforeSettle?: () => Promise<void> },
    ): Promise<WebAnalysisJobResult> {
      const totalCells = input.width * input.height
      if (totalCells > maxCells) {
        const error = Object.assign(
          new Error(`Analysis grid (${totalCells} cells) exceeds the Web whole-grid limit of ${maxCells} cells. Needs Canopi Desktop.`),
          { code: 'over_web_limit' as const, limit: maxCells },
        )
        setState(input.jobId, 'Failed')
        return { jobId: input.jobId, state: 'Failed', error }
      }

      setState(input.jobId, 'Queued')
      options.onJobStart?.(input.sourceItemId, input.jobId)
      try {
        if (hooks?.beforeCompute) await hooks.beforeCompute()
        if (cancelRequested.has(input.jobId) || states.get(input.jobId) === 'Cancelled') {
          if (states.get(input.jobId) !== 'Cancelled') {
            setState(input.jobId, 'Cancelled')
          }
          return { jobId: input.jobId, state: 'Cancelled' }
        }
        if (states.get(input.jobId) === 'Interrupted') {
          return { jobId: input.jobId, state: 'Interrupted' }
        }

        setState(input.jobId, 'Running')
        let values: Float32Array
        if (input.kind === 'slope') {
          values = await options.backend.slopeWindow(input.elevations, input.width, input.height, input.cellX, input.cellY)
        } else if (input.kind === 'aspect') {
          values = await options.backend.aspectWindow(input.elevations, input.width, input.height, input.cellX, input.cellY)
        } else {
          values = await options.backend.frostPocketsWindow(input.elevations, input.width, input.height, input.radiusCells ?? 1)
        }

        if (cancelRequested.has(input.jobId)) {
          setState(input.jobId, 'Cancelled')
          return { jobId: input.jobId, state: 'Cancelled' }
        }
        if (states.get(input.jobId) === 'Interrupted') {
          return { jobId: input.jobId, state: 'Interrupted' }
        }

        setState(input.jobId, 'Settling')
        if (hooks?.beforeSettle) await hooks.beforeSettle()
        setState(input.jobId, 'Succeeded')
        return { jobId: input.jobId, state: 'Succeeded', values }
      } catch (error) {
        setState(input.jobId, 'Failed')
        return {
          jobId: input.jobId,
          state: 'Failed',
          error: error instanceof Error ? error : new Error(String(error)),
        }
      } finally {
        cancelRequested.delete(input.jobId)
        options.onJobFinish?.(input.sourceItemId, input.jobId)
      }
    },
  }
}
