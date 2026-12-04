#!/usr/bin/env node
// canopi-library-wasm/build-wasm.mjs: builds the Web Data library terrain WASM module from source (2.1.3 N5d, 2.1-M151).
// Never committed: dist/ is git-ignored and imported via canopi-library-wasm/glue.js.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  BIND_ARGS,
  MODULE_PROFILE,
  cliVersion,
  lockedVersion,
  moduleRustflags,
  versionRefusal,
} from '../canopi-format-wasm/build-wasm.mjs';

const CRATE = 'canopi-library-wasm';
const TARGET = 'wasm32-unknown-unknown';
const CRATE_DIR = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.dirname(CRATE_DIR);
const OUT_DIR = path.join(CRATE_DIR, 'dist');

function installedCli() {
  try {
    return cliVersion(execFileSync('wasm-bindgen', ['--version'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }));
  } catch {
    return undefined;
  }
}

function main() {
  const locked = lockedVersion(fs.readFileSync(path.join(ROOT, 'Cargo.lock'), 'utf8'), 'wasm-bindgen');
  const refusal = versionRefusal(locked, installedCli());
  if (refusal) {
    console.error(`build-library-wasm: ${refusal}`);
    return 1;
  }
  const env = {
    ...process.env,
    ...MODULE_PROFILE,
    CARGO_ENCODED_RUSTFLAGS: moduleRustflags({
      env: process.env,
      home: os.homedir(),
      cargoHome: process.env.CARGO_HOME ?? path.join(os.homedir(), '.cargo'),
      root: ROOT,
      mvp: process.env.CANOPI_FORMAT_WASM_MVP === '1',
    }),
  };
  const run = (command, args) => execFileSync(command, args, { cwd: ROOT, env, stdio: 'inherit' });
  run('cargo', ['build', '--release', '--locked', '--target', TARGET, '-p', CRATE]);
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps', '--locked'], { cwd: ROOT, env, encoding: 'utf8' }));
  const module = path.join(metadata.target_directory, TARGET, 'release', `${CRATE.replaceAll('-', '_')}.wasm`);
  fs.rmSync(OUT_DIR, { recursive: true, force: true });
  run('wasm-bindgen', [...BIND_ARGS, '--out-dir', OUT_DIR, module]);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main();
