import { invokeTyped, mintOperationId } from './transport'
import { listen } from '@tauri-apps/api/event'

/**
 * The Design file a launch asked Canopi to open (`host::launch::PendingOpen`, 2.1-M214): an absolute path, and whether
 * the launch named several files, of which only this first one opens (2.1-Q228).
 */
import type { FileGrantId } from '../generated/contracts'
import { reportFailure } from '../failures/report'

interface PendingOpen {
  readonly path: string
  readonly several: boolean
  readonly grant?: FileGrantId
  readonly display_name?: string
  readonly recent_id?: string
}

/** The event a later launch with a file emits; it carries nothing, the slot is pulled. */
const PENDING_OPEN_EVENT = 'launch:pending-open'

/** Takes the pending launch file, once: the pull empties the slot. */
export async function takePendingOpen(): Promise<PendingOpen | null> {
  return invokeTyped('take_pending_open', undefined, mintOperationId('s'))
}

/**
 * Calls `onPending` each time a later launch leaves a file in the slot, and once when the listener is set up, so a
 * launch that arrived while it was being set up is still pulled; returns the unsubscribe. A listener that cannot be set
 * up is logged.
 */
export function subscribePendingOpen(onPending: () => void): () => void {
  const listening = listen(PENDING_OPEN_EVENT, () => onPending()).then(
    (unlisten) => {
      onPending()
      return unlisten
    },
    (error: unknown) => {
      reportFailure(error, { shown: 'none', source: 'launch', echo: ['The launch file listener could not be set up:', error] })
      return null
    },
  )
  return () => {
    void listening.then((unlisten) => unlisten?.())
  }
}
