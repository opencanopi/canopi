import { useMemo } from 'preact/hooks'
import { t } from '../../i18n'
import { locale, mapLayers } from '../../app/settings/state'
import { formatPercent as formatLocalePercent } from '../../utils/format'
import {
  CROWN_STYLES,
  PLANT_SYMBOL_SCALE_MAX,
  PLANT_SYMBOL_SCALE_MIN,
  STRATUM_COLOR_KEYS,
  stratumDisplayColor,
  type CrownStyle,
  type PlantColorMode,
  type PlantDisplay,
  type PlantLabelMode,
  type StratumColorKey,
} from '../../canvas/runtime/plant-display'
import {
  resetDisplayStrata,
  resetStratumDisplayColors,
  setPlantDisplayOptions,
  setPlantLabels,
  setStratumDisplayColor,
  toggleDisplayStratum,
} from '../../app/plant-display/actions'
import { plantLabelCoverage, zoomInForPlantLabels } from '../../app/plant-display/coverage'
import { currentPlantDisplay, hiddenDisplayStrata } from '../../app/plant-display/state'
import { setSoftenBackground } from '../../app/map-layers/actions'
import { currentDesign } from '../../app/document-session/store'
import { CanopiColorSwatchPicker } from '../canvas/CanopiColorPicker'
import { DockPanelHeader } from '../shared/DockPanelHeader'
import { SegmentedControl } from '../shared/SegmentedControl'
import { Slider } from '../shared/Slider'
import { Switch } from '../shared/Switch'
import styles from './DisplayOptionsPanel.module.css'

/** "Display options": plant appearance, mature crowns, zone dimensions/labels, and session strata filter. */
export function DisplayOptionsPanel() {
  const display = currentPlantDisplay.value
  const hasDesign = currentDesign.value !== null
  const hiddenStrata = hiddenDisplayStrata.value
  const sizePercent = Math.round(display.symbolScale * 100)
  const colorHint = display.colorBy === 'stratum'
    ? t('speciesKey.stratumHint')
    : display.colorBy === 'one-color' ? t('speciesKey.oneColorHint') : t('speciesKey.swatchHint')

  const crownStyleOptions = useMemo(
    () => CROWN_STYLES.map((style) => ({
      value: style,
      label: style === 'fill' ? t('displayOptions.crownStyleFill') : t('displayOptions.crownStyleOutline'),
      disabled: !hasDesign || !display.showCrowns,
    })),
    [hasDesign, display.showCrowns],
  )

  return (
    <section className={styles.panel} aria-label={t('displayOptions.title')}>
      <DockPanelHeader title={t('displayOptions.title')} />
      <div className={styles.body}>
        <div className={styles.section}>
          <h3 className={styles.sectionTitle}>{t('displayOptions.plantsSection')}</h3>
          <div className={styles.field}>
            <span className={styles.fieldLabel}>{t('speciesKey.colorBy')}</span>
            <SegmentedControl<PlantColorMode>
              label={t('speciesKey.colorBy')}
              options={[
                { value: 'species', label: t('speciesKey.colorBySpecies'), disabled: !hasDesign },
                { value: 'stratum', label: t('speciesKey.colorByStratum'), disabled: !hasDesign },
                { value: 'one-color', label: t('speciesKey.colorByOneColor'), disabled: !hasDesign },
              ]}
              value={display.colorBy}
              onChange={(colorBy) => setPlantDisplayOptions({ colorBy })}
            />
          </div>
          {display.colorBy === 'one-color' && (
            <label className={styles.inlineField}>
              <span>{t('speciesKey.oneColor')}</span>
              <CanopiColorSwatchPicker
                value={display.oneColor}
                ariaLabel={t('speciesKey.oneColorLabel')}
                onChange={(oneColor) => setPlantDisplayOptions({ oneColor })}
              />
            </label>
          )}
          {display.colorBy === 'stratum' && <StratumLegend display={display} />}
          <Slider
            label={t('speciesKey.symbolSize')}
            min={PLANT_SYMBOL_SCALE_MIN * 100}
            max={PLANT_SYMBOL_SCALE_MAX * 100}
            step={10}
            value={sizePercent}
            disabled={!hasDesign}
            format={formatPercent}
            onInput={(percent) => setPlantDisplayOptions({ symbolScale: percent / 100 })}
          />
          <Switch
            label={t('speciesKey.outline')}
            checked={display.outline}
            disabled={!hasDesign}
            onChange={(outline) => setPlantDisplayOptions({ outline })}
          />
          <div className={styles.field}>
            <span className={styles.fieldLabel}>{t('speciesKey.labels')}</span>
            <SegmentedControl<PlantLabelMode>
              label={t('speciesKey.labels')}
              options={[
                { value: 'none', label: t('speciesKey.labelsNone'), disabled: !hasDesign },
                { value: 'codes', label: t('speciesKey.labelsCodes'), disabled: !hasDesign },
                { value: 'names', label: t('speciesKey.labelsNames'), disabled: !hasDesign },
              ]}
              value={display.labels}
              onChange={setPlantLabels}
            />
            <PlantLabelCoverageLine />
          </div>
          <Switch
            label={t('speciesKey.softenBackground')}
            hint={t('speciesKey.softenBackgroundHint')}
            checked={mapLayers.value.softenBackground}
            onChange={setSoftenBackground}
          />
          <p className={styles.hint}>{colorHint}</p>
        </div>

        <div className={styles.section}>
          <h3 className={styles.sectionTitle}>{t('displayOptions.crownsSection')}</h3>
          <Switch
            label={t('displayOptions.showCrowns')}
            checked={display.showCrowns}
            disabled={!hasDesign}
            onChange={(showCrowns) => setPlantDisplayOptions({ showCrowns })}
          />
          {display.showCrowns && (
            <div className={styles.field}>
              <span className={styles.fieldLabel}>{t('displayOptions.crownStyle')}</span>
              <SegmentedControl<CrownStyle>
                label={t('displayOptions.crownStyle')}
                options={crownStyleOptions}
                value={display.crownStyle}
                onChange={(crownStyle) => setPlantDisplayOptions({ crownStyle })}
              />
            </div>
          )}
          <Switch
            label={t('displayOptions.showTrunkDot')}
            checked={display.showTrunkDot}
            disabled={!hasDesign}
            onChange={(showTrunkDot) => setPlantDisplayOptions({ showTrunkDot })}
          />
        </div>

        <div className={styles.section}>
          <h3 className={styles.sectionTitle}>{t('displayOptions.zonesSection')}</h3>
          <Switch
            label={t('displayOptions.showZoneDimensions')}
            checked={display.showZoneDimensions}
            disabled={!hasDesign}
            onChange={(showZoneDimensions) => setPlantDisplayOptions({ showZoneDimensions })}
          />
          <Switch
            label={t('displayOptions.showZoneArea')}
            checked={display.showZoneArea}
            disabled={!hasDesign}
            onChange={(showZoneArea) => setPlantDisplayOptions({ showZoneArea })}
          />
          <Switch
            label={t('displayOptions.showZoneLabels')}
            checked={display.showZoneLabels}
            disabled={!hasDesign}
            onChange={(showZoneLabels) => setPlantDisplayOptions({ showZoneLabels })}
          />
        </div>

        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <h3 className={styles.sectionTitle}>{t('displayOptions.strataSection')}</h3>
            {hiddenStrata.size > 0 && (
              <button type="button" className={styles.linkButton} onClick={resetDisplayStrata}>
                {t('displayOptions.showAllStrata')}
              </button>
            )}
          </div>
          <div className={styles.chips} role="group" aria-label={t('displayOptions.strataSection')}>
            {STRATUM_COLOR_KEYS.map((key) => {
              const visible = !hiddenStrata.has(key)
              const label = stratumChipLabel(key)
              return (
                <button
                  key={key}
                  type="button"
                  className={styles.chip}
                  data-active={visible}
                  aria-pressed={visible}
                  onClick={() => toggleDisplayStratum(key)}
                >
                  <span
                    className={styles.chipDot}
                    aria-hidden="true"
                    style={{ background: stratumDisplayColor(key, display) }}
                  />
                  {label}
                </button>
              )
            })}
          </div>
          <p className={styles.hint}>{t('displayOptions.strataSessionHint')}</p>
        </div>
      </div>
    </section>
  )
}

