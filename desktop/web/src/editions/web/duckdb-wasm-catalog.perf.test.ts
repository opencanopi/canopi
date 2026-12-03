import { describe, expect, it, vi } from 'vitest'
import { createEmptySpeciesFilter } from '../../app/plant-browser'
import { createDuckDbReducedSpeciesCatalogReader } from './duckdb-wasm-catalog'
import { validWebCatalogManifest } from '../../__tests__/fixtures/web-catalog-manifest'

describe('DuckDB-WASM Species Catalog query shaping', () => {
  it('deduplicates filter options in SQL and omits unused CTEs on empty-text browse and count', async () => {
    const sqlLog: string[] = []
    const dbConnection = {
      query: vi.fn(async (sql: string) => {
        sqlLog.push(sql)
        if (/COUNT/i.test(sql)) return { toArray: () => [{ total_count: 1 }] }
        if (sql.includes('SELECT s.climate_zones')) {
          return {
            toArray: () => [{
              climate_zones: '["Mediterranean"]',
              habit: 'Shrub',
              growth_form: 'Shrub',
              life_cycles: '["Perennial"]',
            }],
          }
        }
        return {
          toArray: () => [{
            id: 'species-fig',
            slug: 'ficus-carica',
            canonical_name: 'Ficus carica',
            common_name: 'Fig',
            localized_common_name: 'Fig',
            matched_common_name: null,
            climate_zones: '["Mediterranean"]',
            habit: 'Shrub',
            growth_form: 'Shrub',
            life_cycles: '["Perennial"]',
          }],
        }
      }),
      close: vi.fn(async () => {}),
    }
    const catalog = createDuckDbReducedSpeciesCatalogReader({
      catalogBaseUrl: new URL('https://web.example.test/catalog/'),
      fetchJson: async () => validWebCatalogManifest(),
      createDatabase: async () => ({
        connect: async () => dbConnection,
        registerFileURL: async () => {},
        terminate: async () => {},
      }),
    })

    try {
      await catalog.getFilterOptions()
      await catalog.searchSpecies({
        text: '',
        filters: createEmptySpeciesFilter(),
        cursor: null,
        limit: 50,
        sort: 'Recommended',
        locale: 'en',
        include_total: true,
      }, new Set())
      await catalog.listSpeciesByCanonicalNames(['Ficus carica'], 'en', new Set())

      expect(sqlLog.find((q) => q.includes('SELECT s.climate_zones'))).toMatch(/SELECT\s+DISTINCT/i)
      expect(sqlLog.find((q) => q.includes('primary_names.species_id IS NULL'))).not.toContain('matched_names')
      expect(sqlLog.find((q) => /COUNT\(\*\)/i.test(q))).not.toContain('locale_names')
      const byName = sqlLog.find((q) => q.includes("s.canonical_name IN ('Ficus carica')")) ?? ''
      expect(byName).toContain('filtered_species')
      expect(byName).toContain('WHERE species_id IN (SELECT id FROM filtered_species)')
    } finally {
      await catalog.dispose()
    }
  })
})
