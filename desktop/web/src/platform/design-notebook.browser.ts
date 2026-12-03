// platform/design-notebook.browser.ts: Web Design Notebook store keyed by Design home (Phase 3 N2, ED-06).
// Persists entries under `canopi:web-app-data:v4:notebook` via `BrowserStorage` so a Draft added to the
// Notebook on Web reopens by its Design home key across reloads.

import type { BrowserStorage } from './browser-record'
import type { DesignNotebookEntry, DesignNotebookStorePort } from './design-notebook'

const DESIGN_NOTEBOOK_RECORD_KEY = 'canopi:web-app-data:v4:notebook'
const DESIGN_NOTEBOOK_RECORD_VERSION = 1

interface StoredNotebookRecord {
  readonly version: number
  readonly entries: readonly DesignNotebookEntry[]
}

function readEntries(storage: BrowserStorage): DesignNotebookEntry[] {
  const raw = storage.getItem(DESIGN_NOTEBOOK_RECORD_KEY)
  if (raw === null) return []
  try {
    const parsed = JSON.parse(raw) as Partial<StoredNotebookRecord>
    if (typeof parsed !== 'object' || parsed === null || !Array.isArray(parsed.entries)) return []
    return [...parsed.entries]
  } catch {
    // Unreadable storage payload: return empty list rather than crashing the Notebook.
    return []
  }
}

function writeEntries(storage: BrowserStorage, entries: readonly DesignNotebookEntry[]): void {
  const record: StoredNotebookRecord = { version: DESIGN_NOTEBOOK_RECORD_VERSION, entries }
  storage.setItem(DESIGN_NOTEBOOK_RECORD_KEY, JSON.stringify(record))
}

/** Creates a Web Design Notebook store keyed by Design home over `storage`. */
export function createBrowserDesignNotebookStore(
  storage: BrowserStorage,
  now: () => string = () => new Date().toISOString(),
): DesignNotebookStorePort {
  return {
    async list(): Promise<DesignNotebookEntry[]> {
      return readEntries(storage)
    },

    async getByHomeKey(homeKey: string): Promise<DesignNotebookEntry | null> {
      return readEntries(storage).find((entry) => entry.homeKey === homeKey) ?? null
    },

    async put(input: { readonly homeKey: string; readonly name: string; readonly notes?: string }): Promise<DesignNotebookEntry> {
      const entries = readEntries(storage)
      const timestamp = now()
      const existingIndex = entries.findIndex((entry) => entry.homeKey === input.homeKey)
      const existing = existingIndex >= 0 ? entries[existingIndex] : undefined
      const saved: DesignNotebookEntry = {
        homeKey: input.homeKey,
        name: input.name,
        notes: input.notes ?? existing?.notes ?? '',
        createdAt: existing?.createdAt ?? timestamp,
        updatedAt: timestamp,
      }
      if (existingIndex >= 0) entries.splice(existingIndex, 1)
      entries.unshift(saved)
      writeEntries(storage, entries)
      return saved
    },

    async remove(homeKey: string): Promise<boolean> {
      const entries = readEntries(storage)
      const next = entries.filter((entry) => entry.homeKey !== homeKey)
      if (next.length === entries.length) return false
      writeEntries(storage, next)
      return true
    },
  }
}
