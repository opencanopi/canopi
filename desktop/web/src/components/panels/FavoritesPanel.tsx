import type { ComponentChildren } from 'preact'
import { useEffect, useMemo, useRef, useState } from 'preact/hooks'
import { t } from '../../i18n'
import { formatCount } from '../../utils/format-count'
import { MIN_FAVORITES_FRAME_HEIGHT, locale, savedStampsFrameHeight } from '../../app/settings/state'
import { speciesCatalogWorkbench } from '../../app/plant-browser'
import {
  createSavedObjectStampThumbnailSignature,
  SAVED_OBJECT_STAMP_THUMBNAIL_HEIGHT,
  SAVED_OBJECT_STAMP_THUMBNAIL_WIDTH,
} from '../../app/saved-object-stamps/thumbnail-renderer'
import { commitSavedStampsFrameHeight } from '../../app/favorites/controller'
import { writePlantStampDragData } from '../../canvas/stamp-drag-data'
import type { SavedObjectStamp } from '../../types/saved-object-stamps'
import type { SpeciesListItem } from '../../types/species'
import { useFavoriteSpeciesDetailNavigation } from '../plant-db/favorite-species-presentation'
import { favoriteLockedReason } from '../plant-db/favorite-lock'
import { PlantDetailCard } from '../plant-detail/PlantDetailCard'
import { ButtonTooltip } from '../shared/ButtonTooltip'
import { usePointerResize } from '../shared/usePointerResize'
import plantDetailStyles from '../plant-detail/PlantDetail.module.css'
import { currentCanvasQuerySurface } from '../../canvas/session'
import { resolvePlantSymbolId } from '../../canvas/runtime/scene'
import { navigateTo } from '../../app/shell/state'
import { useEnglishFallbackNames } from '../../app/plant-finder/catalog-names'
import { useMapSelectionSpecies } from '../../app/plant-finder/selection'
import { buildFavoriteFinderSpecies, rankFavoriteSpecies, usePlantFinder } from '../../app/plant-finder/use-plant-finder'
import { PlantSymbolGlyph } from '../canvas/PlantSymbolGlyph'
import { DockPanelHeader } from '../shared/DockPanelHeader'
import { EmptyState } from '../shared/EmptyState'
import { PanelIcon } from '../shared/PanelIcon'
import { PlantFinder, finderHighlight } from '../shared/PlantFinder'
import { SpeciesIdentity } from '../shared/SpeciesIdentity'
import { ControlIcon } from '../shared/ControlIcon'
import row from '../shared/species-row.module.css'
import { SavedStampsSection } from './SavedStampsSection'
import styles from './FavoritesPanel.module.css'
import { placeSpeciesOnMap } from '../plant-db/place-species'

const SAVED_STAMP_PREVIEW_DELAY_MS = 120
const SAVED_STAMP_PREVIEW_GAP = 8
const SAVED_STAMP_PREVIEW_MARGIN = 8

interface SavedStampPreview {
  readonly stamp: SavedObjectStamp
  readonly anchorRect: DOMRect
}

