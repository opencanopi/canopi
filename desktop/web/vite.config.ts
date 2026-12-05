import { defineConfig, normalizePath, parseSync, rolldownVersion, transformWithOxc, version as viteVersion, type Plugin } from "vite";
import { configDefaults } from "vitest/config";
import preact from "@preact/preset-vite";
import license from "rollup-plugin-license";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath, URL } from "node:url";
import { resolveWebEditionDevHtmlUrl } from "./src/editions/web/dev-entry";
import { GALLERY_PORT } from "./e2e/support/ports";
import { admitWebCatalogManifest } from "./src/generated/web-catalog-artifact.mjs";
// The engine floor's one source (canopi-4kfl, 2.1-M490): both editions' scripts, pre-bundled dependencies and styles.
import { ENGINE_FLOOR_BROWSERS, ENGINE_FLOOR_TARGET } from "./engine-floor";
// The coverage floors' one home (2.1-M217): policy/check.mjs holds this config's loaded values to the same family.
import coverageFamily from "../../policy/ratchets/coverage.json";
const { readCargoWorkspaceVersion } = (await import(new URL("../../policy/release-version.mjs", import.meta.url).href)) as {
  readCargoWorkspaceVersion(root: string): string;
};
const CARGO_APP_VERSION = readCargoWorkspaceVersion(fileURLToPath(new URL("../../", import.meta.url)));
// The generated Web plant catalog (`npm run generate:web-catalog`, git-ignored); a test may point elsewhere.
const WEB_CATALOG_INPUT_ENV = "CANOPI_WEB_CATALOG_INPUT";
// Web files are named `<name>-<16-character hash>.<ext>`, so scripts/web_release.py can tell a hashed name from a
// word such as `NotoSans-SemiBold.ttf`, which Vite's default 8 characters would admit (2.1-M176).
const WEB_HASHED_NAMES = {
  entryFileNames: "assets/[name]-[hash:16].js",
  chunkFileNames: "assets/[name]-[hash:16].js",
  assetFileNames: "assets/[name]-[hash:16][extname]",
} as const;
// Every emitted script, workers included, is ASCII, as esbuild's were before Vite 8: Rolldown escapes non-ASCII text, and
// asciiIdentifierKeysPlugin quotes the property names Oxc's minifier unquoted (canopi-f47t.52.228.18).
const ASCII_OUTPUT = { charset: "ascii" } as const;
// The format worker's built module (canopi-format-wasm/build-wasm.mjs, `npm run build:format-wasm`, git-ignored): the
// worker imports its glue and the .wasm's `?url` through canopi-format-wasm/glue.js, and Vite serves them from outside
// this directory in dev.
const FORMAT_WASM_DIST = fileURLToPath(new URL("../../canopi-format-wasm/dist/", import.meta.url));
// The Web build's entry. The format worker is no entry: platform/design-core.ts starts it with `new Worker(new URL(...))`,
// so Vite emits it as a worker chunk (`worker` below); Desktop reads natively and never builds it (2.1-M476).
const WEB_INPUT = { web: "web.html" } as const;
const DEFAULT_WEB_CATALOG_INPUT = fileURLToPath(new URL('./catalog-input/', import.meta.url));
// The PDF fonts' one script (plain JavaScript, run by node too): imported by URL, typed here.
const { pdfFontsPlugin } = (await import(new URL("./scripts/prepare-pdf-fonts.mjs", import.meta.url).href)) as { pdfFontsPlugin(): Plugin };
const { webEditionExtraPlugins } = (await import(new URL("./scripts/web-edition-plugins.mjs", import.meta.url).href)) as { webEditionExtraPlugins(w: boolean, v: string, t: readonly string[]): { plugins: Plugin[]; define: Record<string, string> } };
// The notices generator's paths and its build check (scripts/generate_notices.mjs, run by node), typed here.
const notices = (await import(new URL("../../scripts/generate_notices.mjs", import.meta.url).href)) as {
  NOTICES_PATH: string;
  BUNDLED_LIST_DIR: string;
  missingFromNotices(text: string, bundled: readonly BundledPackage[]): string[];
};
// Where each build lists its chunks for the identifier scanner, which reads it beside the written build (plain JavaScript).
const { CHUNK_FACTS_DIR } = (await import(new URL("./scripts/check-build-identifiers.mjs", import.meta.url).href)) as { CHUNK_FACTS_DIR: string };
// Tests run files and tests in a seeded random order (ADR 0028 Flakes). Vitest 5 seeds it from Date.now(), so the seed
// is pinned; CANOPI_TEST_SEED replays another (the seed lane's, `npm run test:seed-lane`). fast-check's seed is
// src/__tests__/support/fast-check-setup.ts's, read there from CANOPI_FC_SEED.
const PINNED_TEST_SEED = 20_261_027;
const TEST_SEED_ENV = "CANOPI_TEST_SEED";
const FC_SEED_ENV = "CANOPI_FC_SEED";
const TEST_DIR_ENV = "CANOPI_TEST_DIR";
// Set by stryker.config.mjs: Stryker mutates application code, so its runs hold the web project alone.
const WEB_ONLY_ENV = "CANOPI_VITEST_WEB_ONLY";
// Every test's one timeout, in every run and project (canopi-f47t.52.240): long enough for a policy-gate case running the
// real CLI in a planted repository on a loaded machine; a command line passes none.
const TEST_TIMEOUT_MS = 120_000;
export default defineConfig(({ command, mode }) => {
  const isWebEdition = mode === 'web';
  const isGallery = mode === 'gallery';
  const isBuild = command === 'build';
  // Only the Web build reads the generated catalog: a stale one never breaks Desktop, dev or tests (review F1).
  const webCatalog = isWebEdition ? readWebCatalog(process.env[WEB_CATALOG_INPUT_ENV] ?? DEFAULT_WEB_CATALOG_INPUT) : null;
  const webExtras = webEditionExtraPlugins(isWebEdition, CARGO_APP_VERSION, ENGINE_FLOOR_TARGET);
  const thirdPartyNotices = thirdPartyNoticesPlugins(isWebEdition ? "web" : "desktop");
  const testDir = process.env[TEST_DIR_ENV];
  return {
    cacheDir: isGallery ? "node_modules/.vite-ui-gallery" : isWebEdition ? "node_modules/.vite-web" : "node_modules/.vite-desktop",
    plugins: [
      preact(),
      pdfFontsPlugin(),
      webEditionDevEntryPlugin(isWebEdition),
      galleryDevEntryPlugin(isGallery, isBuild),
      webCatalogPlugin(webCatalog),
      ...webExtras.plugins,
      mapLibreSourceClassFieldsPlugin(),
      initialStylesheetOrderPlugin(),
      asciiIdentifierKeysPlugin(),
      ...thirdPartyNotices.app,
      chunkPackagesPlugin(isWebEdition ? "web" : "desktop"),
      bootGuardPlugin(isWebEdition ? "web" : "desktop"),
    ],
    // Both editions are served at the root: web.projectcanopi.com and the Tauri asset protocol (2.1-Q85, 2.1-M66).
    base: "/",
    // Nothing tracked lives in public/; a checkout's leftover public/canopi-catalog/ or public/pdf-fonts/ (before 2.0.3)
    // must never reach a build (2.1-M176).
    publicDir: false,
    // The catalog directory and Cargo workspace version (.52.75): read by duckdb-wasm-catalog.ts and app/about/metadata.ts.
    define: { __CANOPI_WEB_CATALOG_PATH__: JSON.stringify(webCatalog?.path ?? "assets/catalog/none/"), __CANOPI_APP_VERSION__: JSON.stringify(CARGO_APP_VERSION), ...webExtras.define },
    optimizeDeps: {
      // The WASM decoder packages resolve their .wasm files relative to their
      // own module URL; pre-bundling would move them away from those files.
      exclude: ['cog-tiler-wasm', 'whitebox-wasm'],
      // Lazily imported by the PDF export; discovering them at runtime makes Vite
      // re-optimize and reload the page mid-session.
      include: ['pdfkit', 'fontkit'],
      rolldownOptions: { transform: { target: isGallery ? 'es2022' : [...ENGINE_FLOOR_TARGET] } },
    },
    worker: {
      // The raster decode lane imports geotiff codecs dynamically.
      format: 'es' as const,
      // Worker bundles run only these plugins, not the app's.
      plugins: () => [asciiIdentifierKeysPlugin(), thirdPartyNotices.worker()],
      rolldownOptions: { output: { ...ASCII_OUTPUT, ...(isWebEdition ? WEB_HASHED_NAMES : {}) } },
    },
    server: {
      ...(isGallery ? { host: "127.0.0.1" } : {}),
      port: isGallery ? GALLERY_PORT : isWebEdition ? 1421 : 1420,
      strictPort: true,
      fs: {
        allow: [
          fileURLToPath(new URL('.', import.meta.url)),
          // Root notices (`?raw`) and shared `canopi-library` v26 SQL DDL (`?raw`).
          notices.NOTICES_PATH, `${notices.NOTICES_PATH}?raw`,
          fileURLToPath(new URL('../../canopi-library', import.meta.url)),
          FORMAT_WASM_DIST,
        ],
      },
    },
    build: {
      target: [...ENGINE_FLOOR_TARGET],
      cssTarget: [...ENGINE_FLOOR_BROWSERS],
      outDir: isWebEdition ? "dist-web" : "dist",
      emptyOutDir: true,
      rolldownOptions: {
        input: isWebEdition ? WEB_INPUT : "index.html",
        output: {
          ...ASCII_OUTPUT,
          ...(isWebEdition ? WEB_HASHED_NAMES : {}),
          // global.css alone, so initialStylesheetOrderPlugin can link it before every CSS Module (scripts/check-css-cascade.mjs);
          // then the four named vendor chunks, whose Desktop packages scripts/check-build-identifiers.mjs pins.
          codeSplitting: { groups: [{ name: GLOBAL_STYLES_CHUNK, test: GLOBAL_STYLESHEET }, ...(isWebEdition ? [{ name: "display", test: /\/src\/app\/data-library\/(display|store-read)\.ts$|canopi-raster-display/ }] : []), { name: vendorChunk }] },
        },
      },
    },
    test: {
      // Plain Node by default: jsdom's setup cost more than the tests it served (576 s of worker time per run,
      // 2026-10-16). A test file that needs the DOM starts with `// @vitest-environment jsdom`; without it,
      // `document` and `window` are undefined and the file fails, so no test passes without the page it needs.
      environment: "node",
      testTimeout: TEST_TIMEOUT_MS,
      // Preact 11 after-paint work runs inside the test that scheduled it (support/preact-after-paint.ts); then
      // fast-check's pinned seed, runs and per-run limit (__tests__/support/fast-check-setup.ts).
      setupFiles: ["./src/__tests__/support/preact-after-paint.ts", "./src/__tests__/support/fast-check-setup.ts"],
      // The pinned PDF fonts and format Wasm module, verified/built once per run: bare `npx vitest run` needs no npm hook.
      globalSetup: ["./scripts/prepare-pdf-fonts.mjs", "./scripts/prepare-format-wasm.mjs"],
      sequence: { shuffle: { files: true, tests: true }, seed: mode === "test" ? testSeed() : PINNED_TEST_SEED },
      // A test that makes no assertion fails (ADR 0028 Flakes), so none passes by checking nothing.
      expect: { requireAssertions: true },
      // Test-only: MapLibre's TypeScript sources, for tests that run MapLibre's own code (view/camera-contract.test.ts,
      // maplibre/camera-driver.test.ts, maplibre/workspace-map.test.ts, __tests__/openfreemap-basemap.test.ts). Builds
      // never resolve it.
      alias: { 'maplibre-gl-source': fileURLToPath(new URL('./node_modules/maplibre-gl/src', import.meta.url)) },
      // Playwright and WebdriverIO specs (e2e/, e2e-release/, e2e-rollback/) run under their own runners; their `test()` throws in
      // vitest. The real-app harness's framework-free modules (e2e/platform/) keep their unit tests beside them
      // (`*.test.ts`), which run here (canopi-f47t.52.228.35).
      exclude: [...configDefaults.exclude, "e2e/**/*.spec.ts", "e2e/!(platform)/**", "e2e-release/**", "e2e-rollback/**"],
      // An unhandled error or rejection fails the run even when every test passes.
      dangerouslyIgnoreUnhandledErrors: false,
      // The app's tests, with every option above, and the repository tooling's: policy/gate's TypeScript and a ported
      // adapter's (policy/adapters/*.ts, 2.1-M349) and the format module's build script (canopi-format-wasm/), their tests beside them (design check AR20), in plain Node from the repository root with the same order and assertion rule,
      // inheriting nothing else (Vitest 5's inline projects extend this file unless told not to). Under
      // CANOPI_VITEST_WEB_ONLY=1 (Stryker) the web project alone.
      projects: [
        // Vitest passes no `--dir` to a project: CANOPI_TEST_DIR scans another directory (the seed lane's planted job).
        { extends: true, test: { name: "web", ...(testDir ? { dir: testDir } : {}) } },
        ...(process.env[WEB_ONLY_ENV] === "1" ? [] : [{
          extends: false,
          test: {
            name: "policy-gate",
            root: fileURLToPath(new URL("../..", import.meta.url)),
            include: ["policy/gate/**/*.test.ts", "policy/adapters/**/*.test.ts", "canopi-format-wasm/*.test.ts"],
            environment: "node",
            sequence: { shuffle: { files: true, tests: true }, seed: mode === "test" ? testSeed() : PINNED_TEST_SEED },
            expect: { requireAssertions: true },
            testTimeout: TEST_TIMEOUT_MS,
          },
        }]),
      ],
      coverage: {
        provider: "v8",
        include: [...coverageFamily.floors.vitest.include],
        exclude: [...coverageFamily.floors.vitest.exclude],
        reporter: ["text-summary", "json-summary"],
        // Raised in the family file, never lowered (ADR 0028).
        thresholds: { ...coverageFamily.floors.vitest.floors },
      },
    },
  };
});
interface BundledPackage {
  readonly name: string;
  readonly license: string | null;
}
/**
 * The notices file in both editions (2.1-Q221, 2.1-M239): rollup-plugin-license reads the packages of every app chunk
 * and, through `worker`, of every worker bundle from Rolldown's module graph. After the bundle, the list goes to
 * node_modules/.canopi-notices/<edition>.json for scripts/generate_notices.mjs, the build fails when the root
 * THIRD_PARTY_NOTICES.md does not name a bundled package with its licence, and the file ships in the build's root.
 */
