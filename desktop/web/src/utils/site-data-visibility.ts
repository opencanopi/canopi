// utils/site-data-visibility.ts
//
// The one fold of Site data effective visibility (2.1-Q45): each entry's own
// eye folded with the Site data section eye, used by both the Data library
// presentation join and saved-view capture.

export interface SiteDataVisibilitySection<T extends { readonly visible: boolean }> {
  readonly visible: boolean
  readonly entries: readonly T[]
}

export interface ShownSiteDataEntry<T extends { readonly visible: boolean }> {
  readonly entry: T
  readonly shown: boolean
}

/**
 * Folds each Site data entry's own eye with the Site data section eye:
 * `shown` is `entry.visible && section.visible`, while each entry keeps its own eye.
 */
export function foldShownSiteDataEntries<T extends { readonly visible: boolean }>(
  section: SiteDataVisibilitySection<T> | null | undefined,
): ShownSiteDataEntry<T>[] {
  if (!section) return []
  return section.entries.map((entry) => ({
    entry,
    shown: entry.visible && section.visible,
  }))
}