export function FavoritesPanel() {
  const [search, setSearch] = useState('')
  const [selectedOnMap, setSelectedOnMap] = useState(false)
  const mapSelection = useMapSelectionSpecies()
  const queries = currentCanvasQuerySurface.value
  void queries?.revision.scene.value
  const scene = queries?.getSceneSnapshot()
  const favoritesView = speciesCatalogWorkbench.favorites.value
  const selected = speciesCatalogWorkbench.selectedCanonicalName.value
  const mainRef = useRef<HTMLDivElement>(null)
  const detailRef = useRef<HTMLDivElement>(null)
  useFavoriteSpeciesDetailNavigation({ canonicalName: selected, detailRef, mainRef })
  const headerRef = useRef<HTMLDivElement>(null)
  const resizeHandleRef = useRef<HTMLDivElement>(null)
  const savedStampsFrameRef = useRef<HTMLElement>(null)
  const previewTimerRef = useRef<ReturnType<typeof globalThis.setTimeout> | null>(null)
  const [, setLayoutRevision] = useState(0)
  const [preview, setPreview] = useState<SavedStampPreview | null>(null)

  useEffect(() => speciesCatalogWorkbench.mount('favorites'), [])

  useEffect(() => {
    return () => clearPreviewTimer(previewTimerRef)
  }, [])

  useEffect(() => {
    const main = mainRef.current
    if (!main) return

    setLayoutRevision((revision) => revision + 1)
    if (typeof ResizeObserver === 'undefined') return

    const observer = new ResizeObserver(() => {
      setLayoutRevision((revision) => revision + 1)
    })
    observer.observe(main)
    return () => observer.disconnect()
  }, [])

  const items = favoritesView.items
  const finderSpecies = useMemo(
    () => buildFavoriteFinderSpecies(items, scene?.plantSpeciesCodes),
    [items, scene],
  )
  const finder = usePlantFinder(finderSpecies, search)
  const englishNames = useEnglishFallbackNames(finderSpecies)
  const visibleItems = useMemo(
    () => rankFavoriteSpecies(
      items,
      finder,
      selectedOnMap ? (item) => mapSelection.plantCountBySpecies.has(item.canonical_name) : undefined,
    ),
    [finder, items, mapSelection, selectedOnMap],
  )
  const count = items.length
  const isLoading = favoritesView.loading
  const savedStampsChrome = [headerRef.current, resizeHandleRef.current]

  function showStampPreview(stamp: SavedObjectStamp, anchor: HTMLElement): void {
    clearPreviewTimer(previewTimerRef)
    setPreview({
      stamp,
      anchorRect: anchor.getBoundingClientRect(),
    })
  }

  function scheduleStampPreview(stamp: SavedObjectStamp, anchor: HTMLElement): void {
    clearPreviewTimer(previewTimerRef)
    previewTimerRef.current = globalThis.setTimeout(() => {
      previewTimerRef.current = null
      setPreview({
        stamp,
        anchorRect: anchor.getBoundingClientRect(),
      })
    }, SAVED_STAMP_PREVIEW_DELAY_MS)
  }

  function hideStampPreview(): void {
    clearPreviewTimer(previewTimerRef)
    setPreview(null)
  }

  return (
    <div className={styles.panel}>
      {/* Search + list view */}
      <div
        ref={mainRef}
        className={styles.main}
        hidden={selected !== null}
        data-favorites-main
        aria-hidden={selected !== null}
        inert={selected !== null}
      >
        <div ref={headerRef} className={styles.head}>
          <DockPanelHeader title={t('nav.favorites')} />
          <div className={styles.finder}>
            <PlantFinder
              value={search}
              onChange={setSearch}
              label={t('favorites.searchAll')}
              placeholder={t('favorites.searchAll')}
              correction={finder.correction}
              selectedOnMap={{
                pressed: selectedOnMap,
                plantCount: mapSelection.plantCount,
                onChange: setSelectedOnMap,
              }}
              summary={finder.active || selectedOnMap
                ? t('plantFinder.species', { count: visibleItems.length })
                : undefined}
            />
          </div>
        </div>

        <section
          className={styles.plantsFrame}
          data-favorites-plants-frame
          aria-labelledby="favorite-plants-title"
        >
          <div className={styles.frameHeader}>
            <span id="favorite-plants-title" className={styles.title}>{t('canvas.layers.plants')}</span>
            {count > 0 && (
              <span className={styles.count}>{formatCount(count, locale.value)}</span>
            )}
          </div>
          <div className={styles.plantsFrameBody}>
            {isLoading ? (
              <div className={styles.loading} aria-live="polite" aria-busy="true">
                {t('plantDb.loading')}
              </div>
            ) : count === 0 ? (
              <EmptyState icon={<PanelIcon panel="favorites" />} action={{ label: t('speciesKey.openCatalog'), onClick: () => navigateTo('plant-db') }}>
                {t('favorites.empty')}
              </EmptyState>
            ) : visibleItems.length === 0 ? (
              <EmptyState status>{t('speciesKey.noResults')}</EmptyState>
            ) : (
              <div className={styles.list} role="list" aria-label={t('canvas.layers.plants')}>
                {visibleItems.map((plant) => (
                  <FavoriteSpeciesRow
                    key={plant.canonical_name}
                    plant={plant}
                    englishName={englishNames.get(plant.canonical_name)}
                    code={scene?.plantSpeciesCodes[plant.canonical_name] ?? ''}
                    color={scene?.plantSpeciesColors[plant.canonical_name] ?? null}
                    symbol={scene?.plantSpeciesSymbols[plant.canonical_name]}
                    highlight={finderHighlight(finder.byKey.get(plant.canonical_name))}
                  />
                ))}
              </div>
            )}
          </div>
        </section>

        <SavedStampsResizeHandle
          mainRef={mainRef}
          headerRef={headerRef}
          handleRef={resizeHandleRef}
          frameRef={savedStampsFrameRef}
        />
        <SavedStampsSection
          search={search}
          frameRef={savedStampsFrameRef}
          heightPx={resolveSavedStampsFrameHeight(savedStampsFrameHeight.value, mainRef.current, savedStampsChrome)}
          onPreviewRequest={showStampPreview}
          onPreviewSchedule={scheduleStampPreview}
          onPreviewClear={hideStampPreview}
        />
      </div>

      <SavedStampRecognitionOverlay preview={selected ? null : preview} panelRef={mainRef} />

      {/* Keep the list mounted so Back restores its search and scroll position. */}
      {selected !== null && (
        <div ref={detailRef} className={plantDetailStyles.detailVisible}>
          <PlantDetailCard canonicalName={selected} />
        </div>
      )}
    </div>
  )
}

