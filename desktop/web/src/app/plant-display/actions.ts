import { nextPlantLabelMode, type PlantLabelMode, type StratumColorKey } from '../../canvas/runtime/plant-display'
import { readPlantDisplayOptions, setPlantDisplayOptions } from '../design-edit/plant-display'
import { currentDesign } from '../document-session/store'
import { resetHiddenDisplayStrata, toggleHiddenDisplayStratum } from './state'

export {
  resetStratumDisplayColors,
  setPlantDisplayOptions,
  setStratumDisplayColor,
} from '../design-edit/plant-display'

export function setPlantLabels(labels: PlantLabelMode): void {
  setPlantDisplayOptions({ labels })
}

/** Toggles a stratum's visibility in the session-only Strata filter chips (never persisted). */
export function toggleDisplayStratum(key: StratumColorKey): void {
  toggleHiddenDisplayStratum(key)
}

/** Clears all session-only hidden strata so every stratum is visible again. */
export function resetDisplayStrata(): void {
  resetHiddenDisplayStrata()
}

/** View › Labels (N): None, Codes, Names, then None again. */
export function cyclePlantLabels(): void {
  const design = currentDesign.peek()
  if (!design) return
  setPlantLabels(nextPlantLabelMode(readPlantDisplayOptions(design).labels))
}