function thirdPartyNoticesPlugins(edition: "desktop" | "web"): { app: Plugin[]; worker: () => Plugin } {
  const bundled = new Map<string, BundledPackage>();
  const collect = (): Plugin => ({
    ...(license({
      // Its package.json is read from cwd unless named: the policy checker loads this config from the root.
      cwd: fileURLToPath(new URL(".", import.meta.url)),
      thirdParty: (dependencies) => {
        for (const { name, license } of dependencies) {
          if (name) bundled.set(`${name}\0${license ?? ""}`, { name, license: license ?? null });
        }
      },
    }) as Plugin),
    apply: "build",
  });
  const ship: Plugin = {
    name: "canopi-third-party-notices",
    apply: "build",
    generateBundle: {
      order: "post",
      handler() {
        const list = [...bundled.values()].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
        mkdirSync(notices.BUNDLED_LIST_DIR, { recursive: true });
        writeFileSync(join(notices.BUNDLED_LIST_DIR, `${edition}.json`), `${JSON.stringify(list, null, 1)}\n`);
        const text = readFileSync(notices.NOTICES_PATH, "utf8");
        const missing = notices.missingFromNotices(text, list);
        if (missing.length > 0) {
          this.error(`THIRD_PARTY_NOTICES.md does not name ${missing.join(", ")}, bundled by this ${edition} build: run npm run generate:notices and commit the file.`);
        }
        this.emitFile({ type: "asset", fileName: "THIRD_PARTY_NOTICES.md", source: text });
      },
    },
  };
  return { app: [collect(), ship], worker: collect };
}

