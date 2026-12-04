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
import type { DesignNotebookEntry, DesignNotebookStorePort } from '../../platform/design-notebook'

export function createDesktopDesignNotebookStore(): DesignNotebookStorePort {
  return {
    async list(): Promise<DesignNotebookEntry[]> {
      const snapshot = await getDesignNotebook()
      return snapshot.entries.map((entry) => ({
        homeKey: entry.grant ?? entry.path,
        name: entry.name,
        notes: '',
        createdAt: entry.updated_at,
        updatedAt: entry.updated_at,
      }))
    },
    async getByHomeKey(homeKey: string): Promise<DesignNotebookEntry | null> {
      const entries = await this.list()
      return entries.find((entry) => entry.homeKey === homeKey) ?? null
    },
    async put(entry): Promise<DesignNotebookEntry> {
      const now = new Date().toISOString()
      return {
        homeKey: entry.homeKey,
        name: entry.name,
        notes: entry.notes ?? '',
        createdAt: now,
        updatedAt: now,
      }
    },
    async remove(homeKey: string): Promise<boolean> {
      await removeDesignReference(homeKey)
      return true
    },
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
