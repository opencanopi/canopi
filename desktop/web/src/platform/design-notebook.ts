// platform/design-notebook.ts: L1 neutral Design Notebook store port keyed by Design home (Phase 3 N2, ED-06).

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
}
