import { WorkspaceMapContributions, type WorkspaceMapContributionsOptions } from './workspace-map-contributions'
import type { WorkspaceMapContributionSnapshot } from './workspace-map-contribution-adapter'
import { MapLibreSurface, type MapLibreSurfaceLifetime } from '../../maplibre/surface'
import { BasemapTileAuth } from '../../maplibre/basemap-tile-auth'
import {
  mountMapBackground,
  type MapBackgroundHandle,
  type MapBackgroundMap,
  type MapBackgroundPresentation,
} from '../../maplibre/map-background'
import { redact, redactError } from '../../failures/redact'
import { reportMapError, reportMapFailure, reportMapSourceFailure } from '../../maplibre/map-errors'
import type { LayerSlotId, MapFailureCause, MapLifetimeState } from '../../maplibre/map-lifetime'
import { readSatelliteConfig } from '../settings/satellite-config'
import {
  createWorkspaceMapLibreMap,
  type WorkspaceMapSnapshot,
} from '../../maplibre/workspace-map'
import type { ViewScreen } from '../../geo/view/types'
import {
  createMapLayerStackDescriptors,
  reconcileMapLayerStack,
} from '../map-layers/bands'
import {
  WorkspaceWebGL2UnavailableError,
  type WorkspaceActivationMap,
  type WorkspaceActivationMapControls,
} from './workspace-activation'

interface WorkspaceMapAttempt {
  readonly contributions: WorkspaceMapContributions
  contributionSnapshot: WorkspaceMapContributionSnapshot | null
  readonly signal: AbortSignal
  readonly snapshot: WorkspaceMapSnapshot
  presentation: MapBackgroundPresentation
  /** The map's own credential owner, created before the map for its transform. */
  readonly tileAuth: BasemapTileAuth
  /** The map's background band owner, mounted once per map lifetime. */
  background: MapBackgroundHandle | null
  lifetime: MapLibreSurfaceLifetime | null
  map: WorkspaceActivationMap | null
  settled: boolean
  released: boolean
  admitted: boolean
  pendingPresentationSync: boolean
  reconciling: boolean
  pendingFailure: Error | null
  failureReported: boolean
  failureReporter: ((error: Error) => void) | null
  abort: () => void
  resolve: (map: WorkspaceActivationMap) => void
  reject: (error: unknown) => void
}

export interface WorkspaceActivationMapControlsOptions {
  readonly contributions: Omit<WorkspaceMapContributionsOptions, 'onFailure'>
  readonly container: HTMLElement
  readonly surface?: MapLibreSurface
  readonly logError?: (message?: unknown, ...optionalParams: unknown[]) => void
  readonly canCreateWebGL2Context?: () => boolean
  /**
   * The workspace request's resize owner (spec §1.1 "Resize"): the map container's new size goes to the camera, whose driver
   * resizes the map (CameraDriver.setScreen). The MapLibre surface never resizes the map itself.
   */
  readonly setScreen: (screen: ViewScreen) => void
}

/**
 * Bridges the coordinator's awaited map admission to the MapLibre surface,
 * the only owner allowed to remove the map.
 */
export class WorkspaceMapControls implements WorkspaceActivationMapControls {
  private readonly surface: MapLibreSurface
  private readonly logError: (message?: unknown, ...optionalParams: unknown[]) => void
  private attempt: WorkspaceMapAttempt | null = null
  private attemptCount = 0
  private attributionCompact: boolean | null = null

  constructor(private readonly options: WorkspaceActivationMapControlsOptions) {
    this.surface = options.surface ?? new MapLibreSurface()
    this.logError = options.logError ?? reportMapError
  }

