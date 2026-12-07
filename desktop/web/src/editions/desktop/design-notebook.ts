import {
  addDesignReferenceToNotebook,
  createNotebookSection,
  deleteNotebookSection,
  getDesignNotebook,
  getRecentFiles,
  moveDesignReferenceToSection,
  relocateDesignReference,
  removeDesignReference,
  renameNotebookSection,
  reorderDesignReferences,
  reorderNotebookSections,
} from '../../ipc/design'
import type { DesignNotebookStorePort } from '../../platform/design-notebook'

export function createDesktopDesignNotebookStore(): DesignNotebookStorePort {
  return {
    loadSnapshot: getDesignNotebook,
    loadRecentDesigns: getRecentFiles,
    addDesignReference: addDesignReferenceToNotebook,
    createSection: createNotebookSection,
    renameSection: renameNotebookSection,
    deleteSection: deleteNotebookSection,
    moveEntryToSection: moveDesignReferenceToSection,
    removeEntry: removeDesignReference,
    reorderSections: reorderNotebookSections,
    reorderEntries: reorderDesignReferences,
    relocateEntry: relocateDesignReference,
  }
}
