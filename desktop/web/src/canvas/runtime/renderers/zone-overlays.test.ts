// @vitest-environment jsdom

import 'pixi.js/unsafe-eval'
import { describe, expect, it, vi } from 'vitest'
import { DEFAULT_PLANT_DISPLAY, normalizePlantDisplay } from '../plant-display'
import { getCanvasPlantNameLabels } from '../automatic-detail'
import { drawPlantGlyph } from './billboard-layer'
import { buildZoneOverlayLabels, createZoneOverlayLayer } from './zone-overlays'
import type { SceneRendererSnapshot } from './scene-types'
import type { PlantPresentationEntry } from '../plant-presentation'
import { Text, type GraphicsContext } from 'pixi.js'
import { readCanvasPaintTokens } from '../../theme-refresh'
import { getMapBackdropInk } from '../scene-visuals'

function baseSnapshot(overrides: Partial<SceneRendererSnapshot> = {}): SceneRendererSnapshot {
  return {
    speciesFocus: { canonicalName: null },
    scene: {
      layers: [
        { kind: 'layer', name: 'zones', visible: true, locked: false, opacity: 1 },
        { kind: 'layer', name: 'plants', visible: true, locked: false, opacity: 1 },
      ],
      zones: [
        {
          kind: 'zone',
          id: 'z1',
          name: 'Orchard',
          zoneType: 'polygon',
          points: [
            { x: 0, y: 0 },
            { x: 10, y: 0 },
            { x: 10, y: 5 },
            { x: 0, y: 5 },
          ],
          rotationDeg: 0,
          fillColor: '#3e8e4e',
          opacity: 0.25,
          notes: null,
          locked: false,
        },
      ],
      plants: [
        {
          kind: 'plant',
          id: 'p1',
          canonicalName: 'Castanea sativa',
          commonName: 'Sweet chestnut',
          position: { x: 2, y: 2 },
          canopySpreadM: 6,
          rotationDeg: 0,
          color: '#3e8e4e',
          symbol: 'conifer',
          notes: null,
          plantedDate: null,
          quantity: 1,
          locked: false,
          pinnedName: true,
        },
      ],
      annotations: [],
      measurementGuides: [],
      groups: [],
      plantSpeciesCodes: { 'Castanea sativa': 'CS' },
      plantSpeciesColors: {},
      plantSpeciesSymbols: {},
    },
    revealedAnnotationId: null,
    selectionLabelPlantIds: new Set(),
    selectedPlantIds: new Set(),
    selectedZoneIds: new Set(),
    selectedAnnotationIds: new Set(),
    selectedMeasurementGuideIds: new Set(),
    highlightedPlantIds: new Set(),
    highlightedZoneIds: new Set(),
    speciesCache: new Map(),
    localizedCommonNames: new Map(),
    hoveredCanonicalName: null,
    hoverTarget: null,
    plantDisplay: DEFAULT_PLANT_DISPLAY,
    mapBackdrop: 'basemap',
    backdropInk: getMapBackdropInk('basemap'),
    paintTokens: readCanvasPaintTokens(),
    annotationFontEpoch: 0,
    unitSystem: 'metric',
    locale: 'en',
    ...overrides,
  }
}

describe('zone overlay labels', () => {
  it('emits zone name, area, and edge dimensions formatted in metric or imperial', () => {
    const off = buildZoneOverlayLabels(baseSnapshot())
    expect(off).toEqual([])

    const metric = buildZoneOverlayLabels(baseSnapshot({
      plantDisplay: normalizePlantDisplay({
        showZoneLabels: true,
        showZoneArea: true,
        showZoneDimensions: true,
      }),
      unitSystem: 'metric',
      locale: 'en',
    }))
    expect(metric.find((l) => l.kind === 'name')?.text).toBe('Orchard')
    expect(metric.find((l) => l.kind === 'area')?.text).toContain('50')
    expect(metric.filter((l) => l.kind === 'edge').map((l) => l.text)).toEqual(['10 m', '5.0 m', '10 m', '5.0 m'])

    const imperial = buildZoneOverlayLabels(baseSnapshot({
      plantDisplay: normalizePlantDisplay({ showZoneDimensions: true }),
      unitSystem: 'us_customary',
      locale: 'en',
    }))
    expect(imperial.filter((l) => l.kind === 'edge')[0]?.text).toMatch(/ft/)
  })

  it('hides all zone overlay labels when the Zones layer is hidden', () => {
    const snap = baseSnapshot({
      plantDisplay: normalizePlantDisplay({ showZoneLabels: true, showZoneArea: true, showZoneDimensions: true }),
    })
    snap.scene.layers[0] = { ...snap.scene.layers[0]!, visible: false }
    expect(buildZoneOverlayLabels(snap)).toEqual([])
  })

  it('syncs, places, updates, and disposes Pixi text nodes in createZoneOverlayLayer', () => {
    const created: Text[] = []
    const layer = createZoneOverlayLayer({
      createText: () => {
        const node = new Text()
        created.push(node)
        return node
      },
    })
    const snap = baseSnapshot({
      plantDisplay: normalizePlantDisplay({ showZoneLabels: true, showZoneArea: true }),
    })
    const labels = buildZoneOverlayLabels(snap)
    layer.sync(labels, snap)
    expect(layer.anchors()).toHaveLength(2)
    layer.place(new Float32Array([100, 200, 100, 200]))
    expect(created[0]!.position.x).toBe(100)
    expect(created[0]!.position.y).toBe(192)
    expect(created[1]!.position.y).toBe(208)

    // Syncing with fewer labels removes stale nodes; dispose cleans up the rest.
    layer.sync(labels.slice(0, 1), snap)
    expect(layer.root.children).toHaveLength(1)
    layer.dispose()
    expect(layer.root.children).toHaveLength(0)

    // Unnamed / degenerate zones and zero-length edges are skipped cleanly.
    const { unitSystem: _u, locale: _l, ...rest } = baseSnapshot({
      plantDisplay: normalizePlantDisplay({ showZoneLabels: true, showZoneArea: true, showZoneDimensions: true }),
    })
    const edgeCaseSnap: SceneRendererSnapshot = rest
    edgeCaseSnap.scene.zones.push({
      kind: 'zone',
      id: 'z-degenerate',
      name: null,
      zoneType: 'line',
      points: [{ x: 1, y: 1 }, { x: 1, y: 1 }],
      rotationDeg: 0,
      fillColor: '#000',
      opacity: 0.5,
      notes: null,
      locked: false,
    })
    expect(buildZoneOverlayLabels(edgeCaseSnap).some((l) => l.id.includes('z-degenerate'))).toBe(false)
  })
})

