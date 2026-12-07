import { useEffect, useMemo, useRef, useState } from 'preact/hooks'
import { editionPorts, hasEditionPorts } from '../../platform/edition-ports'
import { t } from '../../i18n'
import { formatCount } from '../../utils/format-count'
import { locale } from '../../app/settings/state'
import {
  savedObjectStampIdsNeedsNewerLast,
  savedObjectStampWorkbench,
} from '../../app/saved-object-stamps'
import { saveCanvasSelectionAsObjectStamp } from '../../app/favorites/controller'
import type { SavedObjectStamp } from '../../types/saved-object-stamps'
import { currentDesign } from '../../app/document-session/store'
import { findPlants } from '../../app/plant-finder/matcher'
import { ButtonTooltip } from '../shared/ButtonTooltip'
import { usePointerReorder } from '../shared/usePointerReorder'
import type { LocaleKey } from '../../generated/locale-keys'
import { readFailureCode } from '../../failures/store-read'
import { reportFailure } from '../../failures/report'
import { SavedObjectStampRow } from './SavedObjectStampRow'
import styles from './FavoritesPanel.module.css'

const REORDER_DOWN_THRESHOLD = 0.4
const REORDER_UP_THRESHOLD = 0.6

interface ReorderSession {
  readonly sourceId: string
  direction: 'up' | 'down' | null
  lastClientY: number
  readonly baseIds: readonly string[]
  latestIds: readonly string[]
}

export interface SavedStampsSectionProps {
  readonly search?: string
  readonly frameRef?: { current: HTMLElement | null }
  readonly heightPx?: number
  readonly onPreviewRequest?: (stamp: SavedObjectStamp, anchor: HTMLElement) => void
  readonly onPreviewSchedule?: (stamp: SavedObjectStamp, anchor: HTMLElement) => void
  readonly onPreviewClear?: () => void
}

