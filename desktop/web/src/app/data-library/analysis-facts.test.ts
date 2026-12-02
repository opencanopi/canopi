import { describe, expect, it } from 'vitest'
import { analysisGroupOf, derivedItemNameFromFacts, isPresentableAnalysisOutput } from './analysis-facts'

describe('Data library analysis facts (2.1-Q45)', () => {
  it('reads analysis group and presentable output flags from generated facts', () => {
    expect(analysisGroupOf('terrain.slope')).toBe('terrain')
    expect(analysisGroupOf('unknown-analysis')).toBeNull()
    expect(isPresentableAnalysisOutput('terrain.slope', 'slope')).toBe(true)
    expect(isPresentableAnalysisOutput('terrain.slope', 'nonexistent')).toBe(false)
    expect(isPresentableAnalysisOutput('unknown-analysis', 'slope')).toBe(false)
  })

  it('builds a derived item display name from its input name and generated analysis title', () => {
    expect(derivedItemNameFromFacts('Ground', 'terrain.slope')).toBe('Ground · Slope')
    expect(derivedItemNameFromFacts(null, 'terrain.slope')).toBe('Slope')
    expect(derivedItemNameFromFacts('Ground', 'unknown-analysis')).toBe('Ground · unknown-analysis')
  })
})