/**
 * Lists every chunk of a build (file name, chunk name, entry or not, its static imports and the packages whose code it
 * renders) in node_modules/.canopi-build/<edition>.json, so the identifier scanner checks the named vendor chunks, the
 * notices' chunk and the entry's static graph on the written build, with no second build (design check A22).
 */
function chunkPackagesPlugin(edition: "desktop" | "web"): Plugin {
  const packageOf = (id: string) => {
    const segments = id.replaceAll("\\", "/").split("/node_modules/").slice(1).at(-1)?.split("/");
    if (!segments) return [];
    return [segments[0]!.startsWith("@") ? `${segments[0]}/${segments[1]}` : segments[0]!];
  };
  return {
    name: "canopi-chunk-packages",
    apply: "build",
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        const chunks = Object.values(bundle).flatMap((file) => file.type !== "chunk" ? [] : [{
          fileName: file.fileName,
          name: file.name,
          isEntry: file.isEntry, imports: file.imports,
          packages: [...new Set(Object.entries(file.modules).flatMap(([id, module]) => module.renderedLength > 0 ? packageOf(id) : []))].sort(),
        }]);
        mkdirSync(CHUNK_FACTS_DIR, { recursive: true });
        writeFileSync(join(CHUNK_FACTS_DIR, `${edition}.json`), `${JSON.stringify({ chunks }, null, 1)}\n`);
      },
    },
  };
}

