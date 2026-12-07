// app/data-library/catchment-pick.ts
//
// Explicit state machine for Catchment "Pick on map" outlet selection (v2.2.0
// Stream A5-ui). Holds picked WGS84 GeoPoint outlets, hover cross-highlight
// state, and Esc-to-cancel wiring (ADR 0020).

import { computed, signal, type ReadonlySignal } from '@preact/signals'
import type { GeoPoint } from '../../types/design'
import { ESCAPE_PRIORITY, registerEscapeLayer } from '../keyboard/escape-chain'
import { sidePanel } from '../shell/state'

const DEFAULT_MAX_CATCHMENT_OUTLETS = 16

export interface CatchmentOutletPoint {
  readonly id: number
  readonly point: GeoPoint
  readonly elevationM?: number
  readonly snapped?: boolean
}

export type CatchmentOutletPickState =
  | { readonly kind: 'idle' }
  | {
      readonly kind: 'picking'
      readonly outlets: readonly CatchmentOutletPoint[]
      readonly hoveredId: number | null
      readonly maxOutlets: number
    }
  | {
      readonly kind: 'computing'
      readonly outlets: readonly CatchmentOutletPoint[]
    }

const rawState = signal<CatchmentOutletPickState>({ kind: 'idle' })

/** Live catchment outlet picking state for the Analyze tab and floating map chip. */
export const catchmentPickState: ReadonlySignal<CatchmentOutletPickState> = computed(() => {
  const current = rawState.value
  if (current.kind === 'picking' && sidePanel.value !== 'site-data') return { kind: 'idle' }
  return current
})

function nextOutletId(outlets: readonly CatchmentOutletPoint[]): number {
  return outlets.reduce((max, entry) => Math.max(max, entry.id), 0) + 1
}

export const catchmentPick = {
  start(maxOutlets = DEFAULT_MAX_CATCHMENT_OUTLETS, initialOutlets: readonly CatchmentOutletPoint[] = []): void {
    const cap = Math.max(1, Math.floor(maxOutlets))
    rawState.value = {
      kind: 'picking',
      outlets: initialOutlets.slice(0, cap),
      hoveredId: null,
      maxOutlets: cap,
    }
  },
  add(input: { readonly point: GeoPoint; readonly elevationM?: number; readonly snapped?: boolean }): CatchmentOutletPoint | null {
    const current = rawState.peek()
    if (current.kind !== 'picking') return null
    if (!Number.isFinite(input.point.lon) || !Number.isFinite(input.point.lat)) return null
    if (current.outlets.length >= current.maxOutlets) return null
    const added: CatchmentOutletPoint = {
      id: nextOutletId(current.outlets),
      point: { lon: input.point.lon, lat: input.point.lat },
      ...(input.elevationM !== undefined && Number.isFinite(input.elevationM) ? { elevationM: input.elevationM } : {}),
      ...(input.snapped !== undefined ? { snapped: input.snapped } : {}),
    }
    rawState.value = { ...current, outlets: [...current.outlets, added] }
    return added
  },
  remove(id: number): void {
    const current = rawState.peek()
    if (current.kind !== 'picking') return
    rawState.value = {
      ...current,
      outlets: current.outlets.filter((entry) => entry.id !== id),
      hoveredId: current.hoveredId === id ? null : current.hoveredId,
    }
  },
  setHovered(id: number | null): void {
    const current = rawState.peek()
    if (current.kind !== 'picking' || current.hoveredId === id) return
    rawState.value = { ...current, hoveredId: id }
  },
  finish(): readonly CatchmentOutletPoint[] {
    const current = rawState.peek()
    if (current.kind !== 'picking') return []
    if (current.outlets.length === 0) {
      rawState.value = { kind: 'idle' }
      return []
    }
    rawState.value = { kind: 'computing', outlets: current.outlets }
    return current.outlets
  },
  cancel(): void {
    if (rawState.peek().kind === 'idle') return
    rawState.value = { kind: 'idle' }
  },
}

// ADR 0020: unmodified Esc cancels active catchment picking from any non-modal, non-text focus.
registerEscapeLayer({
  priority: ESCAPE_PRIORITY.profile,
  isActive: () => rawState.peek().kind === 'picking',
  escape({ event, focus }) {
    if (focus === 'modal' || focus === 'text') return false
    if (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return false
    catchmentPick.cancel()
    return true
  },
})
