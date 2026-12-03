// platform/species-lists.browser.ts: Web species user-lists store (Phase 3 N2, 2.1-Q131, 2.1-Q102).
// Persists favorites and recently viewed species under `canopi:web-app-data:v4:species` via `BrowserStorage`,
// deduped and capped at 50 entries per list.

import { readSpeciesListRecord, type BrowserStorage, type SpeciesListEntry } from './browser-record'
import type { SpeciesListsStorePort } from './species-lists'
import { requireStoreFloor } from './store-chain'

const SPECIES_LIST_RECORD_KEY = 'canopi:web-app-data:v4:species'
const SPECIES_LIST_CAP = 50

function readLists(storage: BrowserStorage): { favorites: SpeciesListEntry[]; recentlyViewed: SpeciesListEntry[] } {
  const read = readSpeciesListRecord(storage)
  if (read.state === 'current' || read.state === 'newer') {
    return {
      favorites: [...read.record.favorites],
      recentlyViewed: [...read.record.recently_viewed],
    }
  }
  return { favorites: [], recentlyViewed: [] }
}

function writeLists(
  storage: BrowserStorage,
  favorites: readonly SpeciesListEntry[],
  recentlyViewed: readonly SpeciesListEntry[],
): void {
  storage.setItem(
    SPECIES_LIST_RECORD_KEY,
    JSON.stringify({
      version: requireStoreFloor('web_species_lists').current,
      favorites: favorites.slice(0, SPECIES_LIST_CAP),
      recently_viewed: recentlyViewed.slice(0, SPECIES_LIST_CAP),
    }),
  )
}

/** Creates a Web species user-lists store (favorites + recently viewed) over `storage`. */
export function createBrowserSpeciesListsStore(
  storage: BrowserStorage,
  now: () => string = () => new Date().toISOString(),
): SpeciesListsStorePort {
  return {
    async listFavorites(): Promise<SpeciesListEntry[]> {
      return readLists(storage).favorites
    },

    async toggleFavorite(canonicalName: string): Promise<boolean> {
      const { favorites, recentlyViewed } = readLists(storage)
      const existingIndex = favorites.findIndex((entry) => entry.canonical_name === canonicalName)
      if (existingIndex >= 0) {
        favorites.splice(existingIndex, 1)
        writeLists(storage, favorites, recentlyViewed)
        return false
      }
      favorites.unshift({ canonical_name: canonicalName, at: now() })
      writeLists(storage, favorites, recentlyViewed)
      return true
    },

    async listRecentlyViewed(limit = SPECIES_LIST_CAP): Promise<SpeciesListEntry[]> {
      return readLists(storage).recentlyViewed.slice(0, Math.max(0, limit))
    },

    async recordRecentlyViewed(canonicalName: string): Promise<SpeciesListEntry[]> {
      const { favorites, recentlyViewed } = readLists(storage)
      const deduped = recentlyViewed.filter((entry) => entry.canonical_name !== canonicalName)
      const next = [{ canonical_name: canonicalName, at: now() }, ...deduped].slice(0, SPECIES_LIST_CAP)
      writeLists(storage, favorites, next)
      return next
    },
  }
}
