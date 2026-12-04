import { getLiveSessionCore } from '../document-session/live-core'
import { designSessionStore } from '../document-session/store'
import { placeStampThroughCore, savedObjectStampWorkbench } from '../saved-object-stamps'
import type { AppCanvasRuntimeAdapterDeps } from './app-adapter'

export function createSharedCanvasRuntimeSavedObjectStamps(): Pick<
  AppCanvasRuntimeAdapterDeps,
  'savedObjectStamps' | 'placeSavedStamp'
> {
  return {
    savedObjectStamps: {
      saveCurrentSelection: (capture) => savedObjectStampWorkbench.saveSelection({
        ...capture,
        design: capture.design !== undefined ? capture.design : designSessionStore.currentDesign.peek(),
      }),
    },
    placeSavedStamp: (stamp, applyScene) => {
      const core = getLiveSessionCore()
      if (!core) return false
      return placeStampThroughCore(core, stamp, () => applyScene()) !== null
    },
  }
}
