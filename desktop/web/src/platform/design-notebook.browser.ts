// platform/design-notebook.browser.ts: Web Design Notebook store keyed by Design home (Phase 3 N2, ED-06).
// Persists entries under `canopi:web-app-data:v4:notebook` via `BrowserStorage` so a Draft added to the
// Notebook on Web reopens by its Design home key across reloads.

import type { BrowserStorage } from './browser-record'
import type { DesignNotebookEntry, DesignNotebookStorePort } from './design-notebook'
import type { DesignNotebookSection } from '../types/design'

const DESIGN_NOTEBOOK_RECORD_KEY = 'canopi:web-app-data:v4:notebook'
const DESIGN_NOTEBOOK_RECORD_VERSION = 1

interface StoredNotebookEntry extends DesignNotebookEntry {
  readonly sectionId?: string | null
  readonly sortOrder?: number
}

interface StoredNotebookRecord {
  readonly version: number
  readonly entries: readonly StoredNotebookEntry[]
  readonly sections?: readonly DesignNotebookSection[]
}

function readRecord(storage: BrowserStorage): { entries: StoredNotebookEntry[]; sections: DesignNotebookSection[] } {
  const raw = storage.getItem(DESIGN_NOTEBOOK_RECORD_KEY)
  if (raw === null) return { entries: [], sections: [] }
  try {
    const parsed = JSON.parse(raw) as Partial<StoredNotebookRecord>
    if (typeof parsed !== 'object' || parsed === null || !Array.isArray(parsed.entries)) {
      return { entries: [], sections: [] }
    }
    const sections = Array.isArray(parsed.sections) ? [...parsed.sections] : []
    return { entries: [...parsed.entries], sections }
  } catch {
    // Unreadable storage payload: return empty list rather than crashing the Notebook.
    return { entries: [], sections: [] }
  }
}

function writeRecord(
  storage: BrowserStorage,
  entries: readonly StoredNotebookEntry[],
  sections: readonly DesignNotebookSection[],
): void {
  const record: StoredNotebookRecord = { version: DESIGN_NOTEBOOK_RECORD_VERSION, entries, sections }
  storage.setItem(DESIGN_NOTEBOOK_RECORD_KEY, JSON.stringify(record))
}

function nextSectionId(sections: readonly DesignNotebookSection[]): string {
  const existing = new Set(sections.map((s) => s.id))
  let n = sections.length + 1
  while (existing.has(`section-${n}`)) n += 1
  return `section-${n}`
}

