// platform/species-lists.ts: L1 neutral species user-lists port (Phase 3 N2, 2.1-Q131, 2.1-Q102).
import type { SpeciesListEntry } from './browser-record'

export interface SpeciesListsStorePort {
  listFavorites(): Promise<SpeciesListEntry[]>
  toggleFavorite(canonicalName: string): Promise<boolean>
  listRecentlyViewed(limit?: number): Promise<SpeciesListEntry[]>
  recordRecentlyViewed(canonicalName: string): Promise<SpeciesListEntry[]>
}