/** The shuffle seed: pinned, or CANOPI_TEST_SEED when set. A seed from the environment is printed once per run. */
function testSeed(): number {
  const fromEnvironment = [TEST_SEED_ENV, FC_SEED_ENV].filter((name) => process.env[name]);
  if (fromEnvironment.length > 0) console.info(fromEnvironment.map((name) => `${name}=${process.env[name]}`).join(" "));
  const value = process.env[TEST_SEED_ENV];
  if (!value) return PINNED_TEST_SEED;
  if (!/^-?\d+$/.test(value.trim()) || !Number.isSafeInteger(Number(value))) {
    throw new Error(`${TEST_SEED_ENV} must be a whole number, got "${value}"`);
  }
  return Number(value);
}

// Forward slashes, as Vite's module ids are on every platform (fileURLToPath gives backslashes on Windows).
const MAPLIBRE_SOURCE_DIR = normalizePath(fileURLToPath(new URL('./node_modules/maplibre-gl/src/', import.meta.url)));

/**
 * Test-only, for the `maplibre-gl-source` alias: MapLibre's sources are written for TypeScript's legacy class fields
 * (`useDefineForClassFields: false`, which esbuild assumed for a file with no tsconfig). Oxc, Vite 8's transform, finds
 * no tsconfig in the package and keeps a subclass's bare field declarations, which reset what the base constructor set
 * (`_transitioningPaint` undefined in FillStyleLayer). Removing the initializer-less fields restores MapLibre's own
 * semantics for those files only; app code keeps the tsconfig's define semantics.
 */