function SavedStampsResizeHandle({
  mainRef,
  headerRef,
  handleRef,
  frameRef,
}: {
  mainRef: { current: HTMLDivElement | null }
  headerRef: { current: HTMLElement | null }
  handleRef: { current: HTMLDivElement | null }
  frameRef: { current: HTMLElement | null }
}) {
  const resolveHeight = (session: SavedStampsResizeSession, clientY: number) =>
    resolveSavedStampsFrameHeight(
      session.startHeight + (session.startY - clientY),
      mainRef.current,
      [headerRef.current, handleRef.current],
    )

  const onPointerDown = usePointerResize<SavedStampsResizeSession>({
    cursor: 'row-resize',
    begin: (event) => {
      const frame = frameRef.current
      if (!frame) return null
      return {
        frame,
        startY: event.clientY,
        startHeight: currentSavedStampsFrameHeight(frame),
        previousInlineHeight: frame.style.height,
      }
    },
    preview: (session, event) => {
      const height = resolveHeight(session, event.clientY)
      session.frame.style.height = `${height}px`
      return height !== session.startHeight
    },
    commit: (session, event) => {
      commitSavedStampsFrameHeight(resolveHeight(session, event.clientY))
    },
    rollback: (session) => {
      session.frame.style.height = session.previousInlineHeight
    },
  })

  return (
    <div
      ref={handleRef}
      className={styles.savedStampsResizeHandle}
      role="separator"
      aria-orientation="horizontal"
      aria-label={t('savedObjectStamps.resizeFrame')}
      tabIndex={0}
      onPointerDown={onPointerDown}
      onKeyDown={event => {
        if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
        if (!frameRef.current) return
        event.preventDefault()
        commitSavedStampsFrameHeight(resolveSavedStampsFrameHeight(
          currentSavedStampsFrameHeight(frameRef.current) + (event.key === 'ArrowUp' ? 20 : -20),
          mainRef.current, [headerRef.current, handleRef.current],
        ))
      }}
    />
  )
}

interface SavedStampsResizeSession {
  readonly frame: HTMLElement
  readonly startY: number
  readonly startHeight: number
  readonly previousInlineHeight: string
}

