// editions/web/service-worker-registration.ts: Web Edition registration and lifecycle bridge for `canopi-sw.js`
// (ADR 0029, 2.1-Q116). Wires `navigator.serviceWorker.register`, `keep_catalog` toggle, waiting-worker `Reload`
// (`SKIP_WAITING`), and kill-switch rollback.

import { CANOPI_VERSION } from '../../app/about/metadata'
import type { CanopiSwMessage } from './canopi-sw'
import { createServiceWorkerRuntime } from './service-worker-primitives'

interface ServiceWorkerLike {
  postMessage(message: unknown): void
  state?: string
  addEventListener?(type: string, listener: () => void): void
}

interface ServiceWorkerRegistrationLike {
  readonly active?: ServiceWorkerLike | null
  readonly waiting?: ServiceWorkerLike | null
  readonly installing?: ServiceWorkerLike | null
  addEventListener?(type: string, listener: () => void): void
  update?(): Promise<void>
}

interface ServiceWorkerContainerLike {
  register(scriptUrl: string, options?: { readonly scope?: string }): Promise<ServiceWorkerRegistrationLike>
  readonly controller?: ServiceWorkerLike | null
  addEventListener?(type: string, listener: () => void): void
}

interface WebServiceWorkerController {
  register(): Promise<ServiceWorkerRegistrationLike | null>
  setKeepCatalog(enabled: boolean): void
  isKeepCatalogEnabled(): boolean
  waitingRelease(): string | null
  requestReload(): boolean
  activateKillSwitch(): void
  isKillSwitchActive(): boolean
}

interface WebServiceWorkerOptions {
  readonly container?: ServiceWorkerContainerLike | null
  readonly scriptUrl?: string
  readonly scope?: string
  readonly releaseId?: string
  readonly onWaitingChange?: (waitingRelease: string | null) => void
  readonly onControllerChange?: () => void
}

export function createWebServiceWorkerController(
  options: WebServiceWorkerOptions = {},
): WebServiceWorkerController {
  const runtime = createServiceWorkerRuntime()
  const releaseId = options.releaseId ?? CANOPI_VERSION
  const baseUrl = import.meta.env?.BASE_URL ?? '/'
  const defaultSwPath = typeof __CANOPI_SW_PATH__ === 'string' ? __CANOPI_SW_PATH__ : 'assets/canopi-sw.js'
  const scriptUrl = options.scriptUrl ?? `${baseUrl}${defaultSwPath}`
  const scope = options.scope ?? `${baseUrl}assets/`
  let registration: ServiceWorkerRegistrationLike | null = null
  let controllerListenerAttached = false

  function getContainer(): ServiceWorkerContainerLike | null {
    if (options.container !== undefined) return options.container
    if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return null
    return navigator.serviceWorker as unknown as ServiceWorkerContainerLike
  }

  function postToWorkers(message: CanopiSwMessage): void {
    registration?.active?.postMessage(message)
    registration?.waiting?.postMessage(message)
    getContainer()?.controller?.postMessage(message)
  }

  function trackWaiting(worker: ServiceWorkerLike | null | undefined): void {
    if (!worker) return
    runtime.onWaitingWorker(releaseId, () => {
      worker.postMessage({ type: 'SKIP_WAITING' })
    })
    options.onWaitingChange?.(runtime.waitingRelease())
  }

  return {
    async register(): Promise<ServiceWorkerRegistrationLike | null> {
      const container = getContainer()
      if (!container) return null
      try {
        const reg = await container.register(scriptUrl, { scope })
        registration = reg
        if (reg.waiting) trackWaiting(reg.waiting)
        reg.addEventListener?.('updatefound', () => {
          const installing = reg.installing
          installing?.addEventListener?.('statechange', () => {
            if (installing.state === 'installed' && container.controller) {
              trackWaiting(reg.waiting ?? installing)
            }
          })
        })
        if (!controllerListenerAttached) {
          controllerListenerAttached = true
          container.addEventListener?.('controllerchange', () => {
            options.onControllerChange?.()
          })
        }
        return reg
      } catch { // Service worker registration is best-effort (private mode, insecure origin, or blocked).
        return null
      }
    },

    setKeepCatalog(enabled: boolean): void {
      runtime.setKeepCatalog(enabled)
      postToWorkers({ type: 'SET_KEEP_CATALOG', enabled })
    },

    isKeepCatalogEnabled(): boolean {
      return runtime.isKeepCatalogEnabled()
    },

    waitingRelease(): string | null {
      return runtime.waitingRelease()
    },

    requestReload(): boolean {
      const triggered = runtime.requestReload()
      if (triggered) options.onWaitingChange?.(null)
      return triggered
    },

    activateKillSwitch(): void {
      runtime.activateKillSwitch(releaseId)
      postToWorkers({ type: 'KILL_SWITCH' })
    },

    isKillSwitchActive(): boolean {
      return runtime.isKillSwitchActive()
    },
  }
}