function mapLibreSourceClassFieldsPlugin(): Plugin {
  return {
    name: "canopi-maplibre-source-class-fields",
    enforce: "pre",
    apply: (_config, { mode }) => mode === "test",
    async transform(code, id) {
      const file = normalizePath(id.replace(/\?.*$/, ""));
      if (!file.startsWith(MAPLIBRE_SOURCE_DIR) || !file.endsWith(".ts")) return null;
      const result = await transformWithOxc(code, file, { typescript: { removeClassFieldsWithoutInitializer: true } });
      return { code: result.code, map: result.map };
    },
  };
}

/**
 * Quotes every non-ASCII property name in a built chunk: object and class keys become string keys, `a.\u088F` becomes
 * `a["\u088F"]`. Oxc's minifier turns a quoted key such as "\u088f" (geotiff-geokeys-to-proj4's table) into a bare
 * identifier, `output.charset: "ascii"` only escapes it, and engines whose Unicode identifier tables are older reject
 * the whole script: WebKitGTK (Desktop on Linux) refused the raster display worker and no GeoTIFF drew
 * (canopi-f47t.52.228.18). No Oxc option keeps such keys quoted, and minification follows renderChunk, so the rewrite
 * runs on the minified chunk in generateBundle. Rolldown hashes a chunk's name before that hook, so the hash folds in this
 * config's source and the Vite and Rolldown versions: changing the rewrite renames every chunk, and a Web name never changes bytes under a long cache.
 * scripts/check-build-identifiers.mjs gates every build, so a non-ASCII binding or label this cannot quote fails there.
 */
function asciiIdentifierKeysPlugin(): Plugin {
  return {
    name: "canopi-ascii-identifier-keys",
    apply: "build",
    augmentChunkHash: () => ASCII_KEYS_REWRITE_ID,
    generateBundle: {
      order: "post",
      handler(_options, bundle) {
        for (const file of Object.values(bundle)) {
          if (file.type !== "chunk") continue;
          const code = quoteNonAsciiPropertyNames(file.fileName, file.code);
          if (code === file.code) continue;
          // The rewrite shifts columns: a source map would need composing first (builds emit none).
          if (file.map) this.error(`${file.fileName} has a source map that quoting its non-ASCII property names would break.`);
          file.code = code;
        }
      },
    },
  };
}

const NON_ASCII = /[^\x00-\x7f]/;
// The salt is this whole config file and the Vite and Rolldown versions (their parser and minifier shape the rewrite's
// input): any change that could change the rewrite's output renames every chunk.
const ASCII_KEYS_REWRITE_ID = createHash("sha256")
  .update(readFileSync(fileURLToPath(import.meta.url)))
  .update(`${viteVersion} ${rolldownVersion}`)
  .digest("hex")
  .slice(0, 16);
