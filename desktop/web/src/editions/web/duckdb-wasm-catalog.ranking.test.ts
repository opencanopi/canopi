import { createRequire } from 'node:module'
import {
  createDuckDB,
  NODE_RUNTIME,
  VoidLogger,
  type DuckDBBundles,
} from '@duckdb/duckdb-wasm/blocking'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import rankingContract from '../../../../../canopi-types/species-search-ranking.json'
import { createEmptySpeciesFilter } from '../../app/plant-browser'
import { createDuckDbReducedSpeciesCatalogReader } from './duckdb-wasm-catalog'
import { validWebCatalogManifest } from '../../__tests__/fixtures/web-catalog-manifest'

const SPECIES_PARQUET = "read_parquet('species/species-0000.parquet')"
const ENGLISH_NAMES_PARQUET = "read_parquet('names/names-en.parquet')"
const FRENCH_NAMES_PARQUET = "read_parquet('names/names-fr.parquet')"
const SPANISH_NAMES_PARQUET = "read_parquet('names/names-es.parquet')"
const GERMAN_NAMES_PARQUET = "read_parquet('names/names-de.parquet')"
const JAPANESE_NAMES_PARQUET = "read_parquet('names/names-ja.parquet')"
const IMAGES_PARQUET = "read_parquet('images/images-0000.parquet')"

const require = createRequire(import.meta.url)
const BUNDLES: DuckDBBundles = {
  mvp: {
    mainModule: require.resolve('@duckdb/duckdb-wasm/dist/duckdb-mvp.wasm'),
    mainWorker: require.resolve('@duckdb/duckdb-wasm/dist/duckdb-browser-mvp.worker.js'),
  },
  eh: {
    mainModule: require.resolve('@duckdb/duckdb-wasm/dist/duckdb-eh.wasm'),
    mainWorker: require.resolve('@duckdb/duckdb-wasm/dist/duckdb-browser-eh.worker.js'),
  },
}

let engine: Awaited<ReturnType<typeof createDuckDB>> | null = null

beforeAll(async () => {
  const bindings = await createDuckDB(BUNDLES, new VoidLogger(), NODE_RUNTIME)
  await bindings.instantiate(() => {})
  bindings.open({})
  engine = bindings
}, 60_000)

afterAll(() => {
  engine?.reset()
  engine = null
})

function createReader() {
  if (!engine) throw new Error('DuckDB engine not initialized')
  const connection = engine.connect()
  return createDuckDbReducedSpeciesCatalogReader({
    catalogBaseUrl: new URL('https://catalog.example.test/canopi-catalog/'),
    fetchJson: async () => validWebCatalogManifest(),
    createDatabase: async () => ({
      connect: () => ({
        query: (sql: string) => connection.query(withFixtures(sql)),
        close: () => connection.close(),
      }),
      registerFileURL: () => {},
      terminate: () => connection.close(),
    }),
  })
}

function withFixtures(sql: string): string {
  return sql
    .split(SPECIES_PARQUET).join(SPECIES_VALUES)
    .split(ENGLISH_NAMES_PARQUET).join(ENGLISH_NAME_VALUES)
    .split(FRENCH_NAMES_PARQUET).join(FRENCH_NAME_VALUES)
    .split(SPANISH_NAMES_PARQUET).join(SPANISH_NAME_VALUES)
    .split(GERMAN_NAMES_PARQUET).join(GERMAN_NAME_VALUES)
    .split(JAPANESE_NAMES_PARQUET).join(JAPANESE_NAME_VALUES)
    .split(IMAGES_PARQUET).join(IMAGE_VALUES)
}

