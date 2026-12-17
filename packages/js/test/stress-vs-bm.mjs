#!/usr/bin/env node
/**
 * Comprehensive head-to-head stress test: `merloom` (Rust + WASM) vs `beautiful-mermaid` (JS + elkjs).
 *
 * Covers 8 stress dimensions:
 *   1. Scale sweep (Flowchart DAG + cycles: 10 -> 1,000 nodes)
 *   2. High-density / high-crossing graphs (bipartite & mesh topologies)
 *   3. Deeply nested & multi-direction subgraphs (up to 8 levels + 8 sibling clusters)
 *   4. Large CJK Sequence diagrams (up to 40 actors x 200 messages + nested blocks)
 *   5. Large Class & ER database schemas (40 classes / 30 ER tables)
 *   6. Multilingual / XSS / CJK / Emoji / Multiline / Disconnected-forest / XYChart torture
 *   7. Heavy ASCII / Unicode CJK alignment & speed torture
 *   8. Sustained throughput & WASM linear-memory leak audit (2,000 consecutive renders)
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const merloomEntry = pathToFileURL(path.resolve(__dirname, '../dist/index.js')).href;

function resolveBmEntry() {
  if (process.env.BM_PKG_DIR) {
    const candidate = path.join(path.resolve(process.env.BM_PKG_DIR), 'dist', 'index.js');
    if (fs.existsSync(candidate)) {
      return pathToFileURL(candidate).href;
    }
    console.warn(`[stress] BM_PKG_DIR does not contain dist/index.js: ${candidate}`);
  }
  try {
    const req = createRequire(import.meta.url);
    const pkgDir = path.dirname(req.resolve('beautiful-mermaid/package.json'));
    const candidate = path.join(pkgDir, 'dist', 'index.js');
    if (fs.existsSync(candidate)) {
      return pathToFileURL(candidate).href;
    }
  } catch {
    // beautiful-mermaid not installed locally.
  }
  return null;
}

const bmEntry = resolveBmEntry();

// ============================================================================
// Deterministic Diagram Generators
// ============================================================================

function genFlowchart(nNodes, { cycleEvery = 25, shortcutEvery = 7, cjk = false } = {}) {
  const lines = ['flowchart TD'];
  for (let i = 0; i < nNodes; i++) {
    const label = cjk ? `节点${i}_处理` : `Node_${i}`;
    const shape = i % 9 === 0 ? `{${label}?}` : i % 7 === 0 ? `([${label}])` : `[${label}]`;
    lines.push(`  N${i}${shape}`);
    if (i > 0) lines.push(`  N${i - 1} --> N${i}`);
    if (i >= shortcutEvery && i % shortcutEvery === 0) {
      lines.push(`  N${i - shortcutEvery} -->|fast| N${i}`);
    }
    if (cycleEvery > 0 && i >= cycleEvery && i % cycleEvery === 0) {
      lines.push(`  N${i} -.->|retry| N${i - 4}`);
    }
  }
  return lines.join('\n');
}

function genDenseLayered(layers, perLayer, fanout) {
  const lines = ['flowchart TD'];
  for (let l = 0; l < layers; l++) {
    for (let i = 0; i < perLayer; i++) {
      lines.push(`  L${l}_${i}[L${l}-${i}]`);
    }
  }
  for (let l = 0; l < layers - 1; l++) {
    for (let i = 0; i < perLayer; i++) {
      for (let f = 0; f < fanout; f++) {
        // Deliberately scrambled targets to torture crossing minimization.
        const target = (i * 3 + f * 2 + l) % perLayer;
        lines.push(`  L${l}_${i} --> L${l + 1}_${target}`);
      }
    }
  }
  return lines.join('\n');
}

function genNestedSubgraphs(depth) {
  const lines = ['flowchart TD'];
  for (let d = 0; d < depth; d++) {
    const dir = d % 2 === 0 ? 'LR' : 'TD';
    lines.push(`${'  '.repeat(d + 1)}subgraph SG${d}["层级 ${d} (${dir})"]`);
    lines.push(`${'  '.repeat(d + 2)}direction ${dir}`);
    lines.push(`${'  '.repeat(d + 2)}A${d}[入口${d}] --> B${d}[出口${d}]`);
  }
  for (let d = depth - 1; d >= 0; d--) {
    lines.push(`${'  '.repeat(d + 1)}end`);
  }
  for (let d = 0; d < depth - 1; d++) {
    lines.push(`  B${d} --> A${d + 1}`);
  }
  return lines.join('\n');
}

function genSiblingSubgraphs(count, nodesPerGroup) {
  const lines = ['flowchart LR'];
  for (let g = 0; g < count; g++) {
    const dir = g % 2 === 0 ? 'TD' : 'LR';
    lines.push(`  subgraph G${g}["模块_${g}"]`);
    lines.push(`    direction ${dir}`);
    for (let i = 0; i < nodesPerGroup; i++) {
      lines.push(`    G${g}_N${i}[服务${g}-${i}]`);
      if (i > 0) lines.push(`    G${g}_N${i - 1} --> G${g}_N${i}`);
    }
    lines.push('  end');
    if (g > 0) {
      lines.push(`  G${g - 1}_N${nodesPerGroup - 1} --> G${g}_N0`);
    }
  }
  return lines.join('\n');
}

function genSequence(actors, messages, { cjk = true } = {}) {
  const lines = ['sequenceDiagram', '  autonumber'];
  for (let i = 0; i < actors; i++) {
    const name = cjk ? `服务${i}` : `Svc${i}`;
    lines.push(i === 0 ? `  actor ${name}` : `  participant ${name}`);
  }
  for (let m = 0; m < messages; m++) {
    const a = m % actors;
    const b = (m + 1 + (m % 3)) % actors;
    const from = cjk ? `服务${a}` : `Svc${a}`;
    const to = cjk ? `服务${b}` : `Svc${b}`;
    const arrow = m % 4 === 0 ? '-->>' : m % 7 === 0 ? '-x' : '->>';
    if (m % 20 === 5 && m + 8 < messages) {
      lines.push(`  alt 命中缓存 #${m}`);
    } else if (m % 20 === 9 && m + 4 < messages) {
      lines.push(`  else 回源查询 #${m}`);
    } else if (m % 20 === 13 && m >= 13) {
      lines.push('  end');
    }
    lines.push(`  ${from}${arrow}${to}: ${cjk ? `请求负载_${m}` : `msg_${m}`}`);
    if (m % 15 === 0) {
      lines.push(`  Note over ${from},${to}: 检查点 ${m}`);
    }
  }
  // Close any open alt block cleanly
  const openCount = lines.filter((l) => /^\s*alt /.test(l)).length;
  const closeCount = lines.filter((l) => /^\s*end\s*$/.test(l)).length;
  for (let i = closeCount; i < openCount; i++) lines.push('  end');
  return lines.join('\n');
}

function genClassDiagram(nClasses) {
  const lines = ['classDiagram'];
  const rels = ['<|--', '*--', 'o--', '-->', '..>', '<|..'];
  for (let i = 0; i < nClasses; i++) {
    lines.push(`  class Class${i} {`);
    if (i % 5 === 0) lines.push('    <<interface>>');
    lines.push(`    +int id_${i}`);
    lines.push(`    -String name_${i}`);
    lines.push(`    +compute(x: int) Result`);
    lines.push(`    #validate() bool`);
    lines.push('  }');
  }
  for (let i = 1; i < nClasses; i++) {
    const parent = Math.floor((i - 1) / 2);
    const op = rels[i % rels.length];
    lines.push(`  Class${parent} ${op} Class${i} : rel_${i}`);
    if (i > 4 && i % 4 === 0) {
      lines.push(`  Class${i - 3} ..> Class${i} : uses`);
    }
  }
  return lines.join('\n');
}

function genErDiagram(nEntities) {
  const lines = ['erDiagram'];
  const cards = ['||--o{', '||--|{', '}o--o{', '|o..||'];
  for (let i = 0; i < nEntities; i++) {
    lines.push(`  ENTITY_${i} {`);
    lines.push(`    uuid id PK "主键_${i}"`);
    lines.push(`    uuid parent_id FK`);
    lines.push(`    string code UK`);
    lines.push(`    int version`);
    lines.push(`    timestamp created_at`);
    lines.push('  }');
  }
  for (let i = 1; i < nEntities; i++) {
    const p = Math.floor((i - 1) / 2);
    lines.push(`  ENTITY_${p} ${cards[i % cards.length]} ENTITY_${i} : link_${i}`);
  }
  return lines.join('\n');
}

function genForest(components) {
  const lines = ['flowchart LR'];
  for (let c = 0; c < components; c++) {
    lines.push(`  C${c}_A[组件${c}A] --> C${c}_B[组件${c}B] --> C${c}_C[组件${c}C]`);
  }
  return lines.join('\n');
}

function genXYChartLarge(nPoints) {
  const cats = Array.from({ length: nPoints }, (_, i) => `P${i + 1}`);
  const bar = Array.from({ length: nPoints }, (_, i) => Math.round(50 + 40 * Math.sin(i * 0.3)));
  const line = Array.from({ length: nPoints }, (_, i) => Math.round(55 + 35 * Math.cos(i * 0.25)));
  return [
    'xychart-beta',
    '  title "High-Density Latency & Throughput (100 Points)"',
    `  x-axis [${cats.join(', ')}]`,
    '  y-axis "Score" 0 --> 110',
    `  bar [${bar.join(', ')}]`,
    `  line [${line.join(', ')}]`,
  ].join('\n');
}

const TORTURE_MULTILINGUAL_XSS = `flowchart TD
  开始["开始<br/>Line 2<br/>第三行 🦀"] --> 检查{"条件判断: a < b && c > 0<br/>Проверка условий"}
  检查 -->|"满足 / Pass & 'ok'"| 处理["<b>粗体</b> & <i>斜体</i> <code>Vec<T></code><br/><script>alert(1)</script>"]
  检查 -->|"不满足 / 失敗"| 回退(["回退重试 · 日本語テスト · 한국어 테스트"])
  处理 --> 完成((("完成 / Done")))
  处理 --> 处理
  回退 -.-> 检查
  classDef ok fill:var(--diagram-success),color:var(--diagram-bg)
  class 开始,完成 ok`;

// ============================================================================
// Subprocess-Guarded Runner (Prevents hang/OOM from killing the harness)
// ============================================================================

const WORKER_FLAG = '--single-case-worker';

if (process.argv.includes(WORKER_FLAG)) {
  const payload = JSON.parse(fs.readFileSync(0, 'utf8'));
  const entry = payload.engine === 'merloom' ? merloomEntry : bmEntry;
  if (!entry) {
    throw new Error('beautiful-mermaid baseline is unavailable');
  }
  const mod = await import(entry);
  const fn = payload.mode === 'ascii' ? mod.renderMermaidASCII : mod.renderMermaidSVG;
  const opts = payload.options || {};

  // Warm up 1 run if requested
  if (payload.warmup) {
    fn(payload.source, opts);
  }
  const times = [];
  let output = '';
  for (let i = 0; i < payload.iters; i++) {
    const t0 = performance.now();
    output = fn(payload.source, opts);
    times.push(performance.now() - t0);
  }
  times.sort((a, b) => a - b);
  const avg = times.reduce((a, b) => a + b, 0) / times.length;
  const p95 = times[Math.min(times.length - 1, Math.floor(times.length * 0.95))];
  const hasNan = /\bNaN\b|\bInfinity\b/.test(output);
  const hasRawScript = /<script[\s>]/i.test(output);
  const bytes = Buffer.byteLength(output, 'utf8');
  process.stdout.write(JSON.stringify({ ok: true, avg, p95, bytes, hasNan, hasRawScript }));
  process.exit(0);
}

function runIsolated(engine, source, { mode = 'svg', options = {}, iters = 3, warmup = true, timeoutMs = 15000 } = {}) {
  try {
    const stdout = execFileSync(process.execPath, [__filename, WORKER_FLAG], {
      input: JSON.stringify({ engine, source, mode, options, iters, warmup }),
      encoding: 'utf8',
      timeout: timeoutMs,
      maxBuffer: 16 * 1024 * 1024,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    return JSON.parse(stdout);
  } catch (err) {
    if (err.killed || err.signal === 'SIGTERM' || err.code === 'ETIMEDOUT') {
      return { ok: false, error: `TIMEOUT (>${timeoutMs}ms)` };
    }
    const msg = (err.stderr || err.message || 'error').toString().trim().split('\n').slice(-2).join(' | ');
    return { ok: false, error: msg.slice(0, 120) };
  }
}

const fmtMs = (r) => (r.ok ? `${r.avg.toFixed(2)} ms` : `FAIL: ${r.error}`);
const fmtSpeedup = (rs, bm) => {
  if (!rs.ok && !bm.ok) return 'both fail';
  if (rs.ok && !bm.ok) return '**merloom survives**';
  if (!rs.ok && bm.ok) return 'BM survives';
  return `**${(bm.avg / rs.avg).toFixed(2)}x**`;
};

console.log(`# Merloom${bmEntry ? ' vs beautiful-mermaid' : ''} Comprehensive Stress Test\n`);
console.log(`- Runtime: Node.js ${process.version} (${process.platform}/${process.arch})`);
console.log('- Timeout guard per isolated case: 15,000 ms');
if (!bmEntry) {
  console.log('- Baseline: beautiful-mermaid not found (set BM_PKG_DIR to enable head-to-head comparison)');
}
console.log('');

const sections = [
  {
    title: '1. Scale Sweep — Flowchart (DAG + Shortcuts + Cycles)',
    cases: [
      { name: 'Flowchart 25 nodes', src: genFlowchart(25), iters: 10 },
      { name: 'Flowchart 50 nodes', src: genFlowchart(50), iters: 8 },
      { name: 'Flowchart 100 nodes', src: genFlowchart(100), iters: 5 },
      { name: 'Flowchart 200 nodes (CJK)', src: genFlowchart(200, { cjk: true }), iters: 3 },
      { name: 'Flowchart 500 nodes', src: genFlowchart(500), iters: 2 },
      { name: 'Flowchart 1,000 nodes', src: genFlowchart(1000), iters: 1, warmup: false },
    ],
  },
  {
    title: '2. High-Density / High-Crossing Stress',
    cases: [
      { name: 'Dense 6×5 (30 nodes, 75 crossed edges)', src: genDenseLayered(6, 5, 3), iters: 8 },
      { name: 'Dense 8×8 (64 nodes, 224 crossed edges)', src: genDenseLayered(8, 8, 4), iters: 3 },
      { name: 'Dense 10×10 (100 nodes, 360 crossed edges)', src: genDenseLayered(10, 10, 4), iters: 2 },
    ],
  },
  {
    title: '3. Subgraph Nesting & Mixed Directions',
    cases: [
      { name: '5-level nested subgraphs (LR/TD alternating)', src: genNestedSubgraphs(5), iters: 8 },
      { name: '8-level nested subgraphs (LR/TD alternating)', src: genNestedSubgraphs(8), iters: 5 },
      { name: '8 sibling subgraphs × 6 nodes (48 nodes)', src: genSiblingSubgraphs(8, 6), iters: 5 },
    ],
  },
  {
    title: '4. Large CJK Sequence Diagrams (Blocks + Notes + Autonumber)',
    cases: [
      { name: 'Sequence 10 CJK actors × 50 msgs', src: genSequence(10, 50), iters: 8 },
      { name: 'Sequence 25 CJK actors × 120 msgs', src: genSequence(25, 120), iters: 5 },
      { name: 'Sequence 40 CJK actors × 200 msgs', src: genSequence(40, 200), iters: 3 },
    ],
  },
  {
    title: '5. Large Class & ER Schemas',
    cases: [
      { name: 'Class Diagram 20 classes (UML)', src: genClassDiagram(20), iters: 5 },
      { name: 'Class Diagram 40 classes (UML)', src: genClassDiagram(40), iters: 3 },
      { name: 'ER Diagram 15 entities (75 attrs)', src: genErDiagram(15), iters: 5 },
      { name: 'ER Diagram 30 entities (150 attrs)', src: genErDiagram(30), iters: 3 },
    ],
  },
  {
    title: '6. Edge-Case Torture (Multilingual/XSS/Forest/XYChart)',
    cases: [
      { name: 'CJK+RU+JA+KO+Emoji+XSS+SelfLoop+Multiline', src: TORTURE_MULTILINGUAL_XSS, iters: 10 },
      { name: 'Disconnected Forest (30 components = 90 nodes)', src: genForest(30), iters: 5 },
      { name: 'XYChart 100 data points (Bar + Line)', src: genXYChartLarge(100), iters: 8 },
    ],
  },
  {
    title: '7. Heavy ASCII / Unicode Terminal Stress',
    cases: [
      { name: 'ASCII CJK Flowchart 30 nodes (Unicode)', src: genFlowchart(30, { cjk: true, cycleEvery: 10 }), mode: 'ascii', iters: 8 },
      { name: 'ASCII CJK Flowchart 60 nodes (Pure ASCII)', src: genFlowchart(60, { cjk: true, cycleEvery: 15 }), mode: 'ascii', options: { useAscii: true }, iters: 5 },
      { name: 'ASCII CJK Sequence 12 actors × 40 msgs', src: genSequence(12, 40), mode: 'ascii', iters: 8 },
      { name: 'ASCII ER 12 entities', src: genErDiagram(12), mode: 'ascii', iters: 8 },
    ],
  },
];

const anomalies = [];

for (const sec of sections) {
  console.log(`## ${sec.title}\n`);
  if (bmEntry) {
    console.log('| Scenario | merloom | beautiful-mermaid | Speedup | merloom SVG/Out | Validity |');
    console.log('| --- | ---: | ---: | ---: | ---: | --- |');
  } else {
    console.log('| Scenario | merloom | merloom SVG/Out | Validity |');
    console.log('| --- | ---: | ---: | --- |');
  }
  for (const c of sec.cases) {
    const rs = runIsolated('merloom', c.src, { mode: c.mode || 'svg', options: c.options, iters: c.iters, warmup: c.warmup ?? true });
    const bm = bmEntry
      ? runIsolated('bm', c.src, { mode: c.mode || 'svg', options: c.options, iters: c.iters, warmup: c.warmup ?? true })
      : null;
    const validity = !rs.ok
      ? '❌ merloom FAIL'
      : rs.hasNan
        ? '❌ NaN/Inf'
        : rs.hasRawScript
          ? '❌ XSS leak'
          : bm && bm.ok && bm.hasRawScript
            ? '✅ clean (BM XSS!)'
            : bm && bm.ok && bm.hasNan
              ? '✅ clean (BM NaN!)'
              : '✅ clean';
    if (!rs.ok || rs.hasNan || rs.hasRawScript) {
      anomalies.push({ scenario: c.name, rs, bm });
    }
    const sizeStr = rs.ok ? `${(rs.bytes / 1024).toFixed(1)} KB` : '—';
    if (bm) {
      console.log(`| ${c.name} | ${fmtMs(rs)} | ${fmtMs(bm)} | ${fmtSpeedup(rs, bm)} | ${sizeStr} | ${validity} |`);
    } else {
      console.log(`| ${c.name} | ${fmtMs(rs)} | ${sizeStr} | ${validity} |`);
    }
  }
  console.log('');
}

// ============================================================================
// 8. Sustained Throughput & Memory Leak Audit (2,000 Consecutive Renders)
// ============================================================================

console.log('## 8. Sustained Throughput & Memory Stability (2,000 Mixed Renders)\n');

const merloom = await import(merloomEntry);
const bm = bmEntry ? await import(bmEntry) : null;

const mixedDeck = [
  genFlowchart(15, { cjk: true }),
  TORTURE_MULTILINGUAL_XSS,
  genSequence(6, 14),
  genClassDiagram(8),
  genErDiagram(6),
  genXYChartLarge(12),
];

function runSustained(label, renderSvg, renderAscii, total = 2000) {
  // Warm up
  for (const d of mixedDeck) renderSvg(d);
  renderAscii(mixedDeck[0]);

  const memStart = process.memoryUsage();
  const times = [];
  const tAll0 = performance.now();
  for (let i = 0; i < total; i++) {
    const src = mixedDeck[i % mixedDeck.length];
    const t0 = performance.now();
    if (i % 7 === 0) {
      renderAscii(src);
    } else {
      renderSvg(src);
    }
    times.push(performance.now() - t0);
  }
  const totalMs = performance.now() - tAll0;
  const memEnd = process.memoryUsage();
  times.sort((a, b) => a - b);
  return {
    label,
    totalMs,
    opsPerSec: (total / (totalMs / 1000)).toFixed(0),
    p50: times[Math.floor(times.length * 0.5)],
    p95: times[Math.floor(times.length * 0.95)],
    p99: times[Math.floor(times.length * 0.99)],
    rssDeltaMB: ((memEnd.rss - memStart.rss) / 1024 / 1024).toFixed(1),
    heapDeltaMB: ((memEnd.heapUsed - memStart.heapUsed) / 1024 / 1024).toFixed(1),
  };
}

const sRs = runSustained('merloom (WASM)', merloom.renderMermaidSVG, merloom.renderMermaidASCII, 2000);
const sBm = bm
  ? runSustained('beautiful-mermaid (JS + ELK)', bm.renderMermaidSVG, bm.renderMermaidASCII, 2000)
  : null;

console.log('| Engine | 2,000 Renders Total | Throughput | p50 | p95 | p99 | RSS Δ | Heap Δ |');
console.log('| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |');
for (const r of sBm ? [sRs, sBm] : [sRs]) {
  console.log(
    `| **${r.label}** | ${r.totalMs.toFixed(0)} ms | **${r.opsPerSec} diag/s** | ${r.p50.toFixed(2)} ms | ${r.p95.toFixed(2)} ms | ${r.p99.toFixed(2)} ms | ${r.rssDeltaMB} MB | ${r.heapDeltaMB} MB |`,
  );
}
if (sBm) {
  console.log(`\nSustained Throughput Speedup: **${(sBm.totalMs / sRs.totalMs).toFixed(2)}x faster**\n`);
} else {
  console.log('');
}

if (anomalies.length > 0) {
  console.log('## Anomalies Detected in merloom\n');
  for (const a of anomalies) {
    console.log(`- **${a.scenario}**: ${JSON.stringify(a.rs)}`);
  }
  process.exitCode = 1;
} else {
  console.log('✅ Zero anomalies, zero NaN/Infinity, zero XSS leaks across all stress cases.');
}