/** Creates a Web Design Notebook store keyed by Design home over `storage`. */
export function createBrowserDesignNotebookStore(
  storage: BrowserStorage,
  now: () => string = () => new Date().toISOString(),
): DesignNotebookStorePort {
  return {
    async list(): Promise<DesignNotebookEntry[]> {
      return readRecord(storage).entries
    },

    async getByHomeKey(homeKey: string): Promise<DesignNotebookEntry | null> {
      return readRecord(storage).entries.find((entry) => entry.homeKey === homeKey) ?? null
    },

    async put(input: { readonly homeKey: string; readonly name: string; readonly notes?: string }): Promise<DesignNotebookEntry> {
      const { entries, sections } = readRecord(storage)
      const timestamp = now()
      const existingIndex = entries.findIndex((entry) => entry.homeKey === input.homeKey)
      const existing = existingIndex >= 0 ? entries[existingIndex] : undefined
      const saved: StoredNotebookEntry = {
        homeKey: input.homeKey,
        name: input.name,
        notes: input.notes ?? existing?.notes ?? '',
        createdAt: existing?.createdAt ?? timestamp,
        updatedAt: timestamp,
        ...(existing?.sectionId !== undefined ? { sectionId: existing.sectionId } : {}),
      }
      if (existingIndex >= 0) entries.splice(existingIndex, 1)
      entries.unshift(saved)
      writeRecord(storage, entries, sections)
      return saved
    },

    async remove(homeKey: string): Promise<boolean> {
      const { entries, sections } = readRecord(storage)
      const next = entries.filter((entry) => entry.homeKey !== homeKey)
      if (next.length === entries.length) return false
      writeRecord(storage, next, sections)
      return true
    },

    async loadSnapshot() {
      const { entries, sections } = readRecord(storage)
      return {
        entries: entries.map((entry, index) => ({
          path: entry.homeKey,
          grant: entry.homeKey,
          name: entry.name,
          plant_count: 0,
          section_id: entry.sectionId ?? null,
          sort_order: entry.sortOrder ?? index,
          created_at: entry.createdAt,
          updated_at: entry.updatedAt,
          recent_id: null,
        })),
        sections: sections.map((section, index) => ({
          id: section.id,
          name: section.name,
          sort_order: index,
          created_at: section.created_at,
          updated_at: section.updated_at,
        })),
      }
    },

    async loadRecentDesigns() {
      return []
    },

    async addDesignReference(path: string, design) {
      await this.put({ homeKey: path, name: design.name || path })
    },

    async removeEntry(path: string) {
      await this.remove(path)
    },

    async createSection(name: string): Promise<DesignNotebookSection> {
      const trimmed = name.trim()
      if (!trimmed) throw new Error('Section name cannot be empty')
      const { entries, sections } = readRecord(storage)
      const timestamp = now()
      const created: DesignNotebookSection = {
        id: nextSectionId(sections),
        name: trimmed,
        sort_order: sections.length,
        created_at: timestamp,
        updated_at: timestamp,
      }
      sections.push(created)
      writeRecord(storage, entries, sections)
      return created
    },

    async renameSection(sectionId: string, name: string): Promise<void> {
      const trimmed = name.trim()
      if (!trimmed) throw new Error('Section name cannot be empty')
      const { entries, sections } = readRecord(storage)
      const timestamp = now()
      const next = sections.map((s) => (s.id === sectionId ? { ...s, name: trimmed, updated_at: timestamp } : s))
      writeRecord(storage, entries, next)
    },

    async deleteSection(sectionId: string): Promise<void> {
      const { entries, sections } = readRecord(storage)
      const nextSections = sections
        .filter((s) => s.id !== sectionId)
        .map((s, index) => ({ ...s, sort_order: index }))
      const nextEntries = entries.map((entry) =>
        entry.sectionId === sectionId ? { ...entry, sectionId: null } : entry,
      )
      writeRecord(storage, nextEntries, nextSections)
    },

    async moveEntryToSection(path: string, sectionId: string | null): Promise<void> {
      const { entries, sections } = readRecord(storage)
      const nextEntries = entries.map((entry) =>
        entry.homeKey === path ? { ...entry, sectionId } : entry,
      )
      writeRecord(storage, nextEntries, sections)
    },

    async reorderSections(sectionIds: string[]): Promise<void> {
      const { entries, sections } = readRecord(storage)
      const byId = new Map(sections.map((s) => [s.id, s]))
      const ordered: DesignNotebookSection[] = []
      const seen = new Set<string>()
      for (const id of sectionIds) {
        const s = byId.get(id)
        if (s && !seen.has(id)) {
          ordered.push({ ...s, sort_order: ordered.length })
          seen.add(id)
        }
      }
      for (const s of sections) {
        if (!seen.has(s.id)) {
          ordered.push({ ...s, sort_order: ordered.length })
        }
      }
      writeRecord(storage, entries, ordered)
    },

    async reorderEntries(paths: string[]): Promise<void> {
      const { entries, sections } = readRecord(storage)
      const byKey = new Map(entries.map((e) => [e.homeKey, e]))
      const ordered: StoredNotebookEntry[] = []
      const seen = new Set<string>()
      for (const path of paths) {
        const e = byKey.get(path)
        if (e && !seen.has(path)) {
          ordered.push({ ...e, sortOrder: ordered.length })
          seen.add(path)
        }
      }
      for (const e of entries) {
        if (!seen.has(e.homeKey)) {
          ordered.push({ ...e, sortOrder: ordered.length })
        }
      }
      writeRecord(storage, ordered, sections)
    },

    async relocateEntry(path: string, sectionId: string | null, paths: string[]): Promise<void> {
      await this.moveEntryToSection(path, sectionId)
      await this.reorderEntries(paths)
    },
  }
}
