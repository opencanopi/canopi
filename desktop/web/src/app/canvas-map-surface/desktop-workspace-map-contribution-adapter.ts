import { designSessionStore } from '../document-session/store'
import {
  createSharedContributionCapabilities,
  createSharedSiteDataMapCapabilities,
  readSharedSiteDataAdditions,
  readWorkspaceMapContributions,
  type WorkspaceMapContributionAdapter,
} from './workspace-map-contribution-adapter'

export interface DesktopWorkspaceMapContributionOptions {
  /** Whether the host desktop OS provides My location (`capabilities.has('my-location')`). */
  readonly locationEnabled: boolean
}

export function createDesktopWorkspaceMapContributionAdapter(
  options: DesktopWorkspaceMapContributionOptions,
): WorkspaceMapContributionAdapter {
  return {
    ...createSharedContributionCapabilities({ locationEnabled: options.locationEnabled }),
    ...createSharedSiteDataMapCapabilities(),
    read: (runtime) => readWorkspaceMapContributions(runtime, designSessionStore, readSharedSiteDataAdditions),
  }
}
