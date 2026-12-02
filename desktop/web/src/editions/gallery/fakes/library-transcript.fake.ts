/**
 * editions/gallery/fakes/library-transcript.fake.ts: Transcript-replay fake for DataLibraryPort (N3, contracts §7).
 *
 * Replays an ordered sequence of recorded DataLibraryPort replies or errors so gallery stories and tests
 * exercise the real Data library frontend against recorded native transcripts instead of ad-hoc mocks.
 */
import type { DataLibraryPort } from '../../../platform/library'

type LibraryTranscriptOp = Exclude<keyof DataLibraryPort, 'resolveAssetUrl'>

export type LibraryTranscriptStep<K extends LibraryTranscriptOp = LibraryTranscriptOp> =
  | { readonly op: K; readonly reply: Awaited<ReturnType<DataLibraryPort[K]>> }
  | { readonly op: K; readonly error: unknown }

interface RecordedLibraryCall {
  readonly op: LibraryTranscriptOp
  readonly args: readonly unknown[]
}

interface TranscriptLibraryFake extends DataLibraryPort {
  readonly calls: readonly RecordedLibraryCall[]
  remaining(): number
  reset(): void
}

export function createTranscriptLibraryFake(
  steps: readonly LibraryTranscriptStep[],
  options: { readonly resolveAssetUrl?: (path: string) => string } = {},
): TranscriptLibraryFake {
  const calls: RecordedLibraryCall[] = []
  let cursor = 0

  async function next<K extends LibraryTranscriptOp>(
    op: K,
    args: readonly unknown[],
  ): Promise<Awaited<ReturnType<DataLibraryPort[K]>>> {
    if (cursor >= steps.length) {
      throw new Error(`Library transcript exhausted before ${op}`)
    }
    const step = steps[cursor]!
    if (step.op !== op) {
      throw new Error(`Library transcript mismatch at step ${cursor}: expected ${step.op}, got ${op}`)
    }
    cursor += 1
    calls.push({ op, args })
    if ('error' in step) throw step.error
    return step.reply as Awaited<ReturnType<DataLibraryPort[K]>>
  }

  return {
    calls,
    remaining: () => steps.length - cursor,
    reset: () => {
      cursor = 0
      calls.length = 0
    },
    listLibrary: () => next('listLibrary', []),
    importItem: (...args) => next('importItem', args),
    retryImport: (...args) => next('retryImport', args),
    dismissImport: (...args) => next('dismissImport', args),
    renameItem: (...args) => next('renameItem', args),
    importCoverage: (...args) => next('importCoverage', args),
    diskUsage: () => next('diskUsage', []),
    deleteImpact: (...args) => next('deleteImpact', args),
    deleteItem: (...args) => next('deleteItem', args),
    cancelImport: (...args) => next('cancelImport', args),
    createAnalysis: (...args) => next('createAnalysis', args),
    rerunAnalysis: (...args) => next('rerunAnalysis', args),
    cancelAnalysisJob: (...args) => next('cancelAnalysisJob', args),
    processingHistory: (...args) => next('processingHistory', args),
    layerCollection: (...args) => next('layerCollection', args),
    samplePoints: (...args) => next('samplePoints', args),
    displayDescriptor: (...args) => next('displayDescriptor', args),
    pickGeotiffFiles: () => next('pickGeotiffFiles', []),
    showDataLibraryFolder: () => next('showDataLibraryFolder', []),
    resolveAssetUrl: options.resolveAssetUrl ?? ((path) => path),
  }
}
