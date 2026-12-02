import {
  ANALYSIS_REGISTRY,
  type AnalysisEntry,
} from '../../generated/analysis-registry'
import { t } from '../../i18n'

/**
 * Lookups over the generated analysis registry for read models that name
 * analyses. The registry is the only authority on what an analysis is; an id
 * this build no longer knows is named by its id.
 */
export function findAnalysis(
  id: string,
  registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY,
): AnalysisEntry | null {
  return registry.find((entry) => entry.id === id) ?? null
}

export function analysisTitle(id: string, registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY): string {
  const entry = findAnalysis(id, registry)
  return entry ? t(entry.titleKey) : id
}
