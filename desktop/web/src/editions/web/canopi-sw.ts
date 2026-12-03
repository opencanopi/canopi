// editions/web/canopi-sw.ts: live `canopi-sw` service worker entry for Web Edition (ADR 0029, 2.1-Q116).

import { attachCanopiServiceWorker, type CanopiSwMessage, type CanopiSwScope } from './service-worker-primitives'

export type { CanopiSwMessage }

if (typeof globalThis !== 'undefined' && 'clients' in globalThis && 'skipWaiting' in globalThis) {
  const version = typeof __CANOPI_APP_VERSION__ === 'string' ? __CANOPI_APP_VERSION__ : '0.0.0'
  attachCanopiServiceWorker(globalThis as unknown as CanopiSwScope, version)
}