function currentSavedStampsFrameHeight(frame: HTMLElement): number {
  const styledHeight = Number.parseFloat(frame.style.height)
  if (Number.isFinite(styledHeight)) return styledHeight

  const measuredHeight = frame.getBoundingClientRect().height
  if (Number.isFinite(measuredHeight) && measuredHeight > 0) return measuredHeight

  return savedStampsFrameHeight.value
}

function resolveSavedStampsFrameHeight(
  height: number,
  container: HTMLElement | null,
  chromeElements: readonly (HTMLElement | null)[] = [],
): number {
  const roundedHeight = Number.isFinite(height)
    ? Math.round(height)
    : savedStampsFrameHeight.value
  const containerHeight = container?.getBoundingClientRect().height ?? 0
  const chromeHeight = chromeElements.reduce((sum, element) => sum + measuredElementHeight(element), 0)
  const frameSpaceHeight = containerHeight - chromeHeight
  const maxHeight = Number.isFinite(frameSpaceHeight) && frameSpaceHeight > 0
    ? Math.max(MIN_FAVORITES_FRAME_HEIGHT, Math.round(frameSpaceHeight - MIN_FAVORITES_FRAME_HEIGHT))
    : Number.POSITIVE_INFINITY

  return Math.max(MIN_FAVORITES_FRAME_HEIGHT, Math.min(maxHeight, roundedHeight))
}

function measuredElementHeight(element: HTMLElement | null): number {
  const height = element?.getBoundingClientRect().height ?? 0
  return Number.isFinite(height) && height > 0 ? height : 0
}

function clearPreviewTimer(ref: { current: ReturnType<typeof globalThis.setTimeout> | null }): void {
  if (ref.current === null) return
  globalThis.clearTimeout(ref.current)
  ref.current = null
}

/** One favourite species: star first, the row opens details, Place arms placement. */
function FavoriteSpeciesRow({ plant, englishName, code, color, symbol, highlight }: {
  plant: SpeciesListItem
  /** The English catalog name, shown marked "(en)" when the species has none in the interface language. */
  englishName: string | undefined
  code: string
  color: string | null
  symbol: string | undefined
  highlight: ((text: string) => ComponentChildren) | undefined
}) {
  const commonName = plant.common_name || englishName
  const name = commonName || plant.canonical_name
  // Under a user database a newer Canopi saved the star is off and says why, as on Web (2.1-Q320, Q111).
  const lockedReason = favoriteLockedReason()
  return (
    <div className={row.row} role="listitem" data-favorite-species={plant.canonical_name}>
      <button
        type="button"
        className={styles.star}
        aria-pressed={true}
        aria-label={t('favorites.remove', { name })}
        aria-disabled={lockedReason ? true : undefined}
        onClick={() => { if (!lockedReason) void speciesCatalogWorkbench.toggleFavorite(plant.canonical_name) }}
      >
        <ControlIcon name="star" size={18} />
        <ButtonTooltip label={lockedReason ?? t('favorites.remove', { name })} side="right" />
      </button>
      <button
        type="button"
        className={row.main}
        data-species-detail={plant.canonical_name}
        draggable={true}
        onDragStart={(event) => writePlantStampDragData(event.dataTransfer, plant)}
        onClick={() => speciesCatalogWorkbench.selectSpecies(plant.canonical_name)}
      >
        <span className={row.srOnly}>{t('favorites.detailsFor')} </span>
        <span className={row.glyph} aria-hidden="true" style={{ color: color ?? 'var(--color-text-muted)' }}>
          <PlantSymbolGlyph symbol={resolvePlantSymbolId(symbol)} size={22} />
        </span>
        <SpeciesIdentity
          commonName={commonName}
          canonicalName={plant.canonical_name}
          englishFallback={!plant.common_name && Boolean(englishName)}
          highlight={highlight}
        />
        <span className={row.code}>{code}</span>
      </button>
      <button
        type="button"
        className={styles.placeButton}
        aria-label={t('favorites.place', { name })}
        onClick={() => placeSpeciesOnMap(plant)}
      >{t('savedObjectStamps.place')}</button>
    </div>
  )
}

