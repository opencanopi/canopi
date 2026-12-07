import { useMemo, useState } from 'preact/hooks'
import {
  ANALYSIS_GROUPS,
  ANALYSIS_REGISTRY,
  type AnalysisEntry,
} from '../../../generated/analysis-registry'
import { catchmentPick, catchmentPickState, type CatchmentOutletPickState } from '../../../app/data-library/catchment-pick'
import { locale, unitSystem } from '../../../app/settings/state'
import { t } from '../../../i18n'
import { formatLength, formatNumber, formatQuantityInputNumber } from '../../../utils/format'
import { Notice } from '../../shared/Notice'
import styles from './site-data-analyze.module.css'

const CONTOUR_INTERVALS = ['0.5', '1', '2', '5'] as const
const DEPRESSION_MODES = ['breach', 'fill'] as const

function PreviewSvg({ analysisId }: { readonly analysisId: string }) {
  if (analysisId === 'terrain.contours') {
    return (
      <svg className={styles.tilePreview} viewBox="0 0 80 36" aria-hidden="true">
        <path d="M4 28 Q24 14 44 22 T76 16" fill="none" stroke="currentColor" strokeWidth="1.2" />
        <path d="M4 20 Q24 6 44 14 T76 8" fill="none" stroke="currentColor" strokeWidth="1.8" />
        <path d="M4 12 Q24 0 44 6 T76 2" fill="none" stroke="currentColor" strokeWidth="1" />
      </svg>
    )
  }
  if (analysisId === 'hydrology.water-flow') {
    return (
      <svg className={styles.tilePreview} viewBox="0 0 80 36" aria-hidden="true">
        <path d="M12 4 C20 14 28 16 40 18 C52 20 60 26 70 32" fill="none" stroke="currentColor" strokeWidth="2.2" />
        <path d="M28 4 C32 10 36 14 40 18" fill="none" stroke="currentColor" strokeWidth="1.2" />
        <path d="M54 6 C50 12 46 16 40 18" fill="none" stroke="currentColor" strokeWidth="1.2" />
      </svg>
    )
  }
  if (analysisId === 'hydrology.catchment') {
    return (
      <svg className={styles.tilePreview} viewBox="0 0 80 36" aria-hidden="true">
        <polygon points="14,18 32,6 64,10 68,26 36,30" fill="currentColor" fillOpacity="0.16" stroke="currentColor" strokeWidth="1.5" strokeDasharray="3 2" />
        <circle cx="66" cy="24" r="3" fill="currentColor" />
      </svg>
    )
  }
  return (
    <svg className={styles.tilePreview} viewBox="0 0 80 36" aria-hidden="true">
      <path d="M4 30 L26 12 L48 22 L74 6" fill="none" stroke="currentColor" strokeWidth="1.8" />
    </svg>
  )
}

function DepressionSvg({ mode }: { readonly mode: 'breach' | 'fill' }) {
  return (
    <svg width="24" height="14" viewBox="0 0 24 14" aria-hidden="true">
      {mode === 'breach'
        ? <path d="M1 4 L8 4 L12 10 L16 10 L23 12" fill="none" stroke="currentColor" strokeWidth="1.5" />
        : <path d="M1 4 L8 4 L16 4 L23 12" fill="none" stroke="currentColor" strokeWidth="1.5" />}
    </svg>
  )
}

function CatchmentPickSection({ pickState }: { readonly pickState: CatchmentOutletPickState }) {
  const outlets = pickState.kind === 'idle' ? [] : pickState.outlets
  const hoveredId = pickState.kind === 'picking' ? pickState.hoveredId : null

  return (
    <div className={styles.section}>
      <button
        type="button"
        className={styles.pickButton}
        aria-pressed={pickState.kind === 'picking'}
        onClick={() => {
          if (pickState.kind === 'picking') catchmentPick.cancel()
          else catchmentPick.start()
        }}
      >
        {pickState.kind === 'picking'
          ? t('siteData.catchmentPick.pickingActive')
          : t('siteData.catchmentPick.pickOnMap')}
      </button>
      {outlets.length > 0 && (
        <div className={styles.outletChips}>
          {outlets.map((outlet, idx) => (
            <span
              key={outlet.id}
              className={hoveredId === outlet.id ? `${styles.outletChip} ${styles.outletChipHovered}` : styles.outletChip}
              onMouseEnter={() => catchmentPick.setHovered(outlet.id)}
              onMouseLeave={() => catchmentPick.setHovered(null)}
            >
              <span>#{idx + 1} · {t('siteData.catchmentPick.outletLabel', { index: idx + 1 })}</span>
              {pickState.kind === 'picking' && (
                <button
                  type="button"
                  className={styles.outletRemove}
                  aria-label={t('siteData.catchmentPick.removeOutlet', { index: idx + 1 })}
                  onClick={() => catchmentPick.remove(outlet.id)}
                >
                  ×
                </button>
              )}
            </span>
          ))}
        </div>
      )}
    </div>
  )
}