function stratumChipLabel(key: StratumColorKey): string {
  return key === 'none' ? t('displayOptions.stratumUnassigned') : t(`filters.stratum_${key}`)
}

function formatPercent(percent: number): string {
  return formatLocalePercent(percent / 100, locale.value)
}

function StratumLegend({ display }: { readonly display: PlantDisplay }) {
  const recoloured = Object.keys(display.stratumColors).length > 0
  return (
    <div className={styles.legendBlock}>
      <ul className={styles.legend} aria-label={t('speciesKey.stratumLegend')}>
        {STRATUM_COLOR_KEYS.map((key) => {
          const label = key === 'none' ? t('speciesKey.noStratumYet') : t(`filters.stratum_${key}`)
          return (
            <li key={key}>
              <label className={styles.legendEntry}>
                <CanopiColorSwatchPicker
                  compact
                  value={stratumDisplayColor(key, display)}
                  ariaLabel={t('speciesKey.stratumColorOf', { stratum: label })}
                  onChange={(color) => setStratumDisplayColor(key, color)}
                />
                {label}
              </label>
            </li>
          )
        })}
      </ul>
      {recoloured && (
        <button type="button" className={styles.linkButton} onClick={resetStratumDisplayColors}>
          {t('speciesKey.resetStratumColors')}
        </button>
      )}
    </div>
  )
}

function PlantLabelCoverageLine() {
  const coverage = plantLabelCoverage()
  if (!coverage) return null
  return (
    <p className={styles.hint}>
      <span role="status">{coverage.text}</span>
      {coverage.zoomIn && <>
        {' · '}
        <button type="button" className={styles.inlineLink} onClick={zoomInForPlantLabels}>{coverage.zoomIn}</button>
      </>}
    </p>
  )
}
