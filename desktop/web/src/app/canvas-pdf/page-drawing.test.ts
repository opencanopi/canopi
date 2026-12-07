import { describe, expect, it } from 'vitest'
import type { PrintPlant } from '../../canvas/print'
import { drawMark } from './page-drawing'
import type { PdfOperation } from './types'

const PLANT: PrintPlant = {
  id: 'p1',
  canonicalName: 'Malus domestica',
  position: { x: 0, y: 0 },
  color: '#2d6a4f',
  symbol: 'circle',
  mark: [{ d: 'M 0 0 L 1 1', paint: 'symbol' }],
  pinnedName: false,
}

describe('PDF drawMark display options', () => {
  it('draws crown outline and trunk center staking dot when enabled', () => {
    const baseOps: PdfOperation[] = []
    drawMark(PLANT, 100, 100, 10, 1, baseOps)

    const withCrownAndDot: PdfOperation[] = []
    drawMark(PLANT, 100, 100, 10, 1, withCrownAndDot, {
      showCrowns: true,
      crownStyle: 'outline',
      showTrunkDot: true,
    })

    // Adds 1 crown path before the mark and 1 trunk dot path after the mark.
    expect(withCrownAndDot.length).toBe(baseOps.length + 2)
    const crown = withCrownAndDot[0]!
    expect(crown.kind).toBe('path')
    if (crown.kind === 'path') {
      expect(crown.stroke).toBe(PLANT.color)
      expect(crown.fill).toBeNull()
    }
    const trunkDot = withCrownAndDot[withCrownAndDot.length - 1]!
    expect(trunkDot.kind).toBe('path')
    if (trunkDot.kind === 'path') {
      expect(trunkDot.fill).toBe('#24211c')
    }
  })

  it('fills the crown circle when crownStyle is fill', () => {
    const ops: PdfOperation[] = []
    drawMark(PLANT, 100, 100, 10, 1, ops, {
      showCrowns: true,
      crownStyle: 'fill',
      showTrunkDot: false,
    })
    const crown = ops[0]!
    expect(crown.kind).toBe('path')
    if (crown.kind === 'path') {
      expect(crown.fill).toBe(PLANT.color)
    }
  })
})
