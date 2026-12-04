import { describe, expect, it } from 'vitest'
import { createBrowserDataLibraryPort } from './data-library'
import { createDisplayLeaseManager } from './library-display'

describe('Web Data library DisplayAsset leases & active-job deletion guard (N5)', () => {
  it('maintains stable generation keys, revokes old URLs on regeneration and delete, and cleans up on dispose', () => {
    const created: string[] = []
    const revoked: string[] = []
    let seq = 0
    const leases = createDisplayLeaseManager({
      createObjectURL: () => {
        const url = `blob:canopi-test/${++seq}`
        created.push(url)
        return url
      },
      revokeObjectURL: (url) => {
        revoked.push(url)
      },
    })

    const g1 = leases.acquire('item-1', 'item-1-g1', new Uint8Array([1, 2, 3]))
    const g1Again = leases.acquire('item-1', 'item-1-g1', new Uint8Array([1, 2, 3]))
    expect(g1Again.key).toBe(g1.key)
    expect(g1Again.url).toBe(g1.url)
    expect(leases.resolveUrl(g1.key)).toBe(g1.url)
    expect(created).toHaveLength(1)

    // Regenerating with a new generation_id issues a new key/URL and revokes the old one
    const g2 = leases.acquire('item-1', 'item-1-g2', new Uint8Array([4, 5, 6]))
    expect(g2.key).not.toBe(g1.key)
    expect(revoked).toEqual([g1.url])
    expect(leases.resolveUrl(g1.key)).toBeNull()
    expect(leases.resolveUrl(g2.key)).toBe(g2.url)

    // Release revokes and marks Gone (null)
    leases.release('item-1')
    expect(leases.get('item-1')).toBeNull()
    expect(leases.resolveUrl(g2.key)).toBeNull()
    expect(revoked).toEqual([g1.url, g2.url])

    // Dispose revokes all remaining leases
    const other = leases.acquire('item-2', 'item-2-g1', new Uint8Array([7]))
    leases.dispose()
    expect(leases.get('item-2')).toBeNull()
    expect(revoked).toEqual([g1.url, g2.url, other.url])
  })

  it('refuses deleteItem while an active job reads the item and releases the lease once deleted', async () => {
    const revoked: string[] = []
    let seq = 0
    const leases = createDisplayLeaseManager({
      createObjectURL: () => `blob:canopi-test/${++seq}`,
      revokeObjectURL: (url) => {
        revoked.push(url)
      },
    })
    const port = createBrowserDataLibraryPort({ displayLeases: leases })
    const { itemId } = await port.admitImportBytes('Parcel DEM', new Uint8Array([1, 2, 3]), 'GroundElevation')

    const lease = leases.get(itemId)
    expect(lease).not.toBeNull()
    expect(port.resolveAssetUrl(lease!.key)).toBe(lease!.url)

    port.markJobActive(itemId, 'job-slope-1')
    await expect(port.deleteItem(itemId)).rejects.toThrow('active job')

    port.markJobFinished(itemId, 'job-slope-1')
    await port.deleteItem(itemId)
    expect(leases.get(itemId)).toBeNull()
    expect(revoked).toEqual([lease!.url])
    expect(() => port.resolveAssetUrl(lease!.syntheticUrl)).toThrow('DisplayAsset Gone')
    port.dispose()
  })
})
