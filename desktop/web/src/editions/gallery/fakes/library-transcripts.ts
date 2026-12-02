/**
 * editions/gallery/fakes/library-transcripts.ts: Named Data library transcripts for the UI gallery (N3).
 *
 * Each transcript is a recorded sequence of DataLibraryPort replies replayed via
 * `createTranscriptLibraryFake` when the gallery is opened with `?transcript=<name>`.
 */
import type { LibrarySnapshot } from '../../../generated/contracts'
import type { LibraryTranscriptStep } from './library-transcript.fake'

const GALLERY_ENGINES = {
  raster: { available: true, version: 'canopi-raster-engine (gallery)', detail: null },
  geolibre: { available: true, version: 'geolibre-cli 1.5.3', detail: null },
}

const EMPTY_LIBRARY: LibrarySnapshot = {
  items: [],
  engines: GALLERY_ENGINES,
}

const READY_GROUND_LIBRARY: LibrarySnapshot = {
  items: [
    {
      id: 'lidar-ground',
      name: 'IGN ground elevation',
      role: 'Source',
      item_type: { kind: 'Raster', quantity: 'GroundElevation' },
      units: 'm',
      state: 'Ready',
      generation_id: 'lidar-ground-g1',
      bounds: [12.9998, 22.9998, 13.0001, 23.0002],
      value_range: [131.2, 287.8],
      display_range: { min: 131.2, max: 287.8, basis: 'Exact' },
      resolution_m: 0.5,
      coverage_cells: '4000000',
      import_job: null,
      provenance: null,
      freshness: { state: 'Current' },
      run: null,
      offers: [],
      dependents: 0,
      created_at: '1789205400000',
    },
  ],
  engines: GALLERY_ENGINES,
}

const GALLERY_TRANSCRIPTS: Readonly<Record<string, readonly LibraryTranscriptStep[]>> = {
  empty: [
    { op: 'listLibrary', reply: EMPTY_LIBRARY },
  ],
  ready: [
    { op: 'listLibrary', reply: READY_GROUND_LIBRARY },
    { op: 'samplePoints', reply: [{ Values: { values: [184.6] } }] },
  ],
}

/** Returns the named gallery Data library transcript, or null when unset/unknown. */
export function galleryLibraryTranscript(name: string | null): readonly LibraryTranscriptStep[] | null {
  if (!name) return null
  return GALLERY_TRANSCRIPTS[name] ?? null
}
