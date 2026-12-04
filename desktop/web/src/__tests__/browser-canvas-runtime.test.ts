import { describe, expect, it } from 'vitest'
import { createBrowserCanvasRuntimeAppAdapter } from '../editions/web/browser-canvas-runtime'

describe('browser Canvas Runtime composition', () => {
  it('exposes the shared Saved Object Stamp adapter (2.1-Q112)', () => {
    const adapter = createBrowserCanvasRuntimeAppAdapter()

    expect(adapter.presentationData?.plantLabels).toBeDefined()
    expect(adapter.presentationData?.speciesCache).toBeDefined()
    expect(adapter.savedObjectStamps?.saveCurrentSelection).toBeTypeOf('function')
  })
})
