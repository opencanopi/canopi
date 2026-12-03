// desktop/web/scripts/web-edition-plugins.mjs: Vite build/dev plugins for Web Edition's same-origin
// gzipped DuckDB-WASM (~8 MiB, under Cloudflare Pages' 25 MiB cap), DuckDB worker script, and live `canopi-sw`.

import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { rolldown } from "rolldown";

const DUCKDB_DIST_DIR = fileURLToPath(new URL("../node_modules/@duckdb/duckdb-wasm/dist/", import.meta.url));
const CLOUDFLARE_PAGES_MAX_FILE_BYTES = 25 * 1024 * 1024;
const CANOPI_SW_ENTRY = fileURLToPath(new URL("../src/editions/web/canopi-sw.ts", import.meta.url));
const CANOPI_SW_PRIMITIVES = fileURLToPath(new URL("../src/editions/web/service-worker-primitives.ts", import.meta.url));

export function readWebDuckDbAssets() {
  const rawWasm = readFileSync(join(DUCKDB_DIST_DIR, "duckdb-eh.wasm"));
  const wasmGzBytes = gzipSync(rawWasm, { level: 9 });
  if (wasmGzBytes.byteLength >= CLOUDFLARE_PAGES_MAX_FILE_BYTES) {
    throw new Error(`duckdb-eh.wasm.gz is ${wasmGzBytes.byteLength} bytes, exceeding the 25 MiB Pages limit.`);
  }
  const wasmHash = createHash("sha256").update(wasmGzBytes).digest("hex").slice(0, 16);
  const workerBytes = readFileSync(join(DUCKDB_DIST_DIR, "duckdb-browser-eh.worker.js"));
  const workerHash = createHash("sha256").update(workerBytes).digest("hex").slice(0, 16);
  return {
    wasmGzPath: `assets/duckdb-eh-wasm-${wasmHash}.gz`,
    wasmGzBytes,
    workerPath: `assets/duckdb-browser-eh.worker-${workerHash}.js`,
    workerBytes,
  };
}

export function webDuckDbAssetsPlugin(assets) {
  let command = "serve";
  let base = "/";
  return {
    name: "canopi-web-duckdb-assets",
    configResolved(config) {
      command = config.command;
      base = config.base;
    },
    buildStart() {
      if (!assets || command !== "build") return;
      this.emitFile({ type: "asset", fileName: assets.wasmGzPath, source: assets.wasmGzBytes });
      this.emitFile({ type: "asset", fileName: assets.workerPath, source: assets.workerBytes });
    },
    configureServer(server) {
      if (!assets) return;
      server.middlewares.use((request, response, next) => {
        const pathname = (request.url ?? "").split("?")[0] ?? "";
        if (pathname === `${base}${assets.wasmGzPath}`) {
          response.setHeader("Content-Type", "application/gzip");
          response.setHeader("Content-Length", String(assets.wasmGzBytes.byteLength));
          response.end(assets.wasmGzBytes);
          return;
        }
        if (pathname === `${base}${assets.workerPath}`) {
          response.setHeader("Content-Type", "text/javascript; charset=utf-8");
          response.setHeader("Content-Length", String(assets.workerBytes.byteLength));
          response.end(assets.workerBytes);
          return;
        }
        next();
      });
    },
  };
}

export function computeWebServiceWorkerPath(appVersion) {
  const hash = createHash("sha256")
    .update(readFileSync(CANOPI_SW_ENTRY))
    .update(readFileSync(CANOPI_SW_PRIMITIVES))
    .update(appVersion)
    .digest("hex")
    .slice(0, 16);
  return `assets/canopi-sw-${hash}.js`;
}

function webServiceWorkerPlugin(enabled, fileName, appVersion, target) {
  return {
    name: "canopi-web-service-worker",
    apply: "build",
    async buildStart() {
      if (!enabled) return;
      const bundle = await rolldown({
        input: CANOPI_SW_ENTRY,
        transform: {
          target: [...target],
          define: { __CANOPI_APP_VERSION__: JSON.stringify(appVersion) },
        },
      });
      try {
        const { output } = await bundle.generate({ format: "iife", name: "canopiSw", charset: "ascii" });
        const chunk = output.find((item) => item.type === "chunk");
        if (!chunk) this.error("canopi-sw.ts produced no output chunk.");
        this.emitFile({ type: "asset", fileName, source: chunk.code });
      } finally {
        await bundle.close();
      }
    },
  };
}

export function webEditionExtraPlugins(isWebEdition, appVersion, target) {
  const duckDb = isWebEdition ? readWebDuckDbAssets() : null;
  const swPath = isWebEdition ? computeWebServiceWorkerPath(appVersion) : "canopi-sw.js";
  return {
    plugins: [
      webDuckDbAssetsPlugin(duckDb),
      webServiceWorkerPlugin(isWebEdition, swPath, appVersion, target),
    ],
    define: {
      __CANOPI_DUCKDB_WASM_GZ_PATH__: JSON.stringify(duckDb?.wasmGzPath ?? "assets/duckdb-eh.wasm.gz"),
      __CANOPI_DUCKDB_WORKER_PATH__: JSON.stringify(duckDb?.workerPath ?? "assets/duckdb-browser-eh.worker.js"),
      __CANOPI_SW_PATH__: JSON.stringify(swPath),
    },
  };
}
