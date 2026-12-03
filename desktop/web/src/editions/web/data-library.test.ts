import { describe, expect, it } from 'vitest'
import { createBrowserDataLibraryPort } from './data-library'

describe('Web DataLibraryPort browser adapter (2.1-M132, 2.1-Q114, 2.1-Q122)', () => {
  it('admits an import under the size limit, tracks disk usage, and resolves DisplayAsset URLs', async () => {
    const port = createBrowserDataLibraryPort({
      maxImportBytes: 1024,
      quotaBytes: 4096,
      now: () => '2026-12-03T06:00:00.000Z',
    })

    const receipt = await port.admitImportBytes('North DEM', new Uint8Array(256), 'GroundElevation')
    expect(receipt.byteLength).toBe(256)
    expect(await port.diskUsage()).toBe(256)

    const snapshot = await port.listLibrary()
    expect(snapshot.items.map((item) => item.name)).toEqual(['North DEM'])

    port.registerDisplayAsset('display/north.png', { kind: 'blob', url: 'blob:canopi/north', byteLength: 128 })
    expect(port.resolveAssetUrl('display/north.png')).toBe('blob:canopi/north')

    await port.renameItem(receipt.itemId, 'North DEM (renamed)')
    expect((await port.listLibrary()).items[0]?.name).toBe('North DEM (renamed)')

    await port.deleteItem(receipt.itemId)
    expect(await port.diskUsage()).toBe(0)
  })

  it('2.1-Q122: refuses an import over the Web size limit with the stated limit', async () => {
    const port = createBrowserDataLibraryPort({ maxImportBytes: 1024 * 1024 })
    let caught: unknown
    try {
      await port.admitImportBytes('Huge DEM', new Uint8Array(1024 * 1024 + 1), 'GroundElevation')
    } catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(Error)
    expect((caught as Error).message).toContain('1 MiB')
    expect((caught as { kind?: string; maxBytes?: number }).kind).toBe('too_large')
    expect((caught as { maxBytes?: number }).maxBytes).toBe(1024 * 1024)
    expect(await port.diskUsage()).toBe(0)
  })

  it('refuses an import when browser storage quota is full without losing existing items', async () => {
    const port = createBrowserDataLibraryPort({ maxImportBytes: 1024, quotaBytes: 512 })
    await port.admitImportBytes('First', new Uint8Array(400), 'GroundElevation')

    let caught: unknown
    try {
      await port.admitImportBytes('Second', new Uint8Array(200), 'GroundElevation')
    } catch (error) {
      caught = error
    }
    expect(caught).toBeInstanceOf(Error)
    expect((caught as { kind?: string; store?: string }).kind).toBe('quota_refused')
    expect((caught as { store?: string }).store).toBe('web_data_library')
    expect((await port.listLibrary()).items.map((item) => item.name)).toEqual(['First'])
  })
})
