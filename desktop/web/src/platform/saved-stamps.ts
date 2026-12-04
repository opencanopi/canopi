// platform/saved-stamps.ts: L1 neutral saved-stamp library port (Phase 3 N2, 2.1-M88, contracts §11).
import type { SavedObjectStamp } from '../types/saved-object-stamps'

export interface SavedStampStorePort {
  list(): Promise<SavedObjectStamp[]>
  create(name: string, payloadJson: string): Promise<SavedObjectStamp>
  rename(id: string, name: string): Promise<SavedObjectStamp | null>
  remove(id: string): Promise<boolean>
  reorder(orderedIds: readonly string[]): Promise<SavedObjectStamp[]>
  restore(row: SavedObjectStamp, beforeId?: string | null): Promise<SavedObjectStamp[]>
  exportCanopiFile?(content: unknown, defaultName: string): Promise<string>
  importCanopiFile?(): Promise<unknown>
}
