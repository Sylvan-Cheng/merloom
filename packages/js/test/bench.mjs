#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { gzipSync } from 'node:zlib';

import {
  THEMES,
  renderMermaidASCII as rsRenderASCII,
  renderMermaidSVG as rsRenderSVG,
} from '../dist/index.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const pkgDir = path.resolve(__dirname, '..');

function resolveBeautifulMermaidDir() {
  if (process.env.BM_PKG_DIR) {
    const candidate = path.resolve(process.env.BM_PKG_DIR);
    if (fs.existsSync(path.join(candidate, 'dist', 'index.js'))) {
      return candidate;
    }
    console.warn(`[bench] BM_PKG_DIR does not contain dist/index.js: ${candidate}`);
  }
  try {
    const req = createRequire(import.meta.url);
    return path.dirname(req.resolve('beautiful-mermaid/package.json'));
  } catch {
    return null;
  }
}

const BM_PKG_DIR = resolveBeautifulMermaidDir();
const BM_INDEX_URL = BM_PKG_DIR
  ? pathToFileURL(path.join(BM_PKG_DIR, 'dist', 'index.js')).href
  : null;
const bm = BM_INDEX_URL ? await import(BM_INDEX_URL) : null;

const ITERATIONS = Number(process.env.BENCH_ITERS || 80);
const WARMUP = Number(process.env.BENCH_WARMUP || 10);

const CASES = [
  {
    name: 'Flowchart (10 nodes + classDef + cycle)',
    mode: 'svg',
    source: `graph TD
    Start[开始编译] --> Check{检查语法}
    Check -->|通过| Build[构建产物]
    Check -->|失败| Err[编译错误]
    Build --> Test{运行测试}
    Test -->|通过| Deploy[部署上线]
    Test -->|失败| Fix[修复代码]
    Err --> Fix
    Fix --> Check
    Deploy --> Monitor([线上监控])
    Monitor --> Done((完成))
    classDef ok fill:var(--diagram-success),color:var(--diagram-bg)
    classDef err fill:var(--diagram-danger),color:var(--diagram-bg)
    classDef warn fill:var(--diagram-warning),color:var(--diagram-bg)
    classDef info fill:var(--diagram-info),color:var(--diagram-bg)
    class Start,Build,Deploy,Done ok
    class Err err
    class Fix warn
    class Check,Test info`,
  },
  {
    name: 'State Diagram (CJK)',
    mode: 'svg',
    source: `stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 开始
    处理中 --> 完成: 成功
    处理中 --> 失败: 出错
    失败 --> 空闲: 重试
    完成 --> [*]`,
  },
  {
    name: 'Sequence Diagram (CJK)',
    mode: 'svg',
    source: `sequenceDiagram
    participant 客户端
    participant 服务器
    participant 数据库
    客户端->>服务器: 发送请求
    服务器->>数据库: 查询数据
    数据库-->>服务器: 返回结果
    服务器-->>客户端: 响应数据`,
  },
  {
    name: 'Class Diagram (UML)',
    mode: 'svg',
    source: `classDiagram
    Animal <|-- Duck
    Animal <|-- Fish
    Animal: +int age
    Animal: +String gender
    Animal: +isMammal() bool
    Duck: +String beakColor
    Duck: +swim()
    Duck: +quack()
    Fish: -int size
    Fish: -canEat()`,
  },
  {
    name: 'ER Diagram (4 entities)',
    mode: 'svg',
    source: `erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE_ITEM : contains
    PRODUCT ||--o{ LINE_ITEM : includes
    CUSTOMER {
      uuid id PK
      string email UK
      string name
    }
    ORDER {
      uuid id PK
      uuid customer_id FK
      decimal total
    }
    LINE_ITEM {
      uuid order_id PK,FK
      uuid product_id FK
      int qty
    }
    PRODUCT {
      uuid id PK
      string sku UK
    }`,
  },
  {
    name: 'XYChart (Bar + Line)',
    mode: 'svg',
    source: `xychart-beta
    title "Quarterly Revenue"
    x-axis [Q1, Q2, Q3, Q4]
    y-axis "USD (k)" 0 --> 200
    bar [95, 130, 155, 190]
    line [80, 120, 150, 185]`,
  },
  {
    name: 'ASCII / Unicode (CJK Flowchart)',
    mode: 'ascii',
    source: `graph TD
    A[开始] --> B{检查条件}
    B -->|满足| C[执行操作]
    B -->|不满足| D[结束]
    C --> D`,
  },
  {
    name: 'Pie Chart (merloom upgrade)',
    mode: 'svg',
    rsOnly: true,
    source: `pie showData
    title Traffic Share
    "Organic" : 48.5
    "Direct" : 27.3
    "Referral" : 16.2
    "RSS" : 8.0`,
  },
];

