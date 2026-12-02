import { describe, expect, it } from 'vitest'
import { librarySnapshot } from '../../../__tests__/support/library-fixtures'
import { createTranscriptLibraryFake } from './library-transcript.fake'

const EMPTY_SNAPSHOT = librarySnapshot([])

describe('createTranscriptLibraryFake (N3 gallery transcript replay)', () => {
  it('replays recorded DataLibraryPort replies in order and records calls', async () => {
    const fake = createTranscriptLibraryFake([
      { op: 'listLibrary', reply: EMPTY_SNAPSHOT },
      { op: 'renameItem', reply: undefined },
      { op: 'samplePoints', reply: [{ Values: { values: [12.5] } }] },
    ])

    expect(fake.remaining()).toBe(3)
    expect(await fake.listLibrary()).toEqual(EMPTY_SNAPSHOT)
    expect(await fake.renameItem('item-1', 'Renamed')).toBeUndefined()
    expect(await fake.samplePoints({ targets: [], points: [[1, 2]] })).toEqual([{ Values: { values: [12.5] } }])
    expect(fake.remaining()).toBe(0)
    expect(fake.calls.map((c) => c.op)).toEqual(['listLibrary', 'renameItem', 'samplePoints'])
    expect(fake.calls[1]?.args).toEqual(['item-1', 'Renamed'])
  })

  it('rejects with the recorded error when a transcript step carries an error', async () => {
    const fake = createTranscriptLibraryFake([
      { op: 'deleteItem', error: new Error('item is busy') },
    ])

    await expect(fake.deleteItem('item-1')).rejects.toThrow('item is busy')
    expect(fake.remaining()).toBe(0)
  })

  it('fails loudly on op mismatch or exhausted transcript, and supports reset', async () => {
    const fake = createTranscriptLibraryFake([
      { op: 'listLibrary', reply: EMPTY_SNAPSHOT },
    ])

    await expect(fake.diskUsage()).rejects.toThrow(/expected listLibrary, got diskUsage/)
    expect(await fake.listLibrary()).toEqual(EMPTY_SNAPSHOT)
    await expect(fake.listLibrary()).rejects.toThrow(/transcript exhausted/)

    fake.reset()
    expect(fake.remaining()).toBe(1)
    expect(fake.calls).toHaveLength(0)
    expect(await fake.listLibrary()).toEqual(EMPTY_SNAPSHOT)
    expect(fake.resolveAssetUrl('/tmp/a.tif')).toBe('/tmp/a.tif')
  })
})
