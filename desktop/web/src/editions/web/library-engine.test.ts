import { describe, expect, it } from 'vitest'
import { createBrowserDataLibraryPort } from './data-library'
import { createWebTerrainEngineRunner, probeWebLibraryLimit } from './library-engine'

type TerrainKernelBackend = Parameters<typeof createWebTerrainEngineRunner>[0]['backend']
type WebJobState = Parameters<NonNullable<Parameters<typeof createWebTerrainEngineRunner>[0]['onStateChange']>>[1]

function createStubTerrainBackend(): TerrainKernelBackend {
  return {
    slopeWindow(elevations) {
      return new Float32Array(elevations.length).fill(45)
    },
    aspectWindow(elevations) {
      return new Float32Array(elevations.length).fill(90)
    },
    frostPocketsWindow(elevations) {
      return new Float32Array(elevations.length).fill(2)
    },
  }
}

describe('Web Data library terrain engine runner & measured limit probe (2.1.3 N5b)', () => {
  it('probes browser storage quota and caps maxImportBytes at 25% of quota or default cap', async () => {
    const constrained = await probeWebLibraryLimit({
      estimate: async () => ({ quota: 80 * 1024 * 1024, usage: 0 }),
      now: () => '2026-12-04T00:00:00.000Z',
    })
    expect(constrained.maxImportBytes).toBe(20 * 1024 * 1024)
    expect(constrained.quotaBytes).toBe(80 * 1024 * 1024)
    expect(constrained.measuredAt).toBe('2026-12-04T00:00:00.000Z')

    const spacious = await probeWebLibraryLimit({
      estimate: async () => ({ quota: 2 * 1024 * 1024 * 1024, usage: 0 }),
    })
    expect(spacious.maxImportBytes).toBe(100 * 1024 * 1024)

    const fallback = await probeWebLibraryLimit({
      estimate: async () => {
        throw new Error('Private mode estimate refused')
      },
    })
    expect(fallback.maxImportBytes).toBe(100 * 1024 * 1024)
    expect(fallback.quotaBytes).toBeNull()

    const defaultProbe = await probeWebLibraryLimit()
    expect(defaultProbe.maxImportBytes).toBeGreaterThan(0)
  })

  it('refuses whole-grid runs over maxWholeGridCells with over_web_limit{limit}', async () => {
    const runner = createWebTerrainEngineRunner({
      backend: createStubTerrainBackend(),
      maxWholeGridCells: 10,
    })
    const result = await runner.run({
      jobId: 'job-big',
      sourceItemId: 'item-1',
      kind: 'slope',
      elevations: new Float32Array(16),
      width: 4,
      height: 4,
      cellX: 1,
      cellY: 1,
    })
    expect(result.state).toBe('Failed')
    expect(result.error).toMatchObject({ code: 'over_web_limit', limit: 10 })
  })

  it('runs slope, aspect, and frost_pockets and transitions Queued -> Running -> Settling -> Succeeded', async () => {
    const transitions: WebJobState[] = []
    const runner = createWebTerrainEngineRunner({
      backend: createStubTerrainBackend(),
      onStateChange: (_id, state) => transitions.push(state),
    })

    const dem = new Float32Array(25)
    const slope = await runner.run({ jobId: 'j-slope', sourceItemId: 's1', kind: 'slope', elevations: dem, width: 5, height: 5, cellX: 1, cellY: 1 })
    expect(slope.state).toBe('Succeeded')
    expect(slope.values?.[12]).toBe(45)
    expect(transitions).toEqual(['Queued', 'Running', 'Settling', 'Succeeded'])

    const aspect = await runner.run({ jobId: 'j-aspect', sourceItemId: 's1', kind: 'aspect', elevations: dem, width: 5, height: 5, cellX: 1, cellY: 1 })
    expect(aspect.state).toBe('Succeeded')
    expect(aspect.values?.[12]).toBe(90)

    const frost = await runner.run({ jobId: 'j-frost', sourceItemId: 's1', kind: 'frost_pockets', elevations: dem, width: 5, height: 5, cellX: 1, cellY: 1, radiusCells: 1 })
    expect(frost.state).toBe('Succeeded')
    expect(frost.values?.[12]).toBe(2)
  })

  it('cancels while Queued (no duplicate transition), cancels/interrupts while Running, and ignores cancel while Settling', async () => {
    const queuedTransitions: WebJobState[] = []
    const runner = createWebTerrainEngineRunner({
      backend: createStubTerrainBackend(),
      onStateChange: (id, state) => {
        if (id === 'j-q') queuedTransitions.push(state)
      },
    })
    const dem = new Float32Array(9)

    // Cancel while Queued: exact ['Queued', 'Cancelled'] transitions
    const queuedResult = await runner.run(
      { jobId: 'j-q', sourceItemId: 's1', kind: 'slope', elevations: dem, width: 3, height: 3, cellX: 1, cellY: 1 },
      { beforeCompute: async () => { expect(runner.cancel('j-q')).toBe(true) } },
    )
    expect(queuedResult.state).toBe('Cancelled')
    expect(queuedTransitions).toEqual(['Queued', 'Cancelled'])

    // Cancel while Running (async worker backend)
    let releaseRunningCancel!: () => void
    const asyncCancelRunner = createWebTerrainEngineRunner({
      backend: {
        ...createStubTerrainBackend(),
        slopeWindow: (elevs) => new Promise<Float32Array>((resolve) => {
          releaseRunningCancel = () => resolve(new Float32Array(elevs.length))
        }),
      },
    })
    const runningCancelPromise = asyncCancelRunner.run({
      jobId: 'j-run-cancel', sourceItemId: 's1', kind: 'slope', elevations: dem, width: 3, height: 3, cellX: 1, cellY: 1,
    })
    await Promise.resolve()
    expect(asyncCancelRunner.getState('j-run-cancel')).toBe('Running')
    expect(asyncCancelRunner.cancel('j-run-cancel')).toBe(true)
    releaseRunningCancel()
    expect((await runningCancelPromise).state).toBe('Cancelled')

    // Interrupt while Running (lock steal / "Use here")
    let releaseRunningInterrupt!: () => void
    const asyncInterruptRunner = createWebTerrainEngineRunner({
      backend: {
        ...createStubTerrainBackend(),
        slopeWindow: (elevs) => new Promise<Float32Array>((resolve) => {
          releaseRunningInterrupt = () => resolve(new Float32Array(elevs.length))
        }),
      },
    })
    const runningInterruptPromise = asyncInterruptRunner.run({
      jobId: 'j-run-int', sourceItemId: 's1', kind: 'slope', elevations: dem, width: 3, height: 3, cellX: 1, cellY: 1,
    })
    await Promise.resolve()
    expect(asyncInterruptRunner.getState('j-run-int')).toBe('Running')
    expect(asyncInterruptRunner.interruptAllRunning()).toEqual(['j-run-int'])
    releaseRunningInterrupt()
    expect((await runningInterruptPromise).state).toBe('Interrupted')

    // Cancel while Settling is ignored
    const settlingResult = await runner.run(
      { jobId: 'j-s', sourceItemId: 's1', kind: 'slope', elevations: dem, width: 3, height: 3, cellX: 1, cellY: 1 },
      { beforeSettle: async () => { expect(runner.cancel('j-s')).toBe(false) } },
    )
    expect(settlingResult.state).toBe('Succeeded')
  })

  it('refuses deleteItem on BrowserDataLibraryPort while an analysis job is active and allows it after settlement', async () => {
    const port = createBrowserDataLibraryPort()
    const { itemId } = await port.admitImportBytes('Parcel DEM', new Uint8Array([1, 2, 3]), 'GroundElevation')

    const runner = createWebTerrainEngineRunner({
      backend: createStubTerrainBackend(),
      onJobStart: (srcId, jobId) => port.markJobActive(srcId, jobId),
      onJobFinish: (srcId, jobId) => port.markJobFinished(srcId, jobId),
    })

    const res = await runner.run(
      { jobId: 'j-del', sourceItemId: itemId, kind: 'slope', elevations: new Float32Array(9), width: 3, height: 3, cellX: 1, cellY: 1 },
      {
        beforeCompute: async () => {
          await expect(port.deleteItem(itemId)).rejects.toThrow('active job')
        },
      },
    )
    expect(res.state).toBe('Succeeded')
    await port.deleteItem(itemId)
    expect((await port.listLibrary()).items).toHaveLength(0)
    port.dispose()

    // Wired terrainRunner on BrowserDataLibraryPort + backend error path
    const wiredPort = createBrowserDataLibraryPort({
      terrainBackend: {
        ...createStubTerrainBackend(),
        slopeWindow: () => {
          throw new Error('WASM OOM')
        },
      },
      useOpfs: true,
    })
    expect(wiredPort.terrainRunner).not.toBeNull()
    const failed = await wiredPort.terrainRunner!.run({
      jobId: 'j-err', sourceItemId: 's1', kind: 'slope', elevations: new Float32Array(9), width: 3, height: 3, cellX: 1, cellY: 1,
    })
    expect(failed.state).toBe('Failed')
    expect(failed.error?.message).toBe('WASM OOM')
    wiredPort.dispose()
  })
})