function AnalysisParamsSection({
  selected,
  webOverLimit,
  pickState,
  contourInterval,
  onContourInterval,
  depressionMode,
  onDepressionMode,
}: {
  readonly selected: AnalysisEntry
  readonly webOverLimit: boolean
  readonly pickState: CatchmentOutletPickState
  readonly contourInterval: string
  readonly onContourInterval: (value: string) => void
  readonly depressionMode: 'breach' | 'fill'
  readonly onDepressionMode: (value: 'breach' | 'fill') => void
}) {
  const advanced = selected.params.filter((param) => param.advanced)

  return (
    <>
      {selected.id === 'terrain.contours' && (
        <div className={styles.section}>
          <div className={styles.choiceRow} role="group" aria-label={t('analyses.terrain.contours.params.interval.label')}>
            {CONTOUR_INTERVALS.map((step) => (
              <button
                key={step}
                type="button"
                className={contourInterval === step ? `${styles.choiceButton} ${styles.choiceButtonActive}` : styles.choiceButton}
                aria-pressed={contourInterval === step}
                onClick={() => onContourInterval(step)}
              >
                {formatLength(Number(step), unitSystem.value, locale.value)}
              </button>
            ))}
          </div>
        </div>
      )}

      {selected.id === 'hydrology.water-flow' && (
        <div className={styles.section}>
          <div className={styles.choiceRow} role="group" aria-label={t('analyses.hydrology.water-flow.params.depressions.label')}>
            {DEPRESSION_MODES.map((mode) => (
              <button
                key={mode}
                type="button"
                className={depressionMode === mode ? `${styles.choiceButton} ${styles.choiceButtonActive}` : styles.choiceButton}
                aria-pressed={depressionMode === mode}
                onClick={() => onDepressionMode(mode)}
              >
                <span className={styles.crossSection}>
                  <DepressionSvg mode={mode} />
                  {t(mode === 'breach'
                    ? 'analyses.hydrology.water-flow.params.depressions.options.breach'
                    : 'analyses.hydrology.water-flow.params.depressions.options.fill')}
                </span>
              </button>
            ))}
          </div>
        </div>
      )}

      {selected.id === 'hydrology.catchment' && !webOverLimit && <CatchmentPickSection pickState={pickState} />}

      {advanced.length > 0 && (
        <details className={styles.advanced}>
          <summary className={styles.advancedSummary}>{t('siteData.analyze.advanced')}</summary>
          <div className={styles.advancedBody}>
            {advanced.map((param) => (
              <div key={param.key}>
                <span>{t(param.labelKey)}</span>
                {': '}
                <span>{typeof param.default === 'number' ? formatNumber(param.default, locale.value) : String(param.default)}</span>
              </div>
            ))}
          </div>
        </details>
      )}
    </>
  )
}

export interface SiteDataAnalyzeViewProps {
  readonly sourceId: string
  readonly webOverLimit?: boolean
  readonly onRunAnalysis: (analysisId: string, params?: Readonly<Record<string, string>>) => void
}

/**
 * Unified Terrain & Water Analyze view embedded inside the Site data panel
 * (`v2.2.0` Stream A5-ui).
 */
export function SiteDataAnalyzeView({
  sourceId,
  webOverLimit = false,
  onRunAnalysis,
}: SiteDataAnalyzeViewProps) {
  const grouped = useMemo(
    () => ANALYSIS_GROUPS.map((group) => ({
      ...group,
      entries: ANALYSIS_REGISTRY.filter((entry) => entry.group === group.key),
    })).filter((group) => group.entries.length > 0),
    [],
  )

  const [selectedId, setSelectedId] = useState<string>(ANALYSIS_REGISTRY[0]?.id ?? 'terrain.slope')
  const [contourInterval, setContourInterval] = useState<string>('1')
  const [depressionMode, setDepressionMode] = useState<'breach' | 'fill'>('breach')
  const selected = ANALYSIS_REGISTRY.find((entry) => entry.id === selectedId)
  const pickState = catchmentPickState.value
  const outlets = pickState.kind === 'idle' ? [] : pickState.outlets
  const outletCount = outlets.length
  const canRun = !webOverLimit && Boolean(sourceId) && (selected?.id !== 'hydrology.catchment' || outletCount > 0)

  return (
    <div className={styles.root}>
      <div className={styles.scroll}>
        {webOverLimit && <Notice tone="warning">{t('siteData.analyze.webOverLimit')}</Notice>}

        {grouped.map((group) => (
          <section key={group.key} className={styles.group} aria-label={t(group.labelKey)}>
            <h3 className={styles.groupTitle}>{t(group.labelKey)}</h3>
            <div className={styles.grid}>
              {group.entries.map((entry) => {
                const active = entry.id === selectedId
                return (
                  <button
                    key={entry.id}
                    type="button"
                    className={active ? `${styles.tile} ${styles.tileSelected}` : styles.tile}
                    aria-pressed={active}
                    onClick={() => setSelectedId(entry.id)}
                  >
                    <PreviewSvg analysisId={entry.id} />
                    <span className={styles.tileName}>{t(entry.titleKey)}</span>
                    <span className={styles.tileSummary}>{t(entry.summaryKey)}</span>
                  </button>
                )
              })}
            </div>
          </section>
        ))}

        {selected && (
          <AnalysisParamsSection
            selected={selected}
            webOverLimit={webOverLimit}
            pickState={pickState}
            contourInterval={contourInterval}
            onContourInterval={setContourInterval}
            depressionMode={depressionMode}
            onDepressionMode={setDepressionMode}
          />
        )}
      </div>

      <div className={styles.footer}>
        <button
          type="button"
          className={styles.runButton}
          disabled={!canRun}
          onClick={() => {
            if (!selected || !canRun) return
            const params: Record<string, string> = {}
            if (selected.id === 'terrain.contours') {
              params.interval = formatQuantityInputNumber('length', Number(contourInterval), unitSystem.value, locale.value)
            }
            if (selected.id === 'hydrology.water-flow') params.depressions = depressionMode
            if (selected.id === 'hydrology.catchment') {
              params.outlets = JSON.stringify(outlets.map((o) => [o.point.lon, o.point.lat]))
            }
            onRunAnalysis(selected.id, params)
          }}
        >
          {t('siteData.analyze.run')}
        </button>
      </div>
    </div>
  )
}