function percentile(sorted, p) {
  const idx = Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length));
  return sorted[idx];
}

function measureWarm(fn, iters = ITERATIONS, warmup = WARMUP) {
  for (let i = 0; i < warmup; i++) fn();
  const times = new Array(iters);
  for (let i = 0; i < iters; i++) {
    const t0 = performance.now();
    fn();
    times[i] = performance.now() - t0;
  }
  times.sort((a, b) => a - b);
  const avg = times.reduce((a, b) => a + b, 0) / times.length;
  return {
    avg,
    p50: percentile(times, 50),
    p95: percentile(times, 95),
  };
}

function measureColdSubprocess(moduleUrl, fnName, source) {
  const script = `
    import { performance } from 'node:perf_hooks';
    const t0 = performance.now();
    const mod = await import(${JSON.stringify(moduleUrl)});
    const tImport = performance.now();
    const out = mod[${JSON.stringify(fnName)}](${JSON.stringify(source)});
    const tEnd = performance.now();
    if (!out || out.length < 10) throw new Error('empty render');
    console.log(JSON.stringify({ totalMs: tEnd - t0, importMs: tImport - t0, firstRenderMs: tEnd - tImport }));
  `;
  const raw = execFileSync(process.execPath, ['--input-type=module', '-e', script], {
    encoding: 'utf8',
  }).trim();
  return JSON.parse(raw);
}

function measureFileSizes(filePaths) {
  let raw = 0;
  let gzip = 0;
  for (const p of filePaths) {
    if (!fs.existsSync(p)) continue;
    const buf = fs.readFileSync(p);
    raw += buf.length;
    gzip += gzipSync(buf, { level: 9 }).length;
  }
  return { raw, gzip };
}

function collectRuntimeBundleSizes() {
  const rsFiles = [
    path.join(pkgDir, 'dist', 'index.js'),
    path.join(pkgDir, 'wasm', 'merloom_wasm.wasm'),
  ];
  const rs = measureFileSizes(rsFiles);

  if (!BM_PKG_DIR) {
    return { rs, bm: null };
  }

  const bmFiles = [path.join(BM_PKG_DIR, 'dist', 'index.js')];
  try {
    const realPkg = fs.realpathSync(path.join(BM_PKG_DIR, 'package.json'));
    const req = createRequire(realPkg);
    bmFiles.push(req.resolve('elkjs/lib/elk.bundled.js'));
    // Include entities runtime files used by beautiful-mermaid
    const entitiesEntry = req.resolve('entities');
    const entitiesDir = path.dirname(entitiesEntry);
    for (const f of fs.readdirSync(entitiesDir, { recursive: true })) {
      const full = path.join(entitiesDir, String(f));
      if (full.endsWith('.js') && fs.statSync(full).isFile()) {
        bmFiles.push(full);
      }
    }
  } catch (err) {
    console.warn('[bench] Warning resolving beautiful-mermaid dependencies:', err.message);
  }
  const bmSize = measureFileSizes(bmFiles);
  return { rs, bm: bmSize };
}

const fmtMs = (n) => `${n.toFixed(3)} ms`;
const fmtKB = (bytes) => `${(bytes / 1024).toFixed(1)} KB`;

console.log(`# merloom${bm ? ' vs beautiful-mermaid' : ''} Benchmark\n`);
console.log(`- Runtime: Node.js ${process.version} (${process.platform}/${process.arch})`);
console.log(`- Warmup: ${WARMUP} iterations | Measured: ${ITERATIONS} iterations per case`);
if (!bm) {
  console.log('- Baseline: beautiful-mermaid not found (set BM_PKG_DIR to enable head-to-head comparison)');
}
console.log('');

// 1. Cold start comparison (fresh subprocess: import + first flowchart SVG render)
const rsUrl = pathToFileURL(path.join(pkgDir, 'dist', 'index.js')).href;
const coldSample = CASES[0].source;
const coldRs = measureColdSubprocess(rsUrl, 'renderMermaidSVG', coldSample);
const coldBm = BM_INDEX_URL ? measureColdSubprocess(BM_INDEX_URL, 'renderMermaidSVG', coldSample) : null;

