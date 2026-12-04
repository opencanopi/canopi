// platform/design-notebook.ts: L1 neutral Design Notebook store port keyed by Design home (Phase 3 N2, ED-06).

import type {
  CanopiFile,
  DesignNotebookSection,
  DesignNotebookSnapshot,
  DesignSummary,
} from '../types/design'

export interface DesignNotebookEntry {
  readonly homeKey: string
  readonly name: string
  readonly notes: string
  readonly createdAt: string
  readonly updatedAt: string
}

export interface DesignNotebookStorePort {
  list(): Promise<DesignNotebookEntry[]>
  getByHomeKey(homeKey: string): Promise<DesignNotebookEntry | null>
  put(entry: { readonly homeKey: string; readonly name: string; readonly notes?: string }): Promise<DesignNotebookEntry>
  remove(homeKey: string): Promise<boolean>
  loadSnapshot(): Promise<DesignNotebookSnapshot>
  loadRecentDesigns(): Promise<DesignSummary[]>
  addDesignReference(path: string, design: CanopiFile): Promise<void>
  removeEntry(path: string): Promise<void>
  createSection(name: string): Promise<DesignNotebookSection>
  renameSection(sectionId: string, name: string): Promise<void>
  deleteSection(sectionId: string): Promise<void>
  moveEntryToSection(path: string, sectionId: string | null): Promise<void>
  reorderSections(sectionIds: string[]): Promise<void>
  reorderEntries(paths: string[]): Promise<void>
  relocateEntry(path: string, sectionId: string | null, paths: string[]): Promise<void>
}