function SavedStampRecognitionOverlay({
  preview,
  panelRef,
}: {
  preview: SavedStampPreview | null
  panelRef: { current: HTMLElement | null }
}) {
  if (!preview) return null
  const position = savedStampPreviewPosition(preview.anchorRect, panelRef.current)

  return (
    <div
      className={styles.savedStampThumbnailOverlay}
      data-saved-stamp-thumbnail-overlay
      aria-hidden="true"
      style={{
        left: `${position.left}px`,
        top: `${position.top}px`,
        width: `${SAVED_OBJECT_STAMP_THUMBNAIL_WIDTH}px`,
        height: `${SAVED_OBJECT_STAMP_THUMBNAIL_HEIGHT}px`,
      }}
    >
      <SavedStampThumbnailSvg stamp={preview.stamp} />
    </div>
  )
}

function savedStampPreviewPosition(anchorRect: DOMRect, panel: HTMLElement | null): { left: number, top: number } {
  const panelRect = panel?.getBoundingClientRect()
  const desiredLeft = (panelRect?.left ?? anchorRect.left) - SAVED_OBJECT_STAMP_THUMBNAIL_WIDTH - SAVED_STAMP_PREVIEW_GAP
  const maxLeft = Math.max(SAVED_STAMP_PREVIEW_MARGIN, window.innerWidth - SAVED_OBJECT_STAMP_THUMBNAIL_WIDTH - SAVED_STAMP_PREVIEW_MARGIN)
  const maxTop = Math.max(SAVED_STAMP_PREVIEW_MARGIN, window.innerHeight - SAVED_OBJECT_STAMP_THUMBNAIL_HEIGHT - SAVED_STAMP_PREVIEW_MARGIN)

  return {
    left: Math.round(Math.min(maxLeft, Math.max(SAVED_STAMP_PREVIEW_MARGIN, desiredLeft))),
    top: Math.round(Math.min(maxTop, Math.max(SAVED_STAMP_PREVIEW_MARGIN, anchorRect.top))),
  }
}

function SavedStampThumbnailSvg({ stamp }: { stamp: SavedObjectStamp }) {
  const signature = createSavedObjectStampThumbnailSignature(stamp.payload_json)
  if (signature.fallback) {
    return (
      <svg className={styles.savedStampThumbnailSvg} viewBox={`0 0 ${signature.width} ${signature.height}`} aria-hidden="true">
        <path className={styles.savedStampThumbnailFallback} d="M54 76h72M90 40v72" />
      </svg>
    )
  }

  return (
    <svg className={styles.savedStampThumbnailSvg} viewBox={`0 0 ${signature.width} ${signature.height}`} aria-hidden="true">
      {signature.zones.map((zone, index) => {
        const points = zone.points.map((point) => `${point.x},${point.y}`).join(' ')
        const ZoneElement = zone.closed ? 'polygon' : 'polyline'
        return (
          <ZoneElement
            key={`zone-${index}`}
            className={styles.savedStampThumbnailZone}
            points={points}
            style={zone.fillColor ? { fill: zone.fillColor } : undefined}
          />
        )
      })}
      {signature.plants.map((plant, index) => (
        <g key={`plant-${index}`}>
          {plant.cluster && (
            <circle
              className={styles.savedStampThumbnailPlantCluster}
              cx={plant.x}
              cy={plant.y}
              r={plant.radius + 2}
            />
          )}
          <circle
            className={styles.savedStampThumbnailPlant}
            cx={plant.x}
            cy={plant.y}
            r={plant.radius}
            style={plant.color ? { fill: plant.color } : undefined}
          />
        </g>
      ))}
      {signature.annotations.map((annotation, index) => (
        <path
          key={`annotation-${index}`}
          className={styles.savedStampThumbnailAnnotation}
          d={`M${annotation.x1} ${annotation.y1}L${annotation.x2} ${annotation.y2}`}
        />
      ))}
    </svg>
  )
}
