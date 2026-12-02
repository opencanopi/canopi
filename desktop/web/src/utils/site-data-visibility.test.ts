import { describe, expect, it } from 'vitest'
import { foldShownSiteDataEntries } from './site-data-visibility'

describe('foldShownSiteDataEntries (2.1-Q45)', () => {
  it('returns an empty list when the Design has no site_data section', () => {
    expect(foldShownSiteDataEntries(null)).toEqual([])
    expect(foldShownSiteDataEntries(undefined)).toEqual([])
  })

  it('folds each entry eye with the Site data section eye while preserving each entry', () => {
    const entries = [
      { id: 'mnt', visible: true },
      { id: 'dsm', visible: false },
    ]
    expect(foldShownSiteDataEntries({ visible: true, entries })).toEqual([
      { entry: entries[0], shown: true },
      { entry: entries[1], shown: false },
    ])
    expect(foldShownSiteDataEntries({ visible: false, entries })).toEqual([
      { entry: entries[0], shown: false },
      { entry: entries[1], shown: false },
    ])
  })
})