  createMap(
    signal: AbortSignal,
    snapshot: WorkspaceMapSnapshot,
  ): Promise<WorkspaceActivationMap> {
    const previous = this.attempt
    if (previous && !previous.settled) {
      this.rejectAttempt(previous, abortError())
    } else {
      this.releaseAttempt(previous)
    }
    const attemptNumber = ++this.attemptCount
    if (!(this.options.canCreateWebGL2Context ?? canCreateWebGL2Context)()) {
      // No map attempt exists to publish its failure, so record and emit it here (contracts §2, §6).
      reportMapFailure('webgl2_unavailable', 'WebGL2 is unavailable for the shared workspace map.')
      this.emitMapLifetime({ kind: 'failed', attempt: attemptNumber, cause: 'no-webgl2' })
      return Promise.reject(new WorkspaceWebGL2UnavailableError())
    }
    this.emitMapLifetime({ kind: 'creating', attempt: attemptNumber })

    return new Promise<WorkspaceActivationMap>((resolve, reject) => {
      const attempt: WorkspaceMapAttempt = {
        contributions: new WorkspaceMapContributions({
          ...this.options.contributions,
          attempt: attemptNumber,
          logError: this.logError,
          onFailure: (error) => this.failAttempt(attempt, error),
        }),
        contributionSnapshot: null,
        signal,
        snapshot,
        presentation: snapshot.background,
        tileAuth: new BasemapTileAuth(),
        background: null,
        lifetime: null,
        map: null,
        settled: false,
        released: false,
        admitted: false,
        pendingPresentationSync: false,
        reconciling: false,
        pendingFailure: null,
        failureReported: false,
        failureReporter: null,
        abort: () => {},
        resolve,
        reject,
      }
      this.attempt = attempt
      const abort = () => this.rejectAttempt(attempt, abortError())
      attempt.abort = abort
      signal.addEventListener('abort', abort, { once: true })

      if (signal.aborted) {
        abort()
        return
      }

      this.surface.open(this.options.container, {
        createMap: (maplibre, container) => createWorkspaceMapLibreMap(
          maplibre,
          container,
          attempt.snapshot,
          attempt.tileAuth.transformRequest,
        ),
        onCreate: (context) => {
          const map = context.map as WorkspaceActivationMap
          attempt.map = map
          attempt.lifetime = context.lifetime
          attempt.contributions.attach(context)
          const isLive = () => !attempt.released && !attempt.signal.aborted && context.isCurrent()
          if (!isLive()) return
          // Errors are classified by owner. After admission, an error naming an
          // optional contribution or the background band, or a request for the
          // Basemap's own sprite or TileJSON, only skips that
          // contribution; context loss, pre-admission engine failure and any
          // other unattributed error or one naming the shared scene layer are core.
          const reportMapError = (event: unknown) => {
            if (!isLive()) return
            if (attempt.admitted && attempt.contributions.handleMapError(event)) return
            // Background errors (Basemap style/sprite/TileJSON/layers, Satellite tiles) stay passive on the background slot (canopi-tihc, canopi-m6sm).
            if (attempt.admitted && attempt.background?.claimMapError(event)) {
              reportMapSourceFailure('MapLibre workspace basemap resource failed to load:', event)
              return
            }
            const error = mapError(event)
            if (!attempt.admitted) {
              this.rejectAttempt(attempt, error)
              return
            }
            this.failAttempt(attempt, error)
          }
          const handleContextLoss = (event?: unknown) => {
            const error = contextLossError(event)
            if (!isLive()) return
            if (!attempt.admitted) {
              this.rejectAttempt(attempt, error)
              return
            }
            this.failAttempt(attempt, error, 'context-lost')
          }
          const handleStyleLoad = () => {
            if (!isLive()) return
            if (attempt.admitted) {
              // Canopi never reloads a style (ADR 0004): the map is admitted on its first style.load and a later
              // one is logged once and ignored.
              context.lifetime.off('style.load', handleStyleLoad)
              this.logError('MapLibre loaded a later style; Canopi never reloads it, so it is ignored.')
              return
            }
            if (attempt.settled) return
            // The local style is admitted before a remote source is attached.
            // MapLibre may synchronously publish a passive source error while
            // addSource runs; only a thrown configuration error rejects this map.
            attempt.admitted = true
            try {
              this.applyBackground(attempt)
              if (attempt.failureReported || attempt.released) return
              attempt.contributions.admitStyle()
              if (attempt.failureReported || attempt.released) return
              attempt.settled = true
              signal.removeEventListener('abort', abort)
              resolve(map)
            } catch (error) {
              attempt.admitted = false
              this.rejectAttempt(attempt, error)
            }
          }

          if (!this.getWebGL2Context(map)) {
            this.rejectAttempt(
              attempt,
              new Error('MapLibre did not expose a WebGL2 context for shared rendering.'),
              'webgl2_unavailable',
            )
            return
          }
          context.lifetime.on('style.load', handleStyleLoad)
          context.lifetime.on('error', reportMapError)
          context.lifetime.on('webglcontextlost', handleContextLoss)
          if (signal.aborted) abort()
        },
        onResize: (_context, size) => {
          if (attempt.released) return
          this.options.setScreen({ width: size.width, height: size.height, devicePixelRatio: window.devicePixelRatio })
        },
        onCreateError: (error) => this.rejectAttempt(attempt, error),
      })
    })
  }

