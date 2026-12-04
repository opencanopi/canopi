import {
  createSavedObjectStamp,
  deleteSavedObjectStamp,
  exportSavedObjectStampCanopiFile,
  getSavedObjectStamps,
  importSavedObjectStampCanopiFile,
  renameSavedObjectStamp,
  reorderSavedObjectStamps,
  restoreSavedObjectStamp,
} from '../../ipc/saved-object-stamps'
import type { SavedStampStorePort } from '../../platform/saved-stamps'

export function createDesktopSavedStampStore(): SavedStampStorePort {
  return {
    list: getSavedObjectStamps,
    create: createSavedObjectStamp,
    rename: renameSavedObjectStamp,
    remove: deleteSavedObjectStamp,
    reorder: (orderedIds) => reorderSavedObjectStamps([...orderedIds]),
    restore: async (row) => {
      await restoreSavedObjectStamp(row)
      return getSavedObjectStamps()
    },
    exportCanopiFile: (content, defaultName) =>
      exportSavedObjectStampCanopiFile(content as never, defaultName),
    importCanopiFile: importSavedObjectStampCanopiFile,
  }
}
