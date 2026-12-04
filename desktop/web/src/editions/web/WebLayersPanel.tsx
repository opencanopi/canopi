import { useEffect } from 'preact/hooks'
import { LayerPanel, type SiteDataSummary } from '../../components/canvas/LayerPanel'
import { LAYER_PANEL_ACTIONS } from '../../app/canvas-layer-presentation/panel-actions'
import { readCanvasLayerPresentation } from '../../app/canvas-layer-presentation/presentation'
import { readCurrentCanvasLayerStatuses, retryCurrentCanvasLayer } from '../../app/canvas-map-surface/host-view'
import { openSettingsDialog } from '../../app/shell/dialogs'
import { currentDesign } from '../../app/document-session/store'
import { setSiteDataShown } from '../../app/data-library/actions'
import { openSiteDataPanel } from '../../app/data-library/library-navigation'
import { installLidarLibraryObserver, isMissing, readCurrentLidarPresentation } from '../../app/data-library/library-store'
import { t } from '../../i18n'

/** Web draws Background (Satellite, Street map or None) and Terrain (Contours, Relief; 2.1-Q25). */
const WEB_REFERENCE_ROWS: ReadonlySet<string> = new Set(['basemap', 'satellite', 'contours', 'hillshade'])

/** Web Layers: the shared panel with the live Site data summary row (2.1-Q122). */
export function WebLayersPanel() {
  useEffect(() => installLidarLibraryObserver(), [])
  const rows = readCanvasLayerPresentation(readCurrentCanvasLayerStatuses()).rows.filter((row) =>
    row.authority === 'scene' || WEB_REFERENCE_ROWS.has(row.id))
  const actions = {
    ...LAYER_PANEL_ACTIONS,
    openSatelliteSettings: () => openSettingsDialog({ section: 'map' }),
    retryLayer: retryCurrentCanvasLayer,
  }
  return <LayerPanel rows={rows} actions={actions} siteData={webSiteDataSummary()} />
}

function webSiteDataSummary(): SiteDataSummary {
  const items = readCurrentLidarPresentation()
  return {
    kind: 'available',
    count: items.length,
    shown: items.filter((item) => item.shown && !isMissing(item)).length,
    visible: currentDesign.value?.site_data?.visible ?? true,
    command: {
      label: t('canvas.layers.siteData'),
    },
    setVisible: setSiteDataShown,
    open: openSiteDataPanel,
  }
}