  releaseMap(map: WorkspaceActivationMap, failure?: unknown): void {
    const attempt = this.attempt
    if (!attempt || attempt.map !== map) return
    if (failure !== undefined) attempt.pendingFailure ??= mapError(failure)
    this.releaseAttempt(attempt)
  }

  getWebGL2Context(map: WorkspaceActivationMap): WebGL2RenderingContext | null {
    return map.getCanvas().getContext('webgl2')
  }

  updateBackgroundPresentation(presentation: MapBackgroundPresentation): void {
    const attempt = this.attempt
    if (!attempt || attempt.released || attempt.failureReported) return
    attempt.presentation = presentation
    if (!attempt.map || !attempt.admitted) return
    attempt.pendingPresentationSync = true
    this.drainReconciliation(attempt)
  }

  retryBasemap(): void {
    const attempt = this.attempt
    if (!attempt || attempt.released || attempt.failureReported || !attempt.admitted) return
    // The latest presentation again: a Basemap that is not installed, or whose resources failed, is downloaded again.
    attempt.background?.retry(attempt.presentation)
  }

  retryLayer(slot: LayerSlotId): void {
    if (slot === 'background') {
      this.retryBasemap()
      return
    }
    const attempt = this.attempt
    if (!attempt || attempt.released || attempt.failureReported || !attempt.admitted) return
    attempt.contributions.retryLayer(slot)
  }

  setAttributionCompact(compact: boolean): void {
    this.attributionCompact = compact
    const attempt = this.attempt
    if (!attempt || attempt.released || attempt.failureReported) return
    attempt.background?.setAttributionCompact(compact)
  }

  updateMapContributions(snapshot: WorkspaceMapContributionSnapshot | null): void {
    const attempt = this.attempt
    if (!attempt || attempt.released || attempt.failureReported) return
    attempt.contributionSnapshot = snapshot
    attempt.contributions.update(snapshot)
  }

  watchFailure(
    map: WorkspaceActivationMap,
    reportFailure: (error: unknown) => void,
  ): () => void {
    const attempt = this.attempt
    if (!attempt || attempt.map !== map || attempt.released) return () => {}
    let active = true
    const report = (error: Error) => {
      if (active && !attempt.released) reportFailure(error)
    }
    attempt.failureReporter = report
    if (attempt.pendingFailure) report(attempt.pendingFailure)
    return () => {
      active = false
      if (attempt.failureReporter === report) attempt.failureReporter = null
    }
  }

  /**
   * Puts the present Canopi layers in their bands (app/map-layers/bands.ts): the shared scene above the basemap and
   * LiDAR, below the interaction overlays. Activation calls it once, after adding the scene layer.
   */
  reconcileLayerStack(map: WorkspaceActivationMap): void {
    const attempt = this.attempt
    if (!attempt || attempt.map !== map || attempt.released || attempt.failureReported) return
    reconcileMapLayerStack(
      map,
      createMapLayerStackDescriptors(attempt.contributionSnapshot?.lidar.map((layer) => layer.id) ?? []),
    )
    // A rebuilt map gains its scene layer after the contributions' first drain: the rasters re-anchor beneath it.
    attempt.contributions.restack()
  }

  private emitMapLifetime(state: MapLifetimeState): void {
    try {
      this.options.contributions.onMapLifetimeChange?.(state)
    } catch (observerError) {
      this.logError('Map state observer failed:', observerError)
    }
  }

