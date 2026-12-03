// platform/saved-stamps.browser.ts: Browser saved-stamp library store (Phase 3 N2, 2.1-M88, contracts §11).
// Owns library order on Web: new rows take max(sort_order) + 1, reorder persists contiguous 0..n-1 positions,
// and restore(row, beforeId?) puts a deleted row back whole before the item that followed it (or at the end).

import type { SavedObjectStamp } from '../types/saved-object-stamps'
import { createUuid } from '../utils/ids'
import type { BrowserStorage } from './browser-record'
import type { SavedStampStorePort } from './saved-stamps'

const SAVED_STAMPS_RECORD_KEY = 'canopi:web-app-data:v4:stamps'
const SAVED_STAMPS_RECORD_VERSION = 1

interface StoredStampsRecord {
  readonly version: number
  readonly items: readonly SavedObjectStamp[]
}

function readRows(storage: BrowserStorage): SavedObjectStamp[] {
  const raw = storage.getItem(SAVED_STAMPS_RECORD_KEY)
  if (raw === null) return []
  try {
    const parsed = JSON.parse(raw) as Partial<StoredStampsRecord>
    if (typeof parsed !== 'object' || parsed === null || !Array.isArray(parsed.items)) return []
    return [...parsed.items].sort((left, right) => left.sort_order - right.sort_order)
  } catch {
    // Unreadable storage payload: treat as empty rather than crashing the library.
    return []
  }
}

function writeRows(storage: BrowserStorage, rows: readonly SavedObjectStamp[]): SavedObjectStamp[] {
  const reindexed = rows.map((row, index) => ({ ...row, sort_order: index }))
  const record: StoredStampsRecord = { version: SAVED_STAMPS_RECORD_VERSION, items: reindexed }
  storage.setItem(SAVED_STAMPS_RECORD_KEY, JSON.stringify(record))
  return reindexed
}

/** Creates a Web saved-stamp store over `storage` (e.g. `legacyStorageBridge` in `editions/web/boot.ts`). */
export function createBrowserSavedStampStore(
  storage: BrowserStorage,
  now: () => string = () => new Date().toISOString(),
  nextId: () => string = createUuid,
): SavedStampStorePort {
  return {
    async list(): Promise<SavedObjectStamp[]> {
      return readRows(storage)
    },

    async create(name: string, payloadJson: string): Promise<SavedObjectStamp> {
      const rows = readRows(storage)
      const maxOrder = rows.reduce((max, row) => Math.max(max, row.sort_order), -1)
      const timestamp = now()
      const created: SavedObjectStamp = {
        id: nextId(),
        name,
        payload_json: payloadJson,
        sort_order: maxOrder + 1,
        created_at: timestamp,
        updated_at: timestamp,
      }
      const next = [...rows, created]
      const record: StoredStampsRecord = { version: SAVED_STAMPS_RECORD_VERSION, items: next }
      storage.setItem(SAVED_STAMPS_RECORD_KEY, JSON.stringify(record))
      return created
    },

    async rename(id: string, name: string): Promise<SavedObjectStamp | null> {
      const rows = readRows(storage)
      const index = rows.findIndex((row) => row.id === id)
      if (index < 0) return null
      const updated: SavedObjectStamp = { ...rows[index]!, name, updated_at: now() }
      rows[index] = updated
      writeRows(storage, rows)
      return updated
    },

    async remove(id: string): Promise<boolean> {
      const rows = readRows(storage)
      const next = rows.filter((row) => row.id !== id)
      if (next.length === rows.length) return false
      writeRows(storage, next)
      return true
    },

    async reorder(orderedIds: readonly string[]): Promise<SavedObjectStamp[]> {
      const rows = readRows(storage)
      const byId = new Map(rows.map((row) => [row.id, row]))
      const reordered: SavedObjectStamp[] = []
      const seen = new Set<string>()
      for (const id of orderedIds) {
        const row = byId.get(id)
        if (row && !seen.has(id)) {
          reordered.push(row)
          seen.add(id)
        }
      }
      for (const row of rows) {
        if (!seen.has(row.id)) reordered.push(row)
      }
      return writeRows(storage, reordered)
    },

    async restore(row: SavedObjectStamp, beforeId?: string | null): Promise<SavedObjectStamp[]> {
      const rows = readRows(storage).filter((existing) => existing.id !== row.id)
      const insertAt = beforeId ? rows.findIndex((existing) => existing.id === beforeId) : -1
      if (insertAt >= 0) {
        rows.splice(insertAt, 0, row)
      } else {
        rows.push(row)
      }
      return writeRows(storage, rows)
    },
  }
}
