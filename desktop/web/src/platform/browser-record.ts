// platform/browser-record.ts: Owner of browser Web Storage records (`web-storage-only-in-adapters`, ADR 0028,
// contracts §11 "Browser records", §18 F10; Step 2.0.4 R3 & Phase 3 N2; canopi-f47t.52.272). Invariant: raw
// `localStorage` and `sessionStorage` access belongs here (outside the named theme/pending-write exceptions); its reads
// and writes take the `BrowserStorage` their caller passes and map `QuotaExceededError` to `quota_refused{store}`.

import { admitStoreVersion, type StoreFloor } from '../generated/store-chain'
import { requireStoreFloor } from './store-chain'

/** The 2.1 Web settings record's key; the 2.0 record stays under the v3 key for 2.0 tabs (ADR 0026 Rollback). */
export const SETTINGS_RECORD_KEY = 'canopi:web-app-data:v4:settings'
/** The 2.1 Web species-list record's key (favourites and recently viewed, contracts §19 ED-25). */
const SPECIES_LIST_RECORD_KEY = 'canopi:web-app-data:v4:species'
/** At most this many entries in each species list. */
const SPECIES_LIST_CAP = 50

/** The part of Web Storage a record reads and writes; a test passes its own. */
export interface BrowserStorage {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

/**
 * A read of a versioned record: none stored, the frozen version, a later version (read for the fields this release
 * knows, never written or moved aside), or unreadable (not JSON, no object, no version this key can hold).
 */
export type RecordRead<T> =
  | { readonly state: 'absent' }
  | { readonly state: 'current', readonly record: T }
  | { readonly state: 'newer', readonly version: number, readonly record: T }
  | { readonly state: 'unreadable', readonly raw: string }

/** One entry of a species list: the species and when it was starred or viewed (an ISO 8601 instant). */
export interface SpeciesListEntry {
  readonly canonical_name: string
  readonly at: string
}

/** The species-list record's known fields; a list that does not read is empty, and a bad entry is left out. */
export interface SpeciesListRecord {
  readonly version: number
  readonly favorites: readonly SpeciesListEntry[]
  readonly recently_viewed: readonly SpeciesListEntry[]
}

/**
 * The settings record 2 as stored: its fields beside a top-level `version`, for the settings field table to apply
 * field by field (`platform/settings.browser.ts`); this reads it, never a field's meaning.
 */
export type SettingsRecord = Readonly<Record<string, unknown>> & { readonly version: number }

/** Reads the 2.1 settings record; writes nothing. */
export function readSettingsRecord(storage: BrowserStorage): RecordRead<SettingsRecord> {
  return readVersioned(storage, requireStoreFloor('settings'), SETTINGS_RECORD_KEY, (value, version) => ({ ...value, version }))
}

/** Thrown when Web Storage rejects a write with `QuotaExceededError` (contracts §11 `quota_refused{store}`). */
class QuotaRefusedError extends Error {
  readonly kind = 'quota_refused' as const
  readonly store: string

  constructor(store: string, cause?: unknown) {
    super(`Browser storage quota exceeded for store "${store}"`, cause !== undefined ? { cause } : undefined)
    this.name = 'QuotaRefusedError'
    this.store = store
  }
}

/** True when `error` is a browser `QuotaExceededError` (Chromium, WebKit, Firefox). */
function isQuotaExceededError(error: unknown): boolean {
  if (typeof error !== 'object' || error === null) return false
  const { name, code } = error as { name?: unknown; code?: unknown }
  return name === 'QuotaExceededError'
    || name === 'NS_ERROR_DOM_QUOTA_REACHED'
    || code === 22
    || code === 1014
}

/** Writes a JSON payload to Web Storage, mapping `QuotaExceededError` to `QuotaRefusedError`. */
function writeStorageItem(storage: BrowserStorage, key: string, store: string, payload: string): void {
  try {
    storage.setItem(key, payload)
  } catch (error) {
    if (isQuotaExceededError(error)) throw new QuotaRefusedError(store, error)
    throw error
  }
}

/** Writes the 2.1 settings record (version 2) under its dedicated v4 key (ADR 0026, 2.1-Q83). */
export function writeSettingsRecord(storage: BrowserStorage, record: Readonly<Record<string, unknown>>): void {
  writeStorageItem(
    storage,
    SETTINGS_RECORD_KEY,
    'settings',
    JSON.stringify({ ...record, version: requireStoreFloor('settings').current }),
  )
}

/** Reads the 2.1 species-list record; writes nothing. */
export function readSpeciesListRecord(storage: BrowserStorage): RecordRead<SpeciesListRecord> {
  return readVersioned(storage, requireStoreFloor('web_species_lists'), SPECIES_LIST_RECORD_KEY, (value, version) => ({
    version,
    favorites: speciesEntries(value.favorites),
    recently_viewed: speciesEntries(value.recently_viewed),
  }))
}

function readVersioned<T>(
  storage: BrowserStorage,
  floor: StoreFloor,
  key: string,
  decode: (value: Record<string, unknown>, version: number) => T,
): RecordRead<T> {
  const raw = storage.getItem(key)
  if (raw === null) return { state: 'absent' }
  let value: unknown
  try {
    value = JSON.parse(raw)
  } catch {
    // Not JSON: the caller reports the record unreadable, and it stays where it is.
    return { state: 'unreadable', raw }
  }
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return { state: 'unreadable', raw }
  const { version } = value as Record<string, unknown>
  // A version below the current frozen one was never written under this key.
  if (typeof version !== 'number' || !Number.isInteger(version) || version < floor.current) {
    return { state: 'unreadable', raw }
  }
  const outcome = admitStoreVersion(floor, version)
  if (outcome.kind !== 'current' && outcome.kind !== 'newer_readable') {
    return { state: 'unreadable', raw }
  }
  const record = decode(value as Record<string, unknown>, version)
  return outcome.kind === 'current' ? { state: 'current', record } : { state: 'newer', version, record }
}

function speciesEntries(value: unknown): SpeciesListEntry[] {
  if (!Array.isArray(value)) return []
  const entries: SpeciesListEntry[] = []
  for (const item of value as unknown[]) {
    if (typeof item !== 'object' || item === null) continue
    const { canonical_name, at } = item as Record<string, unknown>
    if (typeof canonical_name !== 'string' || canonical_name === '' || typeof at !== 'string') continue
    entries.push({ canonical_name, at })
    if (entries.length === SPECIES_LIST_CAP) break
  }
  return entries
}
