import { computed, signal } from '@preact/signals'
import {
  PLANT_DISPLAY_STRATA,
  normalizePlantDisplay,
  resolveDisplayedPlantColor,
  type PlantDisplay,
  type PlantDisplayStratum,
  type StratumColorKey,
} from '../../canvas/runtime/plant-display'
import { getConsortiumCanonicalName } from '../../target'
import type { CanopiFile } from '../../types/design'
import { readPlantDisplayOptions } from '../design-edit/plant-display'
import { currentDesign, sessionIdentity } from '../document-session/store'

const EMPTY_STRATA: ReadonlySet<StratumColorKey> = new Set()

const hiddenDisplayStrataState = signal<{
  readonly session: object
  readonly hidden: ReadonlySet<StratumColorKey>
}>({ session: sessionIdentity.peek(), hidden: EMPTY_STRATA })

/** Session-only strata inspection filter: hidden strata (never persisted to `.canopi`, resets on Design switch). */
export const hiddenDisplayStrata = computed<ReadonlySet<StratumColorKey>>(() => (
  hiddenDisplayStrataState.value.session === sessionIdentity.value
    ? hiddenDisplayStrataState.value.hidden
    : EMPTY_STRATA
))

/** Toggle one stratum's visibility in the session-only strata filter. */
export function toggleHiddenDisplayStratum(stratum: StratumColorKey): void {
  const session = sessionIdentity.peek()
  const current = hiddenDisplayStrataState.peek()
  const next = new Set(current.session === session ? current.hidden : EMPTY_STRATA)
  if (next.has(stratum)) next.delete(stratum)
  else next.add(stratum)
  hiddenDisplayStrataState.value = { session, hidden: next }
}

/** Clear all session-only strata filter hides so every stratum is visible again. */
export function resetHiddenDisplayStrata(): void {
  const session = sessionIdentity.peek()
  const current = hiddenDisplayStrataState.peek()
  if (current.session === session && current.hidden.size === 0) return
  hiddenDisplayStrataState.value = { session, hidden: EMPTY_STRATA }
}

/**
 * The Design's stratum per species, as Consortium assigns it. Colour by
 * stratum reads this, never the catalog: a species the Design has not placed
 * in a stratum is "No stratum yet".
 */
export function designStrata(design: Pick<CanopiFile, 'consortiums'> | null): ReadonlyMap<string, PlantDisplayStratum> {
  const strata = new Map<string, PlantDisplayStratum>()
  for (const consortium of design?.consortiums ?? []) {
    const stratum = consortium.stratum as PlantDisplayStratum
    if (PLANT_DISPLAY_STRATA.includes(stratum)) strata.set(getConsortiumCanonicalName(consortium), stratum)
  }
  return strata
}

function plantDisplayOf(
  design: CanopiFile | null,
  hiddenStrata: ReadonlySet<StratumColorKey>,
): PlantDisplay {
  return normalizePlantDisplay({
    ...readPlantDisplayOptions(design),
    strata: designStrata(design),
    hiddenStrata,
  })
}

/** Display on the map for the open Design: its options, Consortium strata, and session-only strata filter. */
export const currentPlantDisplay = computed(() => plantDisplayOf(currentDesign.value, hiddenDisplayStrata.value))

/** The colour a species or plant shows on the map under the current display. */
export function displayedPlantColor(storedColor: string, canonicalName: string): string {
  return resolveDisplayedPlantColor(storedColor, canonicalName, currentPlantDisplay.value)
}
