// editions/web/library-display.ts: Owned blob: URL DisplayAsset lease manager for the Web Data library (N5, 2.1-M132).
// Guarantees stable generation keys, Gone on deleted items, new keys on regenerated items, and URL revocation on release.

interface DisplayLease {
  readonly itemId: string
  readonly generationId: string
  readonly key: string
  readonly syntheticUrl: string
  readonly url: string
  readonly byteLength: number
}

export interface DisplayLeaseManager {
  acquire(itemId: string, generationId: string, bytes: Uint8Array, mimeType?: string): DisplayLease
  get(itemId: string): DisplayLease | null
  resolveUrl(keyOrPath: string): string | null
  release(itemId: string): void
  dispose(): void
}

export function createDisplayLeaseManager(options?: {
  readonly createObjectURL?: (blob: Blob) => string
  readonly revokeObjectURL?: (url: string) => void
}): DisplayLeaseManager {
  const createUrl = options?.createObjectURL ?? ((blob: Blob) => URL.createObjectURL(blob))
  const revokeUrl = options?.revokeObjectURL ?? ((url: string) => URL.revokeObjectURL(url))
  const byItem = new Map<string, DisplayLease>()
  const byKey = new Map<string, DisplayLease>()

  function release(itemId: string): void {
    const existing = byItem.get(itemId)
    if (!existing) return
    byItem.delete(itemId)
    byKey.delete(existing.key)
    byKey.delete(existing.syntheticUrl)
    revokeUrl(existing.url)
  }

  return {
    acquire(itemId: string, generationId: string, bytes: Uint8Array, mimeType = 'application/octet-stream'): DisplayLease {
      const key = `raster/${itemId}/${generationId}/display/0`
      const syntheticUrl = `canopi-display://asset/${key}.tif`
      const existing = byItem.get(itemId)
      if (existing && existing.generationId === generationId) {
        return existing
      }
      if (existing) {
        release(itemId)
      }
      const copy = new Uint8Array(bytes.byteLength)
      copy.set(bytes)
      const url = createUrl(new Blob([copy], { type: mimeType }))
      const lease: DisplayLease = {
        itemId,
        generationId,
        key,
        syntheticUrl,
        url,
        byteLength: bytes.byteLength,
      }
      byItem.set(itemId, lease)
      byKey.set(key, lease)
      byKey.set(syntheticUrl, lease)
      return lease
    },

    get(itemId: string): DisplayLease | null {
      return byItem.get(itemId) ?? null
    },

    resolveUrl(keyOrPath: string): string | null {
      return byKey.get(keyOrPath)?.url ?? null
    },

    release,

    dispose(): void {
      for (const itemId of [...byItem.keys()]) {
        release(itemId)
      }
    },
  }
}