  /** Mounts the background band once per map lifetime and applies the latest presentation. */
  private applyBackground(attempt: WorkspaceMapAttempt): void {
    const { map, lifetime } = attempt
    if (!map || !lifetime) return
    attempt.background ??= mountMapBackground({
      map: map as unknown as MapBackgroundMap,
      maplibre: this.surface.maplibre,
      tileAuth: attempt.tileAuth,
      readSatelliteConfig,
      lifetime,
      onError: (error) => this.logError('Map basemap style failed to load:', error),
      onBasemapStatus: (status) => attempt.contributions.setBasemapStatus(status),
    })
    if (this.attributionCompact !== null) attempt.background.setAttributionCompact(this.attributionCompact)
    attempt.background.update(attempt.presentation)
  }

  private drainReconciliation(attempt: WorkspaceMapAttempt): void {
    if (!attempt.pendingPresentationSync || attempt.reconciling || attempt.released || attempt.failureReported) return
    attempt.reconciling = true
    try {
      while (attempt.pendingPresentationSync && !attempt.released && !attempt.failureReported) {
        attempt.pendingPresentationSync = false
        this.applyBackground(attempt)
        if (attempt.failureReported || !attempt.map) break
        this.reconcileLayerStack(attempt.map)
      }
    } catch (error) {
      this.failAttempt(attempt, error)
    } finally {
      attempt.reconciling = false
    }
  }

  private failAttempt(attempt: WorkspaceMapAttempt, error: unknown, cause: MapFailureCause = 'engine-start'): void {
    if (attempt.released || attempt.failureReported) return
    attempt.failureReported = true
    attempt.pendingPresentationSync = false
    const failure = mapError(error)
    attempt.pendingFailure = failure
    reportMapFailure('map_unavailable', failure.message, failure)
    attempt.contributions.dispose(failure, cause)
    if (!attempt.settled) {
      this.rejectAttempt(attempt, failure)
      return
    }
    attempt.failureReporter?.(failure)
  }

  private rejectAttempt(
    attempt: WorkspaceMapAttempt,
    error: unknown,
    failureCode: 'map_unavailable' | 'webgl2_unavailable' = 'map_unavailable',
  ): void {
    if (attempt.settled) return
    attempt.settled = true
    if (!(error instanceof WorkspaceAcquisitionCancelled)) {
      const failure = mapError(error)
      attempt.pendingFailure ??= failure
      if (!attempt.failureReported) {
        reportMapFailure(failureCode, failure.message, failure)
      }
    }
    attempt.signal.removeEventListener('abort', attempt.abort)
    attempt.reject(error)
    this.releaseAttempt(attempt)
  }

  private releaseAttempt(attempt: WorkspaceMapAttempt | null): void {
    if (!attempt || attempt.released) return
    attempt.released = true
    attempt.background?.dispose()
    attempt.background = null
    attempt.lifetime = null
    attempt.signal.removeEventListener('abort', attempt.abort)
    if (this.attempt === attempt) this.attempt = null
    // The surface releases the map's listeners, disconnects its observer and
    // removes it. No app-layer code calls map.remove().
    try {
      attempt.contributions.dispose(attempt.pendingFailure ?? undefined)
    } finally {
      this.surface.destroy()
    }
  }
}

function canCreateWebGL2Context(): boolean {
  if (typeof WebGL2RenderingContext === 'undefined') return false
  try {
    const context = document.createElement('canvas').getContext('webgl2')
    context?.getExtension('WEBGL_lose_context')?.loseContext()
    return context != null
  } catch { // WebGL2 probe threw; report WebGL2 unavailable.
    return false
  }
}

function abortError(): Error {
  return new WorkspaceAcquisitionCancelled('Shared workspace map acquisition was cancelled.')
}

class WorkspaceAcquisitionCancelled extends Error {
  override readonly name = 'AbortError'
}

function contextLossError(event: unknown): Error {
  return new Error(
    event instanceof Error
      ? event.message
      : 'MapLibre WebGL context was lost while preparing the shared workspace.',
  )
}

function mapError(event: unknown): Error {
  if (event instanceof Error) return redactError(event)
  if (typeof event === 'string' && event.length > 0) return new Error(redact(event))
  if (typeof event === 'object' && event !== null && 'message' in event
    && typeof event.message === 'string' && event.message.length > 0) {
    return new Error(redact(event.message))
  }
  if (
    typeof event === 'object'
    && event !== null
    && 'error' in event
    && event.error !== event
  ) {
    return mapError(event.error)
  }
  return new Error('MapLibre failed while preparing the shared workspace.')
}