type EstreeNode = { type: string; start: number; end: number; [key: string]: unknown };

function quoteNonAsciiPropertyNames(fileName: string, code: string): string {
  if (!NON_ASCII.test(code) && !code.includes("\\u")) return code;
  const { program, errors } = parseSync(fileName, code, { sourceType: "module" });
  if (errors.length > 0) throw new Error(`${fileName} does not parse after minification: ${errors[0]!.message}`);
  const edits: { start: number; end: number; text: string }[] = [];
  const nonAscii = (node: unknown): node is EstreeNode =>
    (node as EstreeNode | null)?.type === "Identifier" && NON_ASCII.test((node as unknown as { name: string }).name);
  // The identifier's own text, raw or escaped, means the same name inside a string literal.
  const quoted = (node: EstreeNode) => `"${code.slice(node.start, node.end)}"`;
  const stack: unknown[] = [program];
  while (stack.length > 0) {
    const node = stack.pop() as EstreeNode;
    const key = node.key;
    if (node.computed === false && nonAscii(key) && (
      (node.type === "Property" && node.shorthand === false)
      || node.type === "MethodDefinition" || node.type === "PropertyDefinition" || node.type === "AccessorProperty"
    )) {
      edits.push({ start: key.start, end: key.end, text: quoted(key) });
    }
    const property = node.property;
    if (node.type === "MemberExpression" && node.computed === false && nonAscii(property)) {
      // Minified output has nothing between the dot (or `?.`) and the name.
      const dot = property.start - (node.optional ? 2 : 1);
      if (code.slice(dot, property.start) !== (node.optional ? "?." : ".")) {
        throw new Error(`${fileName}: no dot before the property name at offset ${property.start}.`);
      }
      edits.push({ start: dot, end: property.end, text: `${node.optional ? "?." : ""}[${quoted(property)}]` });
    }
    for (const child of Object.values(node)) {
      if (Array.isArray(child)) {
        for (const item of child) if (item && typeof item === "object") stack.push(item);
      } else if (child && typeof child === "object") {
        stack.push(child);
      }
    }
  }
  edits.sort((a, b) => b.start - a.start);
  let result = code;
  for (const edit of edits) result = result.slice(0, edit.start) + edit.text + result.slice(edit.end);
  return result;
}

const GLOBAL_STYLES_CHUNK = "global-styles";
const GLOBAL_STYLESHEET = /[\\/]src[\\/]styles[\\/]global\.css$/;
/** The page's first stylesheets, by chunk name, in cascade order; every other initial stylesheet follows them. */
const INITIAL_STYLESHEET_CHUNKS = ["maplibre-gl", GLOBAL_STYLES_CHUNK] as const;

/**
 * Builds link the page's stylesheets as 2.0.3 did: MapLibre's, then global.css, then every CSS Module's, so a module wins
 * each specificity tie with global.css and global.css each tie with MapLibre. Vite links the CSS of the chunks the
 * entry imports, in Rolldown's import order, before the entry's own; Rolldown splits the entry's shared dependencies
 * into chunks (whose modules' CSS would then precede global.css) and orders the imports itself, so the order is set
 * here, after Vite writes the page, whatever the chunks are. Cascade layers would instead change every tie that
 * specificity decides today. Lazy chunks' stylesheets load later at runtime, as before.
 */
function initialStylesheetOrderPlugin(): Plugin {
  return {
    name: "canopi-initial-stylesheet-order",
    apply: "build",
    transformIndexHtml: {
      order: "post",
      handler(html, { bundle }) {
        if (!bundle) return html;
        const firstFiles = INITIAL_STYLESHEET_CHUNKS.map((chunk) => {
          const asset = Object.values(bundle).find((file) => file.type === "asset" && file.names.includes(`${chunk}.css`));
          if (!asset) throw new Error(`No ${chunk}.css stylesheet in the build: the page's cascade order cannot be kept.`);
          return asset.fileName;
        });
        const links = [...html.matchAll(/<link rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g)];
        const rank = (href: string) => {
          const index = firstFiles.findIndex((file) => href.endsWith(`/${file}`));
          return index < 0 ? firstFiles.length : index;
        };
        for (const file of firstFiles) {
          if (!links.some((link) => link[1]!.endsWith(`/${file}`))) throw new Error(`The page does not link ${file}.`);
        }
        // Stable: the module stylesheets keep Vite's order after the first ones.
        const ordered = [...links].sort((a, b) => rank(a[1]!) - rank(b[1]!));
        let next = 0;
        return html.replace(/<link rel="stylesheet"[^>]*href="([^"]+)"[^>]*>/g, () => ordered[next++]![0]);
      },
    },
  };
}

