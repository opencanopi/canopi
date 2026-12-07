// Production CSP rejects Pixi's generated functions; its shim avoids eval.
import 'pixi.js/unsafe-eval'
import { Container, type Text } from 'pixi.js'
import { CANVAS_CHROME_FONT_FAMILY } from '../../chrome-fonts'
import { formatArea, formatLength, type UnitSystem } from '../../../utils/format'
import { getSceneLayerStyle, getMapTextColor } from '../scene-visuals'
import type { ScenePoint, SceneZoneEntity } from '../scene'
import {
  getZoneEdges,
  getZoneOutlinePoints,
  getZoneWorldBounds,
  isZoneClosed,
  polygonArea,
} from '../zone-geometry'
import { labelHaloStroke, setTextStyle, toPixiColor } from './scene-paint'
import type { SceneRendererSnapshot } from './scene-types'

export interface ZoneOverlayLabel {
  readonly id: string
  readonly text: string
  readonly anchor: ScenePoint
  readonly offsetY: number
  readonly kind: 'name' | 'area' | 'edge'
}

function appendZoneLabels(
  labels: ZoneOverlayLabel[],
  zone: SceneZoneEntity,
  opts: { showZoneLabels: boolean; showZoneArea: boolean; showZoneDimensions: boolean; unitSystem: UnitSystem; locale: string },
): void {
  const bounds = getZoneWorldBounds(zone)
  if (!bounds) return
  const center: ScenePoint = { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 }
  const trimmedName = (zone.name ?? '').trim()
  const hasName = opts.showZoneLabels && trimmedName.length > 0
  const areaSqM = opts.showZoneArea && isZoneClosed(zone) ? polygonArea(getZoneOutlinePoints(zone)) : 0
  const hasArea = Number.isFinite(areaSqM) && areaSqM > 0

  if (hasName) {
    labels.push({ id: `zone-name:${zone.id}`, text: trimmedName, anchor: center, offsetY: hasArea ? -8 : 0, kind: 'name' })
  }
  if (hasArea) {
    labels.push({ id: `zone-area:${zone.id}`, text: formatArea(areaSqM, opts.unitSystem, opts.locale), anchor: center, offsetY: hasName ? 8 : 0, kind: 'area' })
  }
  if (!opts.showZoneDimensions) return
  const edges = getZoneEdges(zone)
  for (let i = 0; i < edges.length; i += 1) {
    const edge = edges[i]
    if (!edge) continue
    const [a, b] = edge
    const lengthMeters = Math.hypot(b.x - a.x, b.y - a.y)
    if (!Number.isFinite(lengthMeters) || lengthMeters < 0.01) continue
    labels.push({
      id: `zone-edge:${zone.id}:${i}`,
      text: formatLength(lengthMeters, opts.unitSystem, opts.locale),
      anchor: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 },
      offsetY: 0,
      kind: 'edge',
    })
  }
}

/**
 * Pure projection of zone display-option labels (name, area, edge dimensions)
 * for the active snapshot. Respects Zones layer visibility and unit/locale settings.
 */
export function buildZoneOverlayLabels(snapshot: SceneRendererSnapshot): ZoneOverlayLabel[] {
  const { showZoneLabels, showZoneArea, showZoneDimensions } = snapshot.plantDisplay
  if (!showZoneLabels && !showZoneArea && !showZoneDimensions) return []
  const zonesStyle = getSceneLayerStyle(snapshot.scene, 'zones')
  if (!zonesStyle.visible || zonesStyle.opacity <= 0) return []
  const opts = {
    showZoneLabels,
    showZoneArea,
    showZoneDimensions,
    unitSystem: snapshot.unitSystem ?? 'metric',
    locale: snapshot.locale ?? 'en',
  }
  const labels: ZoneOverlayLabel[] = []
  for (const zone of snapshot.scene.zones) appendZoneLabels(labels, zone, opts)
  return labels
}

export interface ZoneOverlayLayer {
  readonly root: Container
  sync(labels: readonly ZoneOverlayLabel[], snapshot: SceneRendererSnapshot): void
  place(projected: Float32Array): void
  anchors(): readonly ScenePoint[]
  dispose(): void
}

export function createZoneOverlayLayer(options: { readonly createText: () => Text }): ZoneOverlayLayer {
  const root = new Container()
  const textById = new Map<string, Text>()
  let currentLabels: readonly ZoneOverlayLabel[] = []
  let lastFontEpoch: number | undefined

  return {
    root,
    sync(labels, snapshot) {
      currentLabels = labels
      if (lastFontEpoch !== undefined && snapshot.annotationFontEpoch !== lastFontEpoch) {
        for (const node of textById.values()) {
          node.removeFromParent()
          node.destroy()
        }
        textById.clear()
      }
      lastFontEpoch = snapshot.annotationFontEpoch
      const keep = new Set(labels.map((label) => label.id))
      for (const [id, node] of textById) {
        if (!keep.has(id)) {
          node.removeFromParent()
          node.destroy()
          textById.delete(id)
        }
      }
      const ink = toPixiColor(getMapTextColor(snapshot.backdropInk))
      for (const label of labels) {
        let node = textById.get(label.id)
        if (!node) {
          node = options.createText()
          node.anchor.set(0.5, 0.5)
          root.addChild(node)
          textById.set(label.id, node)
        }
        const fontSize = label.kind === 'name' ? 12 : 11
        node.text = label.text
        setTextStyle(node, {
          fontFamily: CANVAS_CHROME_FONT_FAMILY,
          fontSize,
          fontWeight: label.kind === 'name' ? '600' : '400',
          fill: ink,
          stroke: labelHaloStroke(fontSize, snapshot.backdropInk),
        })
      }
    },
    anchors() {
      return currentLabels.map((label) => label.anchor)
    },
    place(projected) {
      for (let i = 0; i < currentLabels.length; i += 1) {
        const label = currentLabels[i]
        if (!label) continue
        const node = textById.get(label.id)
        if (!node) continue
        node.position.set(projected[i * 2] ?? 0, (projected[i * 2 + 1] ?? 0) + label.offsetY)
      }
    },
    dispose() {
      for (const node of textById.values()) {
        node.removeFromParent()
        node.destroy()
      }
      textById.clear()
      currentLabels = []
    },
  }
}
