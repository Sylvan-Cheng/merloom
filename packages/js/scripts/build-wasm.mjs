#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const pkgDir = path.resolve(__dirname, '..');
const repoRoot = path.resolve(pkgDir, '..', '..');

function runWasmOptIfAvailable(wasmPath) {
  try {
    execFileSync('wasm-opt', ['--version'], { stdio: 'ignore' });
  } catch (err) {
    if (err && err.code === 'ENOENT') {
      console.log('[build-wasm] wasm-opt not found on PATH; skipping post-optimization.');
      return;
    }
    console.log('[build-wasm] wasm-opt unavailable; skipping post-optimization.');
    return;
  }

  const tmpPath = `${wasmPath}.opt.wasm`;
  const featureFlags = [
    '--enable-bulk-memory',
    '--enable-nontrapping-float-to-int',
    '--enable-sign-ext',
    '--enable-mutable-globals',
    '--enable-multivalue',
    '--enable-reference-types',
  ];

  const attempt = (flags) => {
    execFileSync('wasm-opt', ['-Oz', ...flags, wasmPath, '-o', tmpPath], {
      stdio: 'inherit',
    });
    fs.renameSync(tmpPath, wasmPath);
  };

  try {
    console.log('[build-wasm] Optimizing with wasm-opt -Oz...');
    attempt(featureFlags);
  } catch {
    if (fs.existsSync(tmpPath)) {
      fs.rmSync(tmpPath, { force: true });
    }
    try {
      attempt([]);
    } catch (err) {
      if (fs.existsSync(tmpPath)) {
        fs.rmSync(tmpPath, { force: true });
      }
      console.warn(
        `[build-wasm] Warning: wasm-opt failed (${err instanceof Error ? err.message : String(err)}); keeping un-optimized WASM.`,
      );
    }
  }
}

console.log('[build-wasm] Building merloom-wasm (wasm32-unknown-unknown --profile wasm-release)...');
execFileSync(
  'cargo',
  ['build', '-p', 'merloom-wasm', '--target', 'wasm32-unknown-unknown', '--profile', 'wasm-release'],
  { cwd: repoRoot, env: process.env, stdio: 'inherit' },
);

const srcWasm = path.join(
  repoRoot,
  'target',
  'wasm32-unknown-unknown',
  'wasm-release',
  'merloom_wasm.wasm',
);
const dstDir = path.join(pkgDir, 'wasm');
const dstWasm = path.join(dstDir, 'merloom_wasm.wasm');

fs.mkdirSync(dstDir, { recursive: true });
fs.copyFileSync(srcWasm, dstWasm);

runWasmOptIfAvailable(dstWasm);

const rawBytes = fs.readFileSync(dstWasm);
const gzBytes = gzipSync(rawBytes, { level: 9 });
const jsBytes = fs.readFileSync(path.join(pkgDir, 'dist', 'index.js'));
const jsGzBytes = gzipSync(jsBytes, { level: 9 });

const fmtKB = (n) => `${(n / 1024).toFixed(2)} KB (${n.toLocaleString('en-US')} B)`;

console.log(`[build-wasm] Copied -> ${dstWasm}`);
console.log(`[build-wasm] merloom_wasm.wasm : raw ${fmtKB(rawBytes.length)} | gzip ${fmtKB(gzBytes.length)}`);
console.log(`[build-wasm] dist/index.js     : raw ${fmtKB(jsBytes.length)} | gzip ${fmtKB(jsGzBytes.length)}`);
console.log(
  `[build-wasm] Total JS + WASM   : raw ${fmtKB(rawBytes.length + jsBytes.length)} | gzip ${fmtKB(gzBytes.length + jsGzBytes.length)}`,
);