const LOCALE_DIR = fileURLToPath(new URL("./src/i18n/", import.meta.url));

/**
 * The start-up guard (canopi-4kfl, 2.1-M471, 2.1-M489): src/boot-guard/guard.ts with the edition's strings from every locale
 * file, ES2015 in a function scope, as a hashed classic script before the entry module; nothing in public/ (2.1-M176). A
 * missing string, a result that is not one plain script or a page without one module script fails either edition's build.
 */
function bootGuardPlugin(edition: "desktop" | "web"): Plugin {
  let base = "/";
  return {
    name: "canopi-boot-guard", apply: "build",
    configResolved: (config) => void (base = config.base),
    async buildStart() {
      const texts: Record<string, { title: string; hint: string }> = {};
      for (const file of readdirSync(LOCALE_DIR).filter((name) => name.endsWith(".json")).sort()) {
        const startup = (JSON.parse(readFileSync(join(LOCALE_DIR, file), "utf8")) as { startup?: Record<string, unknown> }).startup;
        const [title, hint] = [startup?.title, startup?.[`${edition}Hint`]];
        if (typeof title !== "string" || typeof hint !== "string") this.error(`src/i18n/${file} lacks startup.title or startup.${edition}Hint.`);
        texts[file.slice(0, -".json".length)] = { title, hint };
      }
      const { code } = await transformWithOxc(readFileSync(new URL("./src/boot-guard/guard.ts", import.meta.url), "utf8"), "guard.ts",
        { lang: "ts", target: "es2015", define: { __CANOPI_BOOT_GUARD_TEXTS__: JSON.stringify(texts) } });
      // Oxc keeps the file a module (`export {};`). The guard's code is ASCII: other characters are string text, escaped.
      const script = `(function () {\n${code.replace(/^export \{\};$/m, "")}})();\n`.replace(/[^\x00-\x7f]/g, (char) => `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`);
      const { errors } = parseSync("boot-guard.js", script, { sourceType: "script" });
      if (errors.length > 0) this.error(`The start-up guard is not one plain script: ${errors[0]!.message}.`);
      this.emitFile({ type: "asset", name: "boot-guard.js", source: script });
    },
    transformIndexHtml: { order: "post", handler(html, { bundle }) {
      if (!bundle) return html;
      const guard = Object.values(bundle).find((file) => file.type === "asset" && file.names.includes("boot-guard.js"));
      const modules = html.match(/<script\b[^>]*\btype="module"[^>]*><\/script>/g) ?? [];
      if (!guard || modules.length !== 1) throw new Error(`The ${edition} page has ${modules.length} module scripts and ${guard ? "a" : "no"} start-up guard; it needs one of each.`);
      return html.replace(modules[0]!, `<script src="${base}${guard.fileName}"></script>\n    ${modules[0]}`);
    } },
  };
}

/** policy/layers.json's package rows in order, generated by policy/generate.mjs: the chunk each package's code joins. */
const VENDOR_CHUNK_ROWS = (JSON.parse(readFileSync(new URL("./build-facts.generated.json", import.meta.url), "utf8")) as {
  chunkRows: { pattern: string; chunk: string | null }[];
}).chunkRows;

/**
 * The named chunk of a node_modules module, the first package row matching any package on its path winning (a row
 * ending in "/" is a scope or directory, any other names one package; "*" every package). One group whose name is
 * this function: a module's dependencies join its chunk unless they name their own, as on Rollup.
 */
function vendorChunk(id: string): string | null {
  const packages = id.replaceAll("\\", "/").split("node_modules/").slice(1);
  // The LZW codec and decoder load on demand: their top-level await in an eager chunk would defer the mount (canopi-72fm).
  if (!packages.length || packages.some((pkg) => /^@developmentseed\/(geotiff\/dist\/codecs\/lzw\.js|lzw-tiff-decoder\/)/.test(pkg))) return null;
  const row = VENDOR_CHUNK_ROWS.find(({ pattern }) => pattern === "*" || packages.some((pkg) =>
    pattern.endsWith("/") ? pkg.startsWith(pattern) : pkg === pattern || pkg.startsWith(`${pattern}/`)));
  return row?.chunk ?? null;
}

