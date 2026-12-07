import { useLayoutEffect, useRef } from 'preact/hooks'
import { catchmentPick, catchmentPickState } from '../../app/data-library/catchment-pick'
import { registerMapOccluder } from '../../app/shell/visible-map-area'
import { t } from '../../i18n'
import styles from './CatchmentPickChip.module.css'

/**
 * Floating top-center status chip shown while picking Catchment outlets on the
 * map (`Click streams for outlets · N picked · Done · Esc`).
 */
export function CatchmentPickChip() {
  const state = catchmentPickState.value
  const chipRef = useRef<HTMLDivElement>(null)
  const active = state.kind === 'picking'

  useLayoutEffect(() => {
    const element = active ? chipRef.current : null
    return element ? registerMapOccluder(element, 'top', { frames: false }) : undefined
  }, [active])

  if (state.kind !== 'picking') return null

  const count = state.outlets.length
  const isTouch = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches

  return (
    <div ref={chipRef} className={styles.chip} role="status" aria-live="polite">
      <span className={styles.prompt}>{t('siteData.catchmentPick.prompt')}</span>
      <span className={styles.count}>· {t('siteData.catchmentPick.picked', { n: count })}</span>
      <button
        type="button"
        className={styles.done}
        disabled={count === 0}
        onClick={() => { catchmentPick.finish() }}
      >
        {t('siteData.catchmentPick.done')}
      </button>
      <button
        type="button"
        className={styles.cancel}
        onClick={() => { catchmentPick.cancel() }}
      >
        {t('siteData.catchmentPick.cancel')}
      </button>
      {!isTouch && <kbd className={styles.keycap}>Esc</kbd>}
    </div>
  )
}