export function SavedStampsSection({
  search = '',
  frameRef,
  heightPx,
  onPreviewRequest,
  onPreviewSchedule,
  onPreviewClear,
}: SavedStampsSectionProps) {
  const savedStampsView = savedObjectStampWorkbench.library.value
  const savedStampSelection = savedObjectStampWorkbench.selection.value
  const lang = locale.value
  const savedStampItemsRef = useRef<readonly SavedObjectStamp[]>([])
  const savedStampsListRef = useRef<HTMLDivElement>(null)
  const [reorderPreviewIds, setReorderPreviewIds] = useState<readonly string[] | null>(null)
  const [importRefusalKey, setImportRefusalKey] = useState<LocaleKey | null>(null)

  useEffect(() => {
    void savedObjectStampWorkbench.loadLibrary()
  }, [lang])

  const savedStampItems = savedStampsView.items
  savedStampItemsRef.current = savedStampItems

  const stampMatches = useMemo(() => findPlants(savedStampItems.map((stamp) => ({
    key: stamp.id,
    names: [{ text: stamp.name, kind: 'common' as const }],
  })), search), [savedStampItems, search])

  const orderedItems = orderStampsForPreview(savedStampItems, reorderPreviewIds)
    .filter((stamp) => !stampMatches.active || stampMatches.byKey.has(stamp.id))

  function clearPreviewIfMatches(): void {
    setReorderPreviewIds((current) => {
      if (!current) return current
      const libIds = savedStampItemsRef.current.map((item) => item.id)
      if (libIds.length !== current.length || libIds.some((id, i) => id !== current[i])) return current
      return null
    })
  }

  useEffect(() => {
    clearPreviewIfMatches()
  }, [savedStampsView.revision, reorderPreviewIds])

  const activeDesign = currentDesign.value
  useEffect(() => {
    setImportRefusalKey(null)
  }, [savedStampsView.revision, activeDesign])

  const beginReorder = usePointerReorder<ReorderSession>({
    move: (session, event) => {
      event.preventDefault()
      const delta = event.clientY - session.lastClientY
      const direction = delta > 0 ? 'down' : delta < 0 ? 'up' : session.direction
      session.direction = direction
      session.lastClientY = event.clientY
      const list = savedStampsListRef.current
      if (!list) return
      const rows = Array.from(list.querySelectorAll<HTMLElement>('[data-saved-stamp-row]'))
      const ids = rows.map((el) => el.dataset.savedStampRow ?? '').filter(Boolean)
      const withoutSource = ids.filter((id) => id !== session.sourceId)
      const threshold = direction === 'down' ? REORDER_DOWN_THRESHOLD : REORDER_UP_THRESHOLD
      let insertAt = withoutSource.length
      for (let i = 0; i < rows.length; i += 1) {
        const el = rows[i]!
        const id = el.dataset.savedStampRow
        if (!id || id === session.sourceId) continue
        const rect = el.getBoundingClientRect()
        if (event.clientY < rect.top + rect.height * threshold) {
          insertAt = withoutSource.indexOf(id)
          break
        }
      }
      withoutSource.splice(insertAt, 0, session.sourceId)
      session.latestIds = savedObjectStampIdsNeedsNewerLast(
        mergeVisibleOrder(session.baseIds, withoutSource),
        savedStampItemsRef.current,
      )
      setReorderPreviewIds((cur) => (sameOrder(cur, session.latestIds) ? cur : session.latestIds))
    },
    finish: (session, event, isCurrent) => {
      event.preventDefault()
      if (sameOrder(session.baseIds, session.latestIds)) {
        setReorderPreviewIds(null)
        return
      }
      setReorderPreviewIds(session.latestIds)
      void savedObjectStampWorkbench.reorderStamps([...session.latestIds]).then(
        () => { if (isCurrent()) clearPreviewIfMatches() },
        () => { if (isCurrent()) setReorderPreviewIds(null) },
      )
    },
    cancel: () => setReorderPreviewIds(null),
  })

  function handleReorderBegin(sourceId: string, event: PointerEvent): void {
    if (event.button !== 0 || !(event.currentTarget instanceof HTMLElement)) return
    event.preventDefault()
    event.stopPropagation()
    onPreviewClear?.()
    const ids = orderStampsForPreview(savedStampItems, reorderPreviewIds).map((item) => item.id)
    beginReorder(event, { sourceId, direction: null, lastClientY: event.clientY, baseIds: ids, latestIds: ids })
    setReorderPreviewIds(ids)
  }

  function saveSelection(): void {
    setImportRefusalKey(null)
    saveCanvasSelectionAsObjectStamp()
  }

  async function importStampFile(): Promise<void> {
    setImportRefusalKey(null)
    try {
      const outcome = await savedObjectStampWorkbench.importStampFile()
      if (outcome.status === 'refused') setImportRefusalKey(outcome.messageKey)
    } catch (error) {
      if (readFailureCode(error).kind === 'store_read_only') return
      reportFailure(error, { shown: 'none', source: 'favorites', echo: ['Saved stamp import failed:', error] })
      setImportRefusalKey('savedObjectStamps.importSaveFailed')
    }
  }

  return (
    <section
      {...(frameRef ? { ref: frameRef } : {})}
      className={styles.savedStampsSection}
      data-saved-stamps-frame
      aria-labelledby="saved-object-stamps-title"
      {...(heightPx !== undefined ? { style: { height: `${heightPx}px` } } : {})}
    >
      <div className={styles.frameHeader}>
        <div className={styles.savedStampsTitleGroup}>
          <span id="saved-object-stamps-title" className={styles.title} tabIndex={-1}>
            {t('savedObjectStamps.title')}
          </span>
        </div>
        {savedStampsView.items.length > 0 && (
          <span className={styles.count}>{formatCount(savedStampsView.items.length, lang)}</span>
        )}
        {hasEditionPorts() && Boolean(editionPorts().savedStamps?.importCanopiFile) && (
          <button
            type="button"
            className={styles.importStampButton}
            aria-label={t('savedObjectStamps.import')}
            onClick={() => { void importStampFile() }}
          >
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.2" aria-hidden="true">
              <path d="M8 2v8M5 7l3 3 3-3M3 11v3h10v-3" />
            </svg>
            <ButtonTooltip label={t('savedObjectStamps.import')} side="left" />
          </button>
        )}
      </div>
      <div className={styles.savedStampsActions}>
        <button
          type="button"
          className={styles.saveStampButton}
          disabled={!savedStampSelection.canSave}
          title={!savedStampSelection.canSave ? t('savedObjectStamps.selectHint') : undefined}
          onClick={saveSelection}
        >
          <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden="true">
            <path d="M6 2.5v7M2.5 6h7" />
          </svg>
          {t('savedObjectStamps.saveSelection')}
        </button>
        {importRefusalKey && (
          <p className={styles.savedStampsImportRefusal} role="alert">{t(importRefusalKey)}</p>
        )}
      </div>
      {savedStampsView.loading ? (
        <div className={styles.savedStampsLoading} aria-live="polite" aria-busy="true">
          {t('savedObjectStamps.loading')}
        </div>
      ) : savedStampsView.items.length === 0 ? (
        <div className={styles.savedStampsEmpty} aria-live="polite">
          {t('savedObjectStamps.empty')}
        </div>
      ) : (
        <div
          ref={savedStampsListRef}
          className={styles.savedStampsList}
          role="list"
          aria-label={t('savedObjectStamps.title')}
        >
          {orderedItems.map((stamp) => (
            <SavedObjectStampRow
              key={stamp.id}
              stamp={stamp}
              onPreviewRequest={onPreviewRequest}
              onPreviewSchedule={onPreviewSchedule}
              onPreviewClear={onPreviewClear}
              onReorderBegin={handleReorderBegin}
            />
          ))}
        </div>
      )}
    </section>
  )
}


function orderStampsForPreview(
  items: readonly SavedObjectStamp[],
  previewIds: readonly string[] | null,
): readonly SavedObjectStamp[] {
  if (!previewIds) return items
  const byId = new Map(items.map((item) => [item.id, item]))
  const ordered: SavedObjectStamp[] = []
  for (const id of previewIds) {
    const item = byId.get(id)
    if (item) { ordered.push(item); byId.delete(id) }
  }
  for (const item of byId.values()) ordered.push(item)
  return ordered
}

function mergeVisibleOrder(baseIds: readonly string[], visibleIds: readonly string[]): readonly string[] {
  const visibleSet = new Set(visibleIds)
  let cursor = 0
  return baseIds.map((id) => (visibleSet.has(id) ? visibleIds[cursor++]! : id))
}

function sameOrder(a: readonly string[] | null, b: readonly string[] | null): boolean {
  if (a === b) return true
  if (!a || !b || a.length !== b.length) return false
  return a.every((id, i) => id === b[i])
}
