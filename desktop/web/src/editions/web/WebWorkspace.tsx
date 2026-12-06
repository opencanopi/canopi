import { Suspense } from 'preact/compat'
import { useMemo } from 'preact/hooks'
export { WebCanvasWorkspace } from './WebCanvasWorkspace'
import { WebCanvasWorkspace } from './WebCanvasWorkspace'
import { WebLayersPanel } from './WebLayersPanel'
import { WebSpeciesCatalogPanel, WebSpeciesKeyPanel } from './WebSpeciesCatalogPanel'
import { DisplayOptionsPanel } from '../../components/panels/DisplayOptionsPanel'
import { BudgetPanel } from '../../components/panels/BudgetPanel'
import { CalendarPanel } from '../../components/panels/CalendarPanel'
import { ConsortiumPanel } from '../../components/panels/ConsortiumPanel'
import { DesignNotebookPanel } from '../../components/panels/DesignNotebookPanel'
import { StoriesPanel } from '../../components/panels/StoriesPanel'
import { retryableLazy } from '../../failures/lazy'
import { SurfaceBoundary } from '../../components/shared/SurfaceBoundary'
import { closeDataDialog, closeDataLibrary, dataDialog, libraryView } from '../../app/data-library/library-navigation'

const LazySiteDataPanel = retryableLazy(async () => ({ default: (await import('./site-data-surfaces')).SiteDataPanel }))
const LazyDataDialogs = retryableLazy(async () => ({ default: (await import('./site-data-surfaces')).DataDialogs }))
import {
  WorkspaceComposition,
  type WorkspacePanelProjection,
  type WorkspaceSurfaces,
} from '../../components/workspace/WorkspaceComposition'
import type { PanelRailCommand } from '../../components/shared/PanelRail'
import { PhoneContextBar } from '../../components/canvas/PhoneContextBar'
import { ToolOptions } from '../../components/canvas/ToolCard'
import { designSessionStore } from '../../app/document-session/store'

export function WebWorkspace({
  panelProjection,
  phoneTabs,
}: {
  readonly panelProjection: WorkspacePanelProjection
  /** The side panel commands, as the phone sheet's tabs. */
  readonly phoneTabs: readonly PanelRailCommand[]
}) {
  const surfaces = useMemo<WorkspaceSurfaces>(() => {
    const Canvas = () => <WebCanvasWorkspace />
    return {
      primary: {
        canvas: Canvas,
      },
      side: {
        'species-key': WebSpeciesKeyPanel,
        'display-options': DisplayOptionsPanel,
        layers: WebLayersPanel,
        'site-data': () => <Suspense fallback={null}><LazySiteDataPanel /></Suspense>,
        calendar: CalendarPanel,
        budget: BudgetPanel,
        consortium: ConsortiumPanel,
        stories: StoriesPanel,
        'plant-db': WebCatalog,
        favorites: WebFavorites,
        'design-notebook': WebDesignNotebook,
      },
    }
  }, [])

  return (
    <>
      <WorkspaceComposition
        panelProjection={panelProjection}
        surfaces={surfaces}
        responsive
        phoneTabs={phoneTabs}
        phoneBar={<WebPhoneBar />}
        phoneOptions={<ToolOptions />}
      />
      {(libraryView.value || dataDialog.value) && (
        <SurfaceBoundary surface="data-dialogs" onClose={() => { closeDataDialog(); closeDataLibrary() }}>
          <Suspense fallback={null}>
            <LazyDataDialogs />
          </Suspense>
        </SurfaceBoundary>
      )}
    </>
  )
}

/** The phone's context bar while a Design is open; the start screen has none. The UI gallery's Web workspace mounts it too. */
export function WebPhoneBar() {
  return designSessionStore.currentDesign.value === null ? null : <PhoneContextBar />
}

function WebCatalog() {
  return <WebSpeciesCatalogPanel mode="catalog" />
}

function WebFavorites() {
  return <WebSpeciesCatalogPanel mode="favorites" />
}

function WebDesignNotebook() {
  return <DesignNotebookPanel />
}
