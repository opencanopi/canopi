import { describe, expect, it, vi } from 'vitest'
import { createWebServiceWorkerController } from './service-worker-registration'

describe('Web service worker registration & lifecycle controller (ADR 0029, 2.1-Q116)', () => {
  it('registers canopi-sw.js, tracks waiting worker for Reload, and forwards keep_catalog and kill-switch', async () => {
    const activePost = vi.fn()
    const waitingPost = vi.fn()
    const controllerPost = vi.fn()
    const onWaitingChange = vi.fn()
    const onControllerChange = vi.fn()
    const containerListeners = new Map<string, () => void>()

    const registration = {
      active: { postMessage: activePost },
      waiting: { postMessage: waitingPost },
      addEventListener: vi.fn(),
    }
    const register = vi.fn(async () => registration)
    const container = {
      register,
      controller: { postMessage: controllerPost },
      addEventListener: (type: string, listener: () => void) => {
        containerListeners.set(type, listener)
      },
    }

    const controller = createWebServiceWorkerController({
      container,
      scriptUrl: '/canopi-sw.js',
      scope: '/',
      releaseId: '2.1.1',
      onWaitingChange,
      onControllerChange,
    })

    const reg = await controller.register()
    expect(reg).toBe(registration)
    expect(register).toHaveBeenCalledWith('/canopi-sw.js', { scope: '/' })
    expect(controller.waitingRelease()).toBe('2.1.1')
    expect(onWaitingChange).toHaveBeenCalledWith('2.1.1')

    expect(controller.requestReload()).toBe(true)
    expect(waitingPost).toHaveBeenCalledWith({ type: 'SKIP_WAITING' })
    expect(controller.waitingRelease()).toBeNull()

    containerListeners.get('controllerchange')?.()
    expect(onControllerChange).toHaveBeenCalledTimes(1)

    controller.setKeepCatalog(false)
    expect(controller.isKeepCatalogEnabled()).toBe(false)
    expect(activePost).toHaveBeenCalledWith({ type: 'SET_KEEP_CATALOG', enabled: false })
    expect(controllerPost).toHaveBeenCalledWith({ type: 'SET_KEEP_CATALOG', enabled: false })

    controller.activateKillSwitch()
    expect(controller.isKillSwitchActive()).toBe(true)
    expect(activePost).toHaveBeenCalledWith({ type: 'KILL_SWITCH' })
  })

  it('returns null when serviceWorker is unavailable or registration fails', async () => {
    const unavailable = createWebServiceWorkerController({ container: null })
    expect(await unavailable.register()).toBeNull()

    const failing = createWebServiceWorkerController({
      container: {
        register: async () => { throw new Error('blocked') },
      },
    })
    expect(await failing.register()).toBeNull()
  })
})
