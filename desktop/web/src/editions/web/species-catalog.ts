import type { SpeciesCatalogWorkbench } from '../../app/plant-browser'
import { createBrowserSpeciesCatalogRuntime } from './species-catalog-runtime'
import { reportFailure } from '../../failures/report'

const liveSpeciesCatalog = createBrowserSpeciesCatalogRuntime()

export const speciesCatalogWorkbench: SpeciesCatalogWorkbench = liveSpeciesCatalog.workbench

if (import.meta.hot) {
  import.meta.hot.dispose(async () => {
    try {
      await liveSpeciesCatalog.dispose()
    } catch (error) {
      reportFailure(error, { shown: 'none', source: 'plant-catalog', echo: ['Failed to dispose Web Species Catalog:', error] })
    }
  })
}
