import { designSessionStore, type DesignSessionStore } from '../../app/document-session/store'
import {
  createSharedContributionCapabilities,
  createSharedSiteDataMapCapabilities,
  readSharedSiteDataAdditions,
  readWorkspaceMapContributions,
  type WorkspaceMapContributionAdapter,
} from '../../app/canvas-map-surface/workspace-map-contribution-adapter'

/**
 * Web Edition map contributions (2.1-Q25, 2.1-Q45, 2.1-Q122): shares terrain (Contours +
 * Relief), My location, and Site data rasters/pin/profile overlays with Desktop.
 */
export function createBrowserWorkspaceMapContributionAdapter(
  store: Pick<DesignSessionStore, 'sessionIdentity' | 'hasCurrentDesign'> = designSessionStore,
): WorkspaceMapContributionAdapter {
  return {
    ...createSharedContributionCapabilities({ locationEnabled: true }),
    ...createSharedSiteDataMapCapabilities(),
    read: (runtime) => readWorkspaceMapContributions(runtime, store, readSharedSiteDataAdditions),
  }
}
