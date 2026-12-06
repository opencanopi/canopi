# Remote LiDAR providers

Status: Proposed (2026-12-06, Canopi 2.2 target; no provider code in 2.1.x)

## Context

Canopi 2.1.5 unified `canopi-library` v26 SQLite-over-OPFS (`opfs-sahpool`) and chunked byte-stream raster I/O on Web with Desktop's `canopi-library` repository. Users currently import local GeoTIFFs manually. Canopi 2.2 will let users discover and fetch national open LiDAR elevation tiles directly inside Site data, starting with France's IGN LiDAR HD (Geoplateforme) and expanding to additional national portals without coupling the library or UI to any single country API.

## Decision

- **Provider-adapter contract.** Every remote source implements one `RemoteLidarProvider` trait/interface: `discoverTiles(bboxWgs84) -> TileManifest[]` (tile id, bbox, CRS, resolution, byte size, licence, attribution, download URL) and `fetchTileStream(tileId, range?, signal) -> AsyncByteStream`. Both Desktop and Web feed the stream directly into the existing `canopi-library` v26 byte-stream ingestion seam (`writeItemStream` / `readItemRange` on Web; `canopi-library` repository on Desktop), with zero local-file-path assumptions. IGN LiDAR HD Geoplateforme is the first adapter.
- **Web CORS and proxy strategy.** Providers that send permissive CORS headers (such as IGN Geoplateforme) are fetched directly from the browser. For national portals that omit CORS headers, Web routes tile-index and `Range` requests through a stateless, read-only, host-allowlisted Cloudflare Worker proxy. The proxy never logs user coordinates, never stores user Designs, and never holds user credentials.
- **OPFS `opfs-sahpool` quota and eviction on Web.** Before downloading a tile on Web, admission checks `navigator.storage.estimate()` and the measured Web import limit (ADR 0030, `over_web_limit` / `quota_refused`). Cached remote tiles are tagged with provider provenance so users can clear or evict them cleanly on Safari/iOS storage pressure; eviction never silently deletes user-imported local rasters. The OPFS worker pauses its SAHPool VFS on `pagehide` for bfcache safety.
- **Discovery, cancellation, resume and provenance.** Tile discovery queries only the active site's WGS84 bounding box. Downloads honour per-tile `AbortSignal` cancellation and HTTP `Range` resume when the server advertises `Accept-Ranges: bytes`. Every ingested tile records provider id, tile id, acquisition date, licence and attribution in `library_source_details` so exports and UI legends credit the national source.
- **Scope boundary.** Zero remote-provider runtime code ships in `2.1.x`; this ADR locks the contract so `2.2` adapters plug straight into the `2.1.5` library seam.

## Alternatives rejected

- **IGN-specific UI and storage tables.** Hard-coding Geoplateforme URLs or columns would force a schema migration for each new country.
- **Mirroring national LiDAR datasets in Canopi R2.** Multi-terabyte hosting and egress costs are unsustainable; streaming from national open-data portals keeps Canopi zero-cost.

## Consequences

- Adding a new country in `2.2+` requires only a new `RemoteLidarProvider` adapter, an optional allowlist entry if it lacks CORS, and contract tests.
- `canopi-library` v26 remains the single authority for both local and remote rasters on Desktop and Web.

## Flow

```mermaid
sequenceDiagram
  participant UI as Site data UI
  participant P as RemoteLidarProvider
  participant W as CF Worker Proxy
  participant L as canopi-library v26
  UI->>P: discoverTiles(bboxWgs84)
  P-->>UI: TileManifest[] (CRS, size, licence)
  UI->>P: fetchTileStream(tileId, range?, AbortSignal)
  opt Portal lacks CORS (Web)
    P->>W: Range GET (host-allowlisted, stateless)
    W-->>P: Byte stream
  end
  P->>L: writeItemStream + library_source_details
```

## Checks

- Provider contract tests run against fixture manifests and byte streams on both Desktop and Web before any `2.2` adapter ships.
- `policy/check.mjs` `fetch-only-in-owners` (Web) and `http-client-only-in-http` (Desktop) restrict remote LiDAR HTTP calls to the provider-adapter owner module.