describe('drawPlantGlyph crowns and trunk center dot', () => {
  function mockGraphics() {
    const circles: Array<{ x: number; y: number; r: number }> = []
    const ctx = {
      circle: vi.fn((x: number, y: number, r: number) => {
        circles.push({ x, y, r })
        return ctx
      }),
      fill: vi.fn(() => ctx),
      stroke: vi.fn(() => ctx),
      moveTo: vi.fn(() => ctx),
      lineTo: vi.fn(() => ctx),
      bezierCurveTo: vi.fn(() => ctx),
      closePath: vi.fn(() => ctx),
    }
    return { ctx: ctx as unknown as GraphicsContext, circles }
  }

  function makeEntry(symbol: 'round' | 'conifer'): PlantPresentationEntry {
    return {
      plant: baseSnapshot().scene.plants[0]!,
      symbol,
      color: '#3e8e4e',
      radiusWorld: 1.5,
      radiusScreenPx: 20,
      glyphRadiusPx: 20,
      dot: false,
      selected: false,
      highlighted: false,
      hovered: false,
      opacity: 1,
    } as unknown as PlantPresentationEntry
  }

  it('draws crown circle (outline and fill) and trunk dot on both round and non-round symbols', () => {
    const round = mockGraphics()
    drawPlantGlyph(round.ctx, makeEntry('round'), 'basemap', {
      outline: true,
      showCrowns: true,
      crownStyle: 'outline',
      showTrunkDot: true,
    })
    // Crown (20 * 1.45 = 29), body, and trunk dot (20 * 0.14 = 2.8)
    expect(round.circles.some((c) => Math.abs(c.r - 29) < 0.01)).toBe(true)
    expect(round.circles.some((c) => Math.abs(c.r - 2.8) < 0.01)).toBe(true)

    const conifer = mockGraphics()
    drawPlantGlyph(conifer.ctx, makeEntry('conifer'), 'basemap', {
      outline: true,
      showCrowns: true,
      crownStyle: 'fill',
      showTrunkDot: true,
    })
    expect(conifer.circles.some((c) => Math.abs(c.r - 29) < 0.01)).toBe(true)
    expect(conifer.circles.some((c) => Math.abs(c.r - 2.8) < 0.01)).toBe(true)
  })
})

describe('strata filter hides plant labels', () => {
  it('omits labels for plants in hiddenStrata', () => {
    const visible = getCanvasPlantNameLabels(baseSnapshot({
      plantDisplay: normalizePlantDisplay({
        labels: 'names',
        strata: new Map([['Castanea sativa', 'emergent']]),
        hiddenStrata: new Set(),
      }),
    }), 120)
    expect(visible.length).toBe(1)

    const hidden = getCanvasPlantNameLabels(baseSnapshot({
      plantDisplay: normalizePlantDisplay({
        labels: 'names',
        strata: new Map([['Castanea sativa', 'emergent']]),
        hiddenStrata: new Set(['emergent']),
      }),
    }), 120)
    expect(hidden).toEqual([])
  })
})

describe('zone overlay opacity and font epoch', () => {
  it('returns no labels when zones layer opacity is 0', () => {
    const snap = baseSnapshot()
    const zeroOpacity = baseSnapshot({
      scene: {
        ...snap.scene,
        layers: snap.scene.layers.map((layer) => (layer.name === 'zones' ? { ...layer, opacity: 0 } : layer)),
      },
    })
    expect(buildZoneOverlayLabels(zeroOpacity)).toEqual([])
  })

  it('rebuilds cached text nodes when annotationFontEpoch increments', () => {
    const destroyed: number[] = []
    let count = 0
    const layer = createZoneOverlayLayer({
      createText: () => {
        const id = ++count
        const node = Object.assign(new Text(), { text: '' })
        const origDestroy = node.destroy.bind(node)
        node.destroy = () => { destroyed.push(id); origDestroy() }
        return node
      },
    })
    const snap1 = baseSnapshot({
      annotationFontEpoch: 1,
      plantDisplay: normalizePlantDisplay({ showZoneLabels: true }),
    })
    const labels = buildZoneOverlayLabels(snap1)
    expect(labels.length).toBeGreaterThan(0)
    layer.sync(labels, snap1)
    const initialCount = count
    expect(destroyed).toEqual([])
    layer.sync(labels, baseSnapshot({ annotationFontEpoch: 2 }))
    expect(destroyed.length).toBe(initialCount)
    expect(count).toBe(initialCount * 2)
    layer.dispose()
  })
})