function galleryDevEntryPlugin(enabled: boolean, isBuild: boolean): Plugin {
  return {
    name: "canopi-gallery-dev-entry",
    configureServer(server) {
      if (!enabled) return;
      server.middlewares.use((req, _res, next) => {
        const url = req.url ? new URL(req.url, "http://canopi.local") : null;
        if (url && (url.pathname === "/" || url.pathname === "/index.html")) req.url = `/gallery.html${url.search}`;
        next();
      });
    },
    buildStart() { if (enabled && isBuild) throw new Error("The UI gallery is development-only."); },
  };
}

function webEditionDevEntryPlugin(enabled: boolean): Plugin {
  return {
    name: "canopi-web-edition-dev-entry",
    apply: "serve",
    configureServer(server) {
      if (!enabled) return;
      server.middlewares.use((request, _response, next) => {
        request.url = resolveWebEditionDevHtmlUrl(request.url) ?? request.url;
        next();
      });
    },
  };
}

interface WebCatalog {
  /** `assets/catalog/<first 16 hex of the manifest's SHA-256>/` (2.1-M176). */
  readonly path: string;
  readonly root: string;
  readonly files: readonly string[];
}

function readWebCatalog(root: string): WebCatalog | null {
  const manifest = join(root, "manifest.json");
  if (!existsSync(manifest)) return null;
  const bytes = readFileSync(manifest);
  const id = createHash("sha256").update(bytes).digest("hex").slice(0, 16);
  // Only what the admitted manifest lists: leftovers of an earlier generation never reach a build (review S10).
  let listed: string[];
  try {
    listed = admitWebCatalogManifest(JSON.parse(new TextDecoder().decode(bytes))).files.map((asset) => asset.path);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    throw new Error(`${manifest} does not fit this build's catalog contract; run npm run generate:web-catalog.\n${reason}`);
  }
  const files = ["manifest.json", ...listed].sort();
  return { path: `assets/catalog/${id}/`, root, files };
}

const CATALOG_CONTENT_TYPES: Readonly<Record<string, string>> = {
  ".json": "application/json; charset=utf-8",
  ".parquet": "application/vnd.apache.parquet",
};

/**
 * Places the generated catalog in a Web build under its content-named directory and serves the same layout,
 * byte ranges included, in development. A release never rewrites a path an open tab of an older release reads.
 */
function webCatalogPlugin(catalog: WebCatalog | null): Plugin {
  let command: "build" | "serve" = "serve";
  let base = "/";
  return {
    name: "canopi-web-catalog",
    configResolved(config) {
      command = config.command;
      base = config.base;
    },
    buildStart() {
      if (!catalog || command !== "build") return;
      for (const file of catalog.files) {
        this.emitFile({ type: "asset", fileName: `${catalog.path}${file}`, source: readFileSync(join(catalog.root, file)) });
      }
    },
    configureServer(server) {
      if (!catalog) return;
      server.middlewares.use((request, response, next) => {
        const prefix = `${base}${catalog.path}`;
        const pathname = (request.url ?? "").split("?")[0] ?? "";
        const file = pathname.startsWith(prefix) ? decodeURIComponent(pathname.slice(prefix.length)) : "";
        if (!catalog.files.includes(file)) return next();
        const target = resolve(catalog.root, file);
        const size = statSync(target).size;
        const range = /^bytes=(\d*)-(\d*)$/.exec(String(request.headers.range ?? ""));
        response.setHeader("Content-Type", CATALOG_CONTENT_TYPES[file.slice(file.lastIndexOf("."))] ?? "application/octet-stream");
        response.setHeader("Accept-Ranges", "bytes");
        const bytes = readFileSync(target);
        if (!range || (range[1] === "" && range[2] === "")) {
          response.setHeader("Content-Length", String(size));
          response.end(bytes);
          return;
        }
        const start = range[1] === "" ? Math.max(0, size - Number(range[2])) : Number(range[1]);
        const end = range[1] === "" || range[2] === "" ? size - 1 : Math.min(Number(range[2]), size - 1);
        if (start > end || start >= size) {
          response.statusCode = 416;
          response.setHeader("Content-Range", `bytes */${size}`);
          response.end();
          return;
        }
        response.statusCode = 206;
        response.setHeader("Content-Range", `bytes ${start}-${end}/${size}`);
        response.setHeader("Content-Length", String(end - start + 1));
        response.end(bytes.subarray(start, end + 1));
      });
    },
  };
}
