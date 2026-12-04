import type { ComponentChildren } from 'preact'
import { useId, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks'
import { t } from '../../i18n'
import { savedObjectStampRowState, savedObjectStampWorkbench } from '../../app/saved-object-stamps'
import { clearSavedObjectStampDragSource, writeSavedObjectStampDragData } from '../../canvas/stamp-drag-data'
import { parseSavedObjectStampPayload } from '../../canvas/saved-object-stamp-payload'
import type { SavedObjectStamp } from '../../types/saved-object-stamps'
import { ButtonTooltip } from '../shared/ButtonTooltip'
import { InlineRenameField } from '../shared/InlineRenameField'
import { ActionMenu } from '../shared/ActionMenu'
import type { LocaleKey } from '../../generated/locale-keys'
import styles from './FavoritesPanel.module.css'

export function SavedObjectStampRow({
  stamp,
  onPreviewRequest,
  onPreviewSchedule,
  onPreviewClear,
  onReorderBegin,
}: {
  stamp: SavedObjectStamp
  onPreviewRequest?: ((stamp: SavedObjectStamp, anchor: HTMLElement) => void) | undefined
  onPreviewSchedule?: ((stamp: SavedObjectStamp, anchor: HTMLElement) => void) | undefined
  onPreviewClear?: (() => void) | undefined
  onReorderBegin: (sourceId: string, event: PointerEvent) => void
}) {
  const [isRenaming, setIsRenaming] = useState(false)
  const [confirmingDelete, setConfirmingDelete] = useState(false)
  const actionsRef = useRef<HTMLDivElement>(null)
  const cancelDeleteRef = useRef<HTMLButtonElement>(null)
  const rowRef = useRef<HTMLDivElement>(null)
  // Set when the user opens or cancels the Delete confirmation, whose buttons replace the one that had focus.
  const deleteConfirmToggledRef = useRef(false)
  // Saved before 2.0: Delete only (ADR 0021); saved by a newer Canopi: no place, drag, reorder, rename or delete (2.1-M88).
  const rowState = useMemo(() => savedObjectStampRowState({ payload_json: stamp.payload_json, needs_newer: stamp.needs_newer }), [stamp.payload_json, stamp.needs_newer])
  const before2_0 = rowState === 'before-2-0'
  const needsNewer = rowState === 'needs-newer'
  const placeable = rowState === 'ready'
  const summaryId = useId()
  const deleteCopyId = useId()

  // The confirmation's buttons replace the control that opened it, and back on Cancel: move focus with
  // them so a keyboard user stays on the row, as they commit (canopi-f47t.52.228.20). Cancel is the safe choice and
  // reads the question.
  useLayoutEffect(() => {
    if (!deleteConfirmToggledRef.current) return
    deleteConfirmToggledRef.current = false
    if (confirmingDelete) {
      cancelDeleteRef.current?.focus()
      return
    }
    // The row's last action opened it: Delete on a stamp saved before 2.0, otherwise the actions menu.
    const actions = actionsRef.current?.querySelectorAll<HTMLButtonElement>('button')
    actions?.[actions.length - 1]?.focus()
  }, [confirmingDelete])

  function setDeleteConfirmation(next: boolean): void {
    deleteConfirmToggledRef.current = true
    setConfirmingDelete(next)
  }

  // The deleted row takes the focused Confirm with it: once it is gone, focus the next row, else the previous
  // one, else the list's heading, unless focus has already gone somewhere else. A layout effect, so the cleanup runs as
  // the row leaves the page, not after paint (Preact 11 runs useEffect cleanups then), and the microtask finds the
  // neighbour mounted with focus not yet on the page for a painted frame (canopi-f47t.52.228.20).
  const focusAfterDeleteRef = useRef<HTMLElement | null>(null)
  useLayoutEffect(() => () => {
    const target = focusAfterDeleteRef.current
    if (!target) return
    queueMicrotask(() => {
      const active = document.activeElement
      if (active && active !== document.body && active.isConnected) return
      if (target.isConnected) target.focus()
    })
  }, [])

  function confirmDelete(): void {
    const row = rowRef.current
    const neighbour = (row?.nextElementSibling ?? row?.previousElementSibling)?.querySelector<HTMLElement>('[data-saved-stamp-grip]')
    focusAfterDeleteRef.current = neighbour
      ?? row?.closest('[data-saved-stamps-frame]')?.querySelector<HTMLElement>('#saved-object-stamps-title')
      ?? null
    void savedObjectStampWorkbench.deleteStamp(stamp.id).then((deleted) => {
      if (!deleted) focusAfterDeleteRef.current = null
    })
  }

  async function commitRename(next: string): Promise<void | { readonly error: string }> {
    let renamed: SavedObjectStamp | null
    try {
      renamed = await savedObjectStampWorkbench.renameStamp(stamp.id, next)
    } catch {
      // reason: map IPC/store refusal to translated user-facing copy instead of raw error text (2.1-Q360)
      return { error: t('savedObjectStamps.renameFailed') }
    }
    if (!renamed) {
      return { error: t('savedObjectStamps.renameFailed') }
    }
    setIsRenaming(false)
  }

  function cancelRename(): void {
    setIsRenaming(false)
  }

  function handleStampDragStart(event: DragEvent): void {
    const target = event.target
    if (!placeable || (target instanceof HTMLElement && target.closest('button, input'))) {
      event.preventDefault()
      return
    }
    if (!writeSavedObjectStampDragData(event.dataTransfer, stamp)) {
      event.preventDefault()
    }
  }

  function handleStampDragEnd(): void {
    clearSavedObjectStampDragSource()
  }

  return (
    <div
      ref={rowRef}
      className={styles.savedStampRow}
      role="listitem"
      data-saved-stamp-row={stamp.id}
    >
      <button
        type="button"
        className={styles.savedStampGrip}
        aria-label={t('savedObjectStamps.reorderNamed', { name: stamp.name })}
        aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
        data-saved-stamp-grip
        disabled={needsNewer}
        onPointerDown={(event) => { if (!needsNewer) onReorderBegin(stamp.id, event) }}
        onKeyDown={event => {
          if (needsNewer || !event.altKey || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return
          event.preventDefault()
          // Over the stamps this Canopi reads, listed first: one a newer Canopi saved is never stepped past.
          const ids = savedObjectStampWorkbench.library.value.items.filter(item => item.needs_newer !== true).map(item => item.id)
          const index = ids.indexOf(stamp.id)
          const target = index + (event.key === 'ArrowUp' ? -1 : 1)
          if (index < 0 || target < 0 || target >= ids.length) return
          ;[ids[index], ids[target]] = [ids[target]!, ids[index]!]
          void savedObjectStampWorkbench.reorderStamps(ids)
        }}
      >
        <SixDotGripIcon />
      </button>
      <div
        className={styles.savedStampContent}
        data-saved-stamp-body={stamp.id}
        draggable={placeable && !isRenaming && !confirmingDelete}
        onDragStart={handleStampDragStart}
        onDragEnd={handleStampDragEnd}
        tabIndex={!placeable ? undefined : confirmingDelete ? -1 : 0}
        onPointerEnter={(event) => {
          if (!placeable || isRenaming || confirmingDelete) return
          if (event.currentTarget instanceof HTMLElement) onPreviewSchedule?.(stamp, event.currentTarget)
        }}
        onPointerLeave={onPreviewClear}
        onFocusIn={(event) => {
          if (!placeable || isRenaming || confirmingDelete) return
          if (event.currentTarget instanceof HTMLElement) onPreviewRequest?.(stamp, event.currentTarget)
        }}
        onFocusOut={onPreviewClear}
      >
        {confirmingDelete ? (
          <span id={deleteCopyId} className={styles.savedStampDeleteCopy}>{t('savedObjectStamps.deleteConfirmCopy')}</span>
        ) : isRenaming ? (
          <InlineRenameField
            value={stamp.name}
            ariaLabel={t('savedObjectStamps.nameInput')}
            className={styles.savedStampNameInput}
            errorClassName={styles.savedStampRenameError}
            unchangedName={stamp.name}
            cancelOnFocusOutTarget={(relatedTarget) =>
              relatedTarget instanceof HTMLElement
              && Boolean(relatedTarget.closest('[data-saved-stamp-rename-cancel="true"]'))
            }
            onCommit={commitRename}
            onCancel={cancelRename}
          />
        ) : (
          <span className={styles.savedStampName}>{stamp.name}</span>
        )}
        {!confirmingDelete && (placeable
          ? <span className={styles.savedStampSummary}>{savedStampSummary(stamp)}</span>
          : <span id={summaryId} className={`${styles.savedStampSummary} ${styles.savedStampSummaryBefore2_0}`}>{t(needsNewer ? 'favorites.needsNewerStamp' : 'savedObjectStamps.summaryBefore2_0')}</span>)}
      </div>
      <div ref={actionsRef} className={styles.savedStampActions}>
        {confirmingDelete ? (
          <>
            <button
              type="button"
              className={styles.savedStampDangerButton}
              aria-label={t('savedObjectStamps.confirmDelete')}
              aria-describedby={deleteCopyId}
              onClick={confirmDelete}
            >
              {t('savedObjectStamps.confirmDelete')}
            </button>
            <button
              ref={cancelDeleteRef}
              type="button"
              className={styles.savedStampSecondaryButton}
              aria-label={t('savedObjectStamps.cancelDelete')}
              aria-describedby={deleteCopyId}
              onClick={() => setDeleteConfirmation(false)}
            >
              {t('savedObjectStamps.cancelDelete')}
            </button>
          </>
        ) : needsNewer ? null : before2_0 ? (
          <button
            type="button"
            className={styles.savedStampSecondaryButton}
            aria-label={t('savedObjectStamps.deleteNamed', { name: stamp.name })}
            aria-describedby={summaryId}
            onClick={() => setDeleteConfirmation(true)}
          >
            {t('savedObjectStamps.delete')}
          </button>
        ) : isRenaming ? (
          <>
            <SavedStampIconButton
              label={t('savedObjectStamps.confirmRename')}
              onClick={() => {
                rowRef.current?.querySelector<HTMLInputElement>('input')?.dispatchEvent(new FocusEvent('focusout', { bubbles: true }))
              }}
              tone="success"
            >
              <CheckIcon />
            </SavedStampIconButton>
            <SavedStampIconButton
              label={t('savedObjectStamps.cancelRename')}
              onClick={cancelRename}
              tone="danger"
              renameCancel
            >
              <CancelIcon />
            </SavedStampIconButton>
          </>
        ) : (
          <>
            <SavedStampIconButton
              label={t('savedObjectStamps.placeNamed', { name: stamp.name })}
              onClick={() => { savedObjectStampWorkbench.placeStamp(stamp, 'panel') }}
              onFocus={(anchor) => onPreviewRequest?.(stamp, anchor)}
              onBlur={onPreviewClear}
            >
              <PlusIcon />
            </SavedStampIconButton>
            <ActionMenu label={t('savedObjectStamps.actionsFor', { name: stamp.name })} items={[
              { label: t('savedObjectStamps.export'), run: () => { void savedObjectStampWorkbench.exportStamp(stamp) } },
              { label: t('savedObjectStamps.rename'), run: () => { setConfirmingDelete(false); setIsRenaming(true) } },
              { label: t('savedObjectStamps.delete'), danger: true, run: () => { setIsRenaming(false); setDeleteConfirmation(true) } },
            ]} />
          </>
        )}
      </div>
    </div>
  )
}

function SavedStampIconButton({
  label,
  onClick,
  children,
  onFocus,
  onBlur,
  renameCancel = false,
  tone = 'default',
}: {
  label: string
  onClick: () => void
  children: ComponentChildren
  onFocus?: ((anchor: HTMLElement) => void) | undefined
  onBlur?: (() => void) | undefined
  renameCancel?: boolean
  tone?: 'default' | 'success' | 'danger'
}) {
  const toneClass = tone === 'success'
    ? styles.savedStampIconButtonSuccess
    : tone === 'danger'
      ? styles.savedStampIconButtonDanger
      : ''

  return (
    <button
      type="button"
      className={`${styles.savedStampIconButton} ${toneClass}`}
      aria-label={label}
      data-saved-stamp-rename-cancel={renameCancel ? 'true' : undefined}
      onClick={(event) => {
        event.stopPropagation()
        onClick()
      }}
      onFocusIn={(event) => onFocus?.(event.currentTarget)}
      onFocusOut={onBlur}
    >
      {children}
      <ButtonTooltip label={label} side="left" />
    </button>
  )
}

function SixDotGripIcon() {
  return (
    <span className={styles.savedStampGripDots} aria-hidden="true">
      <span />
      <span />
      <span />
      <span />
      <span />
      <span />
    </span>
  )
}

function PlusIcon() {
  return <svg className={styles.savedStampActionIcon} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.2" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
}

function CheckIcon() {
  return (
    <svg className={styles.savedStampActionIcon} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m3.5 8.5 3 3 6-7" />
    </svg>
  )
}

function CancelIcon() {
  return (
    <svg className={styles.savedStampActionIcon} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m4.5 4.5 7 7" />
      <path d="m11.5 4.5-7 7" />
    </svg>
  )
}

function savedStampSummary(stamp: SavedObjectStamp): string {
  const payload = parseSavedObjectStampPayload(stamp.payload_json)
  if (!payload) return t('savedObjectStamps.summaryUnavailable')
  const parts = [
    countedPart(payload.plants.length, 'savedObjectStamps.summaryPlant'),
    countedPart(payload.zones.length, 'savedObjectStamps.summaryZone'),
    countedPart(payload.annotations.length, 'savedObjectStamps.summaryAnnotation'),
  ].filter((part): part is string => part !== null)
  return parts.length > 0 ? parts.join(' · ') : t('savedObjectStamps.summaryEmpty')
}

/** A count in the locale's plural form: i18next picks `_one`, `_few`, `_many` or `_other` from the count (APP-06). */
function countedPart(count: number, key: LocaleKey): string | null {
  return count > 0 ? t(key, { count }) : null
}