console.log(`## Cold Start (Fresh Node Process: Import + First Flowchart SVG Render)\n`);
if (coldBm) {
  console.log(`| Engine | Import | First Render | Total Cold Start | Speedup |`);
  console.log(`| --- | ---: | ---: | ---: | ---: |`);
  console.log(
    `| **merloom (WASM)** | ${fmtMs(coldRs.importMs)} | ${fmtMs(coldRs.firstRenderMs)} | **${fmtMs(coldRs.totalMs)}** | **${(coldBm.totalMs / coldRs.totalMs).toFixed(2)}x** |`,
  );
  console.log(
    `| beautiful-mermaid (JS + ELK) | ${fmtMs(coldBm.importMs)} | ${fmtMs(coldBm.firstRenderMs)} | ${fmtMs(coldBm.totalMs)} | 1.00x |\n`,
  );
} else {
  console.log(`| Engine | Import | First Render | Total Cold Start |`);
  console.log(`| --- | ---: | ---: | ---: |`);
  console.log(
    `| **merloom (WASM)** | ${fmtMs(coldRs.importMs)} | ${fmtMs(coldRs.firstRenderMs)} | **${fmtMs(coldRs.totalMs)}** |\n`,
  );
}

// 2. Warm latency table
console.log(`## Warm Render Latency (${ITERATIONS} iterations)\n`);
if (bm) {
  console.log(
    `| Diagram | merloom avg | merloom p95 | beautiful-mermaid avg | beautiful-mermaid p95 | Speedup (avg) |`,
  );
  console.log(`| --- | ---: | ---: | ---: | ---: | ---: |`);
} else {
  console.log(`| Diagram | merloom avg | merloom p50 | merloom p95 |`);
  console.log(`| --- | ---: | ---: | ---: |`);
}

const svgOpts = THEMES['zinc-dark'];
const asciiOpts = { useAscii: false, colorMode: 'none' };

for (const tc of CASES) {
  const rsFn =
    tc.mode === 'svg'
      ? () => rsRenderSVG(tc.source, svgOpts)
      : () => rsRenderASCII(tc.source, asciiOpts);
  const rsStats = measureWarm(rsFn);

  if (!bm) {
    console.log(
      `| ${tc.name} | **${fmtMs(rsStats.avg)}** | ${fmtMs(rsStats.p50)} | ${fmtMs(rsStats.p95)} |`,
    );
    continue;
  }

  if (tc.rsOnly) {
    console.log(
      `| ${tc.name} | **${fmtMs(rsStats.avg)}** | ${fmtMs(rsStats.p95)} | _unsupported_ | — | N/A |`,
    );
    continue;
  }

  let bmStats = null;
  let bmErr = null;
  try {
    const bmFn =
      tc.mode === 'svg'
        ? () => bm.renderMermaidSVG(tc.source, svgOpts)
        : () => bm.renderMermaidASCII(tc.source, asciiOpts);
    bmStats = measureWarm(bmFn);
  } catch (err) {
    bmErr = err.message;
  }

  if (bmStats) {
    const speedup = bmStats.avg / rsStats.avg;
    console.log(
      `| ${tc.name} | **${fmtMs(rsStats.avg)}** | ${fmtMs(rsStats.p95)} | ${fmtMs(bmStats.avg)} | ${fmtMs(bmStats.p95)} | **${speedup.toFixed(2)}x** |`,
    );
  } else {
    console.log(
      `| ${tc.name} | **${fmtMs(rsStats.avg)}** | ${fmtMs(rsStats.p95)} | _error: ${bmErr}_ | — | N/A |`,
    );
  }
}

// 3. Bundle size table
const sizes = collectRuntimeBundleSizes();
if (sizes.bm) {
  console.log(`\n## Runtime Bundle Size (JS + WASM vs JS + elkjs + entities)\n`);
  console.log(`| Package | Raw Size | Gzip Size (level 9) | Size Reduction (Raw) | Size Reduction (Gzip) |`);
  console.log(`| --- | ---: | ---: | ---: | ---: |`);
  console.log(
    `| **merloom** (zero deps) | **${fmtKB(sizes.rs.raw)}** | **${fmtKB(sizes.rs.gzip)}** | **${(sizes.bm.raw / sizes.rs.raw).toFixed(1)}x smaller** | **${(sizes.bm.gzip / sizes.rs.gzip).toFixed(1)}x smaller** |`,
  );
  console.log(
    `| beautiful-mermaid + elkjs + entities | ${fmtKB(sizes.bm.raw)} | ${fmtKB(sizes.bm.gzip)} | 1.0x | 1.0x |`,
  );
} else {
  console.log(`\n## Runtime Bundle Size (Zero Dependencies)\n`);
  console.log(`| Package | Raw Size | Gzip Size (level 9) |`);
  console.log(`| --- | ---: | ---: |`);
  console.log(`| **merloom** (zero deps) | **${fmtKB(sizes.rs.raw)}** | **${fmtKB(sizes.rs.gzip)}** |`);
}