const SPECIES_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-seabuckthorn'::VARCHAR, 'hippophae-rhamnoides'::VARCHAR, 'Hippophae rhamnoides'::VARCHAR, 'Sea Buckthorn'::VARCHAR, 'hippophae rhamnoides'::VARCHAR, 'sea buckthorn'::VARCHAR, '["Temperate"]'::VARCHAR, 'Shrub'::VARCHAR, 'Shrub'::VARCHAR, '["Perennial"]'::VARCHAR, 'Elaeagnaceae'::VARCHAR, 'Hippophae'::VARCHAR, '5'::VARCHAR, '4'::VARCHAR, '3'::VARCHAR, '8'::VARCHAR, 'Medium'::VARCHAR, 'medium'::VARCHAR, '5'::VARCHAR, '5'::VARCHAR, '[{"use_category":"Edible","use_description":"Berry"}]'::VARCHAR, '215'::VARCHAR, '10'::VARCHAR),
    ('sp-apple'::VARCHAR, 'malus-domestica'::VARCHAR, 'Malus domestica'::VARCHAR, 'Apple'::VARCHAR, 'malus domestica'::VARCHAR, 'apple'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Rosaceae'::VARCHAR, 'Malus'::VARCHAR, '12'::VARCHAR, '8'::VARCHAR, '3'::VARCHAR, '8'::VARCHAR, 'Medium'::VARCHAR, 'high'::VARCHAR, '5'::VARCHAR, '2'::VARCHAR, '[{"use_category":"Edible","use_description":"Fruit"}]'::VARCHAR, '182'::VARCHAR, '11'::VARCHAR),
    ('sp-oak'::VARCHAR, 'quercus'::VARCHAR, 'Quercus'::VARCHAR, 'Oak'::VARCHAR, 'quercus'::VARCHAR, 'oak'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Fagaceae'::VARCHAR, 'Quercus'::VARCHAR, '20'::VARCHAR, '15'::VARCHAR, '4'::VARCHAR, '9'::VARCHAR, 'Slow'::VARCHAR, 'high'::VARCHAR, '3'::VARCHAR, '2'::VARCHAR, NULL::VARCHAR, '122'::VARCHAR, '9'::VARCHAR),
    ('sp-oak-ilex'::VARCHAR, 'quercus-ilex'::VARCHAR, 'Quercus ilex'::VARCHAR, 'Holm Oak'::VARCHAR, 'quercus ilex'::VARCHAR, 'holm oak'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Fagaceae'::VARCHAR, 'Quercus'::VARCHAR, '18'::VARCHAR, '12'::VARCHAR, '7'::VARCHAR, '10'::VARCHAR, 'Slow'::VARCHAR, 'high'::VARCHAR, '3'::VARCHAR, '1'::VARCHAR, NULL::VARCHAR, '121'::VARCHAR, '8'::VARCHAR),
    ('sp-apple-mint'::VARCHAR, 'mentha-suaveolens'::VARCHAR, 'Mentha suaveolens'::VARCHAR, 'Apple Mint'::VARCHAR, 'mentha suaveolens'::VARCHAR, 'apple mint'::VARCHAR, '["Temperate"]'::VARCHAR, 'Herb'::VARCHAR, 'Herb'::VARCHAR, '["Perennial"]'::VARCHAR, 'Lamiaceae'::VARCHAR, 'Mentha'::VARCHAR, '1'::VARCHAR, '1'::VARCHAR, '5'::VARCHAR, '9'::VARCHAR, 'Fast'::VARCHAR, 'low'::VARCHAR, '4'::VARCHAR, '3'::VARCHAR, NULL::VARCHAR, '147'::VARCHAR, '4'::VARCHAR),
    ('sp-rose-apple'::VARCHAR, 'syzygium-jambos'::VARCHAR, 'Syzygium jambos'::VARCHAR, 'Rose Apple'::VARCHAR, 'syzygium jambos'::VARCHAR, 'rose apple'::VARCHAR, '["Tropical"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Myrtaceae'::VARCHAR, 'Syzygium'::VARCHAR, '10'::VARCHAR, '8'::VARCHAR, '10'::VARCHAR, '12'::VARCHAR, 'Medium'::VARCHAR, 'high'::VARCHAR, '4'::VARCHAR, '1'::VARCHAR, NULL::VARCHAR, '145'::VARCHAR, '3'::VARCHAR),
    ('sp-appleberry'::VARCHAR, 'billardiera-scandens'::VARCHAR, 'Billardiera scandens'::VARCHAR, 'Appleberry'::VARCHAR, 'billardiera scandens'::VARCHAR, 'appleberry'::VARCHAR, '["Temperate"]'::VARCHAR, 'Climber'::VARCHAR, 'Climber'::VARCHAR, '["Perennial"]'::VARCHAR, 'Pittosporaceae'::VARCHAR, 'Billardiera'::VARCHAR, '3'::VARCHAR, '1'::VARCHAR, '8'::VARCHAR, '10'::VARCHAR, 'Medium'::VARCHAR, 'low'::VARCHAR, '3'::VARCHAR, '0'::VARCHAR, NULL::VARCHAR, '108'::VARCHAR, '2'::VARCHAR),
    ('sp-pineapple'::VARCHAR, 'ananas-comosus'::VARCHAR, 'Ananas comosus'::VARCHAR, 'Pineapple'::VARCHAR, 'ananas comosus'::VARCHAR, 'pineapple'::VARCHAR, '["Tropical"]'::VARCHAR, 'Herb'::VARCHAR, 'Herb'::VARCHAR, '["Perennial"]'::VARCHAR, 'Bromeliaceae'::VARCHAR, 'Ananas'::VARCHAR, '1'::VARCHAR, '1'::VARCHAR, '10'::VARCHAR, '12'::VARCHAR, 'Medium'::VARCHAR, 'low'::VARCHAR, '5'::VARCHAR, '2'::VARCHAR, NULL::VARCHAR, '182'::VARCHAR, '8'::VARCHAR),
    ('sp-alt-apple'::VARCHAR, 'cydonia-oblonga'::VARCHAR, 'Cydonia oblonga'::VARCHAR, 'Quince'::VARCHAR, 'cydonia oblonga'::VARCHAR, 'quince'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Rosaceae'::VARCHAR, 'Cydonia'::VARCHAR, '6'::VARCHAR, '5'::VARCHAR, '5'::VARCHAR, '9'::VARCHAR, 'Medium'::VARCHAR, 'medium'::VARCHAR, '4'::VARCHAR, '2'::VARCHAR, NULL::VARCHAR, '146'::VARCHAR, '5'::VARCHAR),
    ('sp-unrated-named'::VARCHAR, 'beta-vulgaris'::VARCHAR, 'Beta vulgaris'::VARCHAR, 'Beet'::VARCHAR, 'beta vulgaris'::VARCHAR, 'beet'::VARCHAR, '["Temperate"]'::VARCHAR, 'Herb'::VARCHAR, 'Herb'::VARCHAR, '["Biennial"]'::VARCHAR, 'Amaranthaceae'::VARCHAR, 'Beta'::VARCHAR, '1'::VARCHAR, '1'::VARCHAR, '4'::VARCHAR, '9'::VARCHAR, 'Fast'::VARCHAR, 'low'::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, '1'::VARCHAR),
    ('sp-unrated-unnamed'::VARCHAR, 'abutilon-theophrasti'::VARCHAR, 'Abutilon theophrasti'::VARCHAR, NULL::VARCHAR, 'abutilon theophrasti'::VARCHAR, NULL::VARCHAR, '["Temperate"]'::VARCHAR, 'Herb'::VARCHAR, 'Herb'::VARCHAR, '["Annual"]'::VARCHAR, 'Malvaceae'::VARCHAR, 'Abutilon'::VARCHAR, '2'::VARCHAR, '1'::VARCHAR, '4'::VARCHAR, '9'::VARCHAR, 'Fast'::VARCHAR, 'low'::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, NULL::VARCHAR, '0'::VARCHAR),
    ('sp-fam-apple'::VARCHAR, 'prunus-persica'::VARCHAR, 'Prunus persica'::VARCHAR, 'Peach'::VARCHAR, 'prunus persica'::VARCHAR, 'peach'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Appleaceae'::VARCHAR, 'Prunus'::VARCHAR, '8'::VARCHAR, '6'::VARCHAR, '5'::VARCHAR, '9'::VARCHAR, 'Fast'::VARCHAR, 'medium'::VARCHAR, '5'::VARCHAR, '1'::VARCHAR, '[{"use_category":"Edible","use_description":"Apple-scented fruit"}]'::VARCHAR, '181'::VARCHAR, '6'::VARCHAR),
    ('sp-canonical-apple'::VARCHAR, 'apple-sp'::VARCHAR, 'Appleia vera'::VARCHAR, 'True Vera'::VARCHAR, 'appleia vera'::VARCHAR, 'true vera'::VARCHAR, '["Temperate"]'::VARCHAR, 'Tree'::VARCHAR, 'Tree'::VARCHAR, '["Perennial"]'::VARCHAR, 'Veraceae'::VARCHAR, 'Appleia'::VARCHAR, '5'::VARCHAR, '4'::VARCHAR, '5'::VARCHAR, '9'::VARCHAR, 'Medium'::VARCHAR, 'medium'::VARCHAR, '2'::VARCHAR, '0'::VARCHAR, NULL::VARCHAR, '72'::VARCHAR, '1'::VARCHAR)
  ) AS fixture(
    id, slug, canonical_name, common_name, normalized_canonical_name, normalized_common_name,
    climate_zones, habit, growth_form, life_cycles,
    family, genus, height_max_m, width_max_m, hardiness_zone_min, hardiness_zone_max,
    growth_rate, stratum, edibility_rating, medicinal_rating, uses, browse_score, locale_count
  )
)`

const ENGLISH_NAME_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-seabuckthorn'::VARCHAR, 'en'::VARCHAR, 'Sea Buckthorn'::VARCHAR, 'sea buckthorn'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-apple'::VARCHAR, 'en'::VARCHAR, 'Apple'::VARCHAR, 'apple'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-oak'::VARCHAR, 'en'::VARCHAR, 'Oak'::VARCHAR, 'oak'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-oak-ilex'::VARCHAR, 'en'::VARCHAR, 'Holm Oak'::VARCHAR, 'holm oak'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-apple-mint'::VARCHAR, 'en'::VARCHAR, 'Apple Mint'::VARCHAR, 'apple mint'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-rose-apple'::VARCHAR, 'en'::VARCHAR, 'Rose Apple'::VARCHAR, 'rose apple'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-appleberry'::VARCHAR, 'en'::VARCHAR, 'Appleberry'::VARCHAR, 'appleberry'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-pineapple'::VARCHAR, 'en'::VARCHAR, 'Pineapple'::VARCHAR, 'pineapple'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-alt-apple'::VARCHAR, 'en'::VARCHAR, 'Quince'::VARCHAR, 'quince'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-alt-apple'::VARCHAR, 'en'::VARCHAR, 'Golden Apple'::VARCHAR, 'golden apple'::VARCHAR, 'false'::VARCHAR, '1'::VARCHAR),
    ('sp-unrated-named'::VARCHAR, 'en'::VARCHAR, 'Beet'::VARCHAR, 'beet'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-fam-apple'::VARCHAR, 'en'::VARCHAR, 'Peach'::VARCHAR, 'peach'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-canonical-apple'::VARCHAR, 'en'::VARCHAR, 'True Vera'::VARCHAR, 'true vera'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR)
  ) AS fixture(species_id, locale, common_name, normalized_name, is_primary, display_order)
)`

const FRENCH_NAME_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-apple'::VARCHAR, 'fr'::VARCHAR, 'Pommier'::VARCHAR, 'pommier'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR),
    ('sp-apple'::VARCHAR, 'fr'::VARCHAR, 'Pomme'::VARCHAR, 'pomme'::VARCHAR, 'false'::VARCHAR, '1'::VARCHAR)
  ) AS fixture(species_id, locale, common_name, normalized_name, is_primary, display_order)
)`

const SPANISH_NAME_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-apple'::VARCHAR, 'es'::VARCHAR, 'Manzano'::VARCHAR, 'manzano'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR)
  ) AS fixture(species_id, locale, common_name, normalized_name, is_primary, display_order)
)`

const GERMAN_NAME_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-apple'::VARCHAR, 'de'::VARCHAR, 'Apfel'::VARCHAR, 'apfel'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR)
  ) AS fixture(species_id, locale, common_name, normalized_name, is_primary, display_order)
)`

const JAPANESE_NAME_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-apple'::VARCHAR, 'ja'::VARCHAR, 'リンゴ'::VARCHAR, 'りんこ'::VARCHAR, 'true'::VARCHAR, '0'::VARCHAR)
  ) AS fixture(species_id, locale, common_name, normalized_name, is_primary, display_order)
)`

