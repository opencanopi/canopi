// app/data-library/analysis-facts.ts
//
// Generated analysis item facts for the Data library (2.1-Q45): reads
// `ANALYSIS_REGISTRY` directly so `app/data-library/` imports no analysis helper.

import {
  ANALYSIS_REGISTRY,
  type AnalysisEntry,
  type AnalysisGroup,
} from '../../generated/analysis-registry'
import { t } from '../../i18n'

function findAnalysisEntry(
  id: string,
  registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY,
): AnalysisEntry | null {
  return registry.find((entry) => entry.id === id) ?? null
}

/** Group of a generated analysis definition, or null when unknown. */
export function analysisGroupOf(
  id: string,
  registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY,
): AnalysisGroup | null {
  return findAnalysisEntry(id, registry)?.group ?? null
}

/** Whether one output of an analysis is drawn on the map, or kept only for provenance. */
export function isPresentableAnalysisOutput(
  analysisId: string,
  outputKey: string,
  registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY,
): boolean {
  return findAnalysisEntry(analysisId, registry)?.outputs.find((output) => output.key === outputKey)?.presentable ?? false
}

/**
 * Display name of a derived item published unnamed: its first input, then its
 * generated analysis title ("Ground · Slope").
 */
export function derivedItemNameFromFacts(
  inputName: string | null | undefined,
  analysisId: string,
  registry: readonly AnalysisEntry[] = ANALYSIS_REGISTRY,
): string {
  const entry = findAnalysisEntry(analysisId, registry)
  const title = entry ? t(entry.titleKey) : analysisId
  return inputName ? `${inputName} · ${title}` : title
}
