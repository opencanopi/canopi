// The iOS smoke's verdict on a page that raised errors after New Design (F5 probe 8, run 40600121577): on hosted macOS
// runners the simulator's Metal host (SimMetalHost) drops its XPC connection and WebKit's GPU process exits, which
// loses every WebGL context; the workspace map then reports its context loss and mounts the map notice with Retry, as
// it does for a user whose GPU resets. Real iPhones and iPads have no SimMetalHost. So that one error is ENV only when
// the simulator's own log proves the crash and the app handled it the way a user sees it; anything else is APP.
// Framework-free, so it is unit tested (simulator-verdict.test.ts, beside it).

/** The page errors the ENV verdict accepts for a single workspace WebGL context loss (MapLibre + workspace-activation). */
export const CONTEXT_LOSS_ERROR =
  'console.error: Shared workspace map failed: Error: MapLibre WebGL context was lost while preparing the shared workspace.'

const CONTEXT_LOSS_DIRECT_ERROR =
  'console.error: MapLibre WebGL context was lost while preparing the shared workspace. Error: MapLibre WebGL context was lost while preparing the shared workspace.'

/** True when a recorded page error is one of the two console.error lines emitted for workspace WebGL context loss. */
export function isContextLossError(error: string): boolean {
  return error === CONTEXT_LOSS_ERROR || error === CONTEXT_LOSS_DIRECT_ERROR
}

/**
 * The simulator log line that proves the simulator caused the GPU process crash: MTLSimDriver losing its Metal host.
 * WebKit's own `gpuProcessExited: reason=Crash` is not proof: it logs that for any GPU process crash, one the app
 * causes (WebGL memory, a texture over the size limit, a shader fault) included, which real devices would see too.
 */
const SIM_METAL_HOST_LOST = /Connection to SimMetalHost\b.*\bwas lost/

/**
 * `log show --start` for a moment, as 'YYYY-MM-DD HH:MM:SS' in local time (the simulator logs in the host's clock and
 * time zone), floored to the second: the smoke reads the log from the tap on, so a crash before it proves nothing.
 */
export function logStart(at: Date): string {
  const two = (n: number) => String(n).padStart(2, '0')
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())} ${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`
}

/** Where the smoke reads the simulator's log, injected so the read's failure states are unit tested. */
export interface LogSources {
  /** `log show` from the tap on, filtered to the GPU and Safari processes; throws when it cannot run. */
  readonly show: () => Promise<string>
  /** The simulator's whole system.log, or undefined when it is absent or unreadable. */
  readonly systemLog: () => string | undefined
  /** Keeps a log in the job's artifacts. */
  readonly save: (name: string, text: string) => void
}

/**
 * The simulator's GPU and Safari log from the tap on (an earlier crash proves nothing about this one), kept in the
 * artifacts. A read that fails gives no log, so the verdict is APP: system.log has neither the tap-time cut-off nor
 * the process filter, so it is kept for a person (canopi-f47t.52.261) and never judged.
 */
export async function simulatorLog(sources: LogSources): Promise<{ log: string, problem: string }> {
  try {
    const log = await sources.show()
    sources.save('simulator-gpu.log', log)
    return { log, problem: '' }
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error)
    const whole = sources.systemLog()
    if (whole !== undefined) sources.save('simulator-system.log', whole)
    return { log: '', problem: `the simulator log could not be read: ${reason}${whole === undefined ? '' : '; system.log kept in the artifacts'}` }
  }
}

/** What the page shows once the Design opened, each read from the DOM. */
export interface DesignShell {
  /** The start screen has left. */
  readonly startScreenGone: boolean
  /** The canvas workspace is mounted. */
  readonly workspace: boolean
  /** The tool strip shows its tools, or the site prompt that hides it on a new Design. */
  readonly toolStrip: boolean
  /** The shell's layout attribute is the one the device calls for (phone portrait, or none on a tablet). */
  readonly layout: boolean
  /**
   * The map notice is present in its error tone with Retry: the path a user takes after a context loss. Present, not
   * visible: on a phone the site prompt and the keyboard cover it (probe 8).
   */
  readonly mapNoticeRetry: boolean
}

export interface Verdict {
  readonly kind: 'ENV' | 'APP'
  readonly reason: string
}

const SHELL_PARTS: ReadonlyArray<readonly [keyof DesignShell, string]> = [
  ['startScreenGone', 'the start screen did not leave'],
  ['workspace', 'no canvas workspace'],
  ['toolStrip', 'no tool strip or site prompt'],
  ['layout', 'the wrong layout attribute'],
  ['mapNoticeRetry', 'no map notice with Retry'],
]

/**
 * ENV only when all hold: the simulator log shows the SimMetalHost connection lost, the page's every error is the
 * context loss, the Design shell is shown and the map notice with Retry is present. Otherwise APP, with what failed.
 */
export function pageFailureVerdict(errors: readonly string[], simulatorLog: string, shell: DesignShell): Verdict {
  const listed = `[${errors.join('; ')}]`
  if (errors.length === 0) return { kind: 'APP', reason: 'no page error to explain' }
  const others = errors.filter((error) => !isContextLossError(error))
  if (others.length > 0) return { kind: 'APP', reason: `the page raised errors other than the context loss: ${listed}` }
  const crash = simulatorLog.split('\n').find((line) => SIM_METAL_HOST_LOST.test(line))
  if (crash === undefined) {
    return { kind: 'APP', reason: `the WebGL context was lost and the simulator log shows no lost SimMetalHost connection: ${listed}` }
  }
  const missing = SHELL_PARTS.filter(([part]) => !shell[part]).map(([, what]) => what)
  if (missing.length > 0) {
    return { kind: 'APP', reason: `the WebGL context was lost and the app did not handle it: ${missing.join(', ')}; ${listed}` }
  }
  return { kind: 'ENV', reason: `the simulator's GPU process lost its SimMetalHost connection and the app had the map notice with Retry present; log: ${crash.trim()}` }
}