const IMAGE_VALUES = `(
  SELECT * FROM (VALUES
    ('sp-apple'::VARCHAR, 'https://images.example.test/apple.jpg'::VARCHAR, 'https://images.example.test/apple-thumb.jpg'::VARCHAR, 'Wikimedia'::VARCHAR, 'CC BY-SA'::VARCHAR, 'Author'::VARCHAR, '0'::VARCHAR, 'true'::VARCHAR)
  ) AS fixture(species_id, url, thumbnail_url, source, license, attribution, sort_order, is_primary)
)`

describe('DuckDB-WASM N4 ranking & §15 browse order (real DuckDB execution)', () => {
  it('orders Recommended browse across all 3 phases including filtered browse', async () => {
    const reader = createReader()
    try {
      const unfiltered = await reader.searchSpecies({
        text: '',
        filters: createEmptySpeciesFilter(),
        cursor: null,
        limit: 20,
        sort: 'Recommended',
        locale: 'en',
        include_total: true,
      }, new Set())

      const names = unfiltered.items.map((item) => item.canonical_name)
      // Phase 1: rated by browse_score DESC (215, 182 'Apple', 182 'Pineapple', 181, ...)
      expect(names.slice(0, 3)).toEqual(['Hippophae rhamnoides', 'Malus domestica', 'Ananas comosus'])
      // Phase 2: unrated with primary name ('Beet') before Phase 3: unrated unnamed ('Abutilon theophrasti')
      expect(names.slice(-2)).toEqual(['Beta vulgaris', 'Abutilon theophrasti'])

      // Filtered Recommended browse must preserve browse_score in filtered_species CTE
      const filtered = await reader.searchSpecies({
        text: '',
        filters: { ...createEmptySpeciesFilter(), climate_zones: ['Temperate'] },
        cursor: null,
        limit: 20,
        sort: 'Recommended',
        locale: 'en',
        include_total: true,
      }, new Set())

      const filteredNames = filtered.items.map((item) => item.canonical_name)
      expect(filteredNames[0]).toBe('Hippophae rhamnoides')
      expect(filteredNames.slice(-2)).toEqual(['Beta vulgaris', 'Abutilon theophrasti'])
    } finally {
      await reader.dispose()
    }
  })

  it('orders real DuckDB rows across all 8 ranking tiers (2.1-Q49..Q52)', async () => {
    const reader = createReader()
    try {
      const result = await reader.searchSpecies({
        text: 'apple',
        filters: createEmptySpeciesFilter(),
        cursor: null,
        limit: 20,
        sort: 'Relevance',
        locale: 'en',
        include_total: true,
      }, new Set())

      expect(result.items.map((item) => item.canonical_name)).toEqual([
        'Malus domestica',      // Tier 1: exact primary name ('apple')
        'Appleia vera',         // Tier 2: canonical prefix ('appleia vera')
        'Mentha suaveolens',    // Tier 3: primary prefix ('apple mint')
        'Syzygium jambos',      // Tier 4: primary whole word ('rose apple')
        'Billardiera scandens', // Tier 5: primary word-start ('appleberry')
        'Cydonia oblonga',      // Tier 6: alt common name ('golden apple')
        'Ananas comosus',       // Tier 7: compound/substring ('pineapple')
        'Prunus persica',       // Tier 8: text tier over family/uses ('Appleaceae' / uses)
      ])
    } finally {
      await reader.dispose()
    }
  })

  it('executes all 10 2.1-Q48 corpus queries against real DuckDB (including v3 Japanese kana folding)', async () => {
    const reader = createReader()
    expect(rankingContract.corpus).toHaveLength(10)
    try {
      for (const entry of rankingContract.corpus) {
        const result = await reader.searchSpecies({
          text: entry.query,
          filters: createEmptySpeciesFilter(),
          cursor: null,
          limit: 5,
          sort: entry.query ? 'Relevance' : 'Recommended',
          locale: entry.locale,
          include_total: false,
        }, new Set())
        const returned = result.items.map((item) => item.canonical_name)
        expect(
          entry.expected_top5.some((expected) => returned.includes(expected)),
          `corpus query ${entry.locale}:${JSON.stringify(entry.query)} returned ${JSON.stringify(returned)}`,
        ).toBe(true)
      }
    } finally {
      await reader.dispose()
    }
  })
})
