import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  DEFAULTS,
  MerloomError,
  MermaidError,
  THEMES,
  fromShikiTheme,
  getBuiltinThemes,
  initWasm,
  layoutMermaid,
  parseMermaid,
  renderMermaid,
  renderMermaidASCII,
  renderMermaidAscii,
  renderMermaidSVG,
  renderMermaidSVGAsync,
  renderMermaidSVGDetailed,
  renderMermaidSync,
} from '../dist/index.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const BLOG_POST_DIR = process.env.MERLOOM_BLOG_DIR || '';

// ============================================================================
// Helpers
// ============================================================================

function extractMermaidBlocks(markdown) {
  const blocks = [];
  const re = /```mermaid\r?\n([\s\S]*?)```/g;
  let match;
  while ((match = re.exec(markdown)) !== null) {
    blocks.push(match[1].trim());
  }
  return blocks;
}

function isZeroWidthCodePoint(u) {
  return (
    (u >= 0x0300 && u <= 0x036f) ||
    (u >= 0x1ab0 && u <= 0x1aff) ||
    (u >= 0x1dc0 && u <= 0x1dff) ||
    (u >= 0x200b && u <= 0x200f) ||
    (u >= 0x20d0 && u <= 0x20ff) ||
    (u >= 0xfe00 && u <= 0xfe0f) ||
    (u >= 0xfe20 && u <= 0xfe2f)
  );
}

function isFullwidthCodePoint(u) {
  return (
    (u >= 0x1100 && u <= 0x115f) ||
    u === 0x2329 ||
    u === 0x232a ||
    (u >= 0x2e80 && u <= 0x2eff) ||
    (u >= 0x2f00 && u <= 0x2fdf) ||
    (u >= 0x2ff0 && u <= 0x2fff) ||
    (u >= 0x3000 && u <= 0x303f) ||
    (u >= 0x3040 && u <= 0x309f) ||
    (u >= 0x30a0 && u <= 0x30ff) ||
    (u >= 0x3100 && u <= 0x312f) ||
    (u >= 0x3130 && u <= 0x318f) ||
    (u >= 0x3190 && u <= 0x31ff) ||
    (u >= 0x3200 && u <= 0x33ff) ||
    (u >= 0x3400 && u <= 0x4dbf) ||
    (u >= 0x4e00 && u <= 0x9fff) ||
    (u >= 0xa000 && u <= 0xa4cf) ||
    (u >= 0xac00 && u <= 0xd7af) ||
    (u >= 0xf900 && u <= 0xfaff) ||
    (u >= 0xfe10 && u <= 0xfe19) ||
    (u >= 0xfe30 && u <= 0xfe6f) ||
    (u >= 0xff00 && u <= 0xff60) ||
    (u >= 0xffe0 && u <= 0xffe6) ||
    (u >= 0x2600 && u <= 0x27bf) ||
    (u >= 0x1f000 && u <= 0x1faff) ||
    (u >= 0x20000 && u <= 0x3fffd)
  );
}

function charDisplayWidth(ch) {
  const u = ch.codePointAt(0);
  if (u === undefined || u < 0x20 || (u >= 0x7f && u <= 0x9f) || isZeroWidthCodePoint(u)) {
    return 0;
  }
  return isFullwidthCodePoint(u) ? 2 : 1;
}

function strDisplayWidth(str) {
  let w = 0;
  for (const ch of str) w += charDisplayWidth(ch);
  return w;
}

/**
 * Convert a line into an array of { col, ch } tokens using visual terminal columns.
 */
function lineToVisualColumns(line) {
  const cells = new Map();
  let col = 0;
  for (const ch of line) {
    const w = charDisplayWidth(ch);
    cells.set(col, ch);
    col += w;
  }
  return { cells, width: col };
}

/**
 * Assert that every rendered box (Unicode ┌─┐...└─┘ or ASCII +-+...+-+) has aligned
 * vertical walls and matching bottom border at the exact same visual columns.
 */
function assertAlignedBoxes(rendered, { useAscii = false, label = 'diagram' } = {}) {
  const lines = rendered.split(/\r?\n/);
  const rows = lines.map(lineToVisualColumns);
  const topLeftChars = useAscii ? new Set(['+', '.']) : new Set(['┌', '╭']);
  const matchingTopRight = new Map([
    ['+', '+'],
    ['.', '.'],
    ['┌', '┐'],
    ['╭', '╮'],
  ]);
  const matchingBotLeft = new Map([
    ['+', '+'],
    ['.', "'"],
    ['┌', '└'],
    ['╭', '╰'],
  ]);
  const matchingBotRight = new Map([
    ['+', '+'],
    ['.', "'"],
    ['┌', '┘'],
    ['╭', '╯'],
  ]);
  const horiz = useAscii ? '-' : '─';
  const vertChars = useAscii
    ? new Set(['|', '+', '.', "'"])
    : new Set(['│', '├', '┤', '┼', '┌', '┐', '└', '┘', '╭', '╮', '╰', '╯', '┬', '┴', '║', '╟', '╢']);
  const topHorizChars = useAscii ? new Set(['-']) : new Set(['─', '┬', '┴', '┼']);

  let boxesChecked = 0;

  for (let r = 0; r < rows.length; r++) {
    const { cells, width } = rows[r];
    for (let c = 0; c < width; c++) {
      const tl = cells.get(c);
      if (!topLeftChars.has(tl)) continue;
      const topRight = matchingTopRight.get(tl);
      const botLeft = matchingBotLeft.get(tl);
      const botRight = matchingBotRight.get(tl);
      // Scan right along top border (handle interior '+' T-junctions in ASCII mode)
      let end = c + 1;
      let horizCount = 0;
      while (end < width) {
        const ch = cells.get(end);
        if (topHorizChars.has(ch)) {
          if (ch === horiz) horizCount++;
          end++;
        } else if (useAscii && ch === '+' && cells.get(end + 1) === '-') {
          end++;
        } else {
          break;
        }
      }
      if (horizCount < 2 || cells.get(end) !== topRight) continue;

      // Verify this is an actual box top (vertical walls directly below BOTH corners, not an edge Z-bend)
      if (
        r + 1 >= rows.length ||
        !vertChars.has(rows[r + 1].cells.get(c)) ||
        !vertChars.has(rows[r + 1].cells.get(end))
      ) {
        continue;
      }

      // Walk down until matching bottom border
      let closed = false;
      for (let rr = r + 1; rr < rows.length; rr++) {
        const leftCh = rows[rr].cells.get(c);
        const rightCh = rows[rr].cells.get(end);
        assert.ok(
          vertChars.has(leftCh),
          `${label}: box at row ${r} col ${c}..${end} lost left border at row ${rr} (got ${JSON.stringify(leftCh)})\n${rendered}`,
        );
        assert.ok(
          vertChars.has(rightCh),
          `${label}: box at row ${r} col ${c}..${end} misaligned right border at row ${rr} (expected col ${end}, got ${JSON.stringify(rightCh)}; row="${lines[rr]}")\n${rendered}`,
        );
        const nextCell = rows[rr].cells.get(c + 1);
        if (
          leftCh === botLeft &&
          rightCh === botRight &&
          (nextCell === horiz || (useAscii && nextCell === '+'))
        ) {
          closed = true;
          break;
        }
      }
      assert.ok(closed, `${label}: box starting at row ${r} col ${c}..${end} was not properly closed\n${rendered}`);
      boxesChecked++;
      c = end;
    }
  }

  assert.ok(boxesChecked > 0, `${label}: expected at least 1 aligned box in ASCII/Unicode output\n${rendered}`);
}

function assertValidSvg(svg, context = 'svg') {
  assert.equal(typeof svg, 'string', `${context}: SVG must be a string`);
  assert.ok(svg.startsWith('<svg '), `${context}: SVG must start with <svg `);
  assert.ok(svg.endsWith('</svg>'), `${context}: SVG must end with </svg>`);
  const vb = svg.match(/viewBox="0 0 ([0-9.]+) ([0-9.]+)"/);
  assert.ok(vb, `${context}: SVG must include viewBox="0 0 W H"`);
  assert.ok(Number(vb[1]) > 0, `${context}: viewBox width must be > 0`);
  assert.ok(Number(vb[2]) > 0, `${context}: viewBox height must be > 0`);
}

function extractMarkerIds(svg) {
  return [...svg.matchAll(/<marker\b[^>]*\bid="([^"]+)"/g)].map((m) => m[1]);
}

function extractScopeClass(svg) {
  const m = svg.match(/class="[^"]*\b(mmd-[0-9a-f]{8}|[A-Za-z0-9_-]+)\b[^"]*"/);
  const mmd = svg.match(/\bmmd-[0-9a-f]{8}\b/);
  return mmd ? mmd[0] : m?.[1];
}

// ============================================================================
// 1. API Parity, Themes, Defaults, Shiki Theme, WASM Init
// ============================================================================

test('API exports, aliases, DEFAULTS, THEMES, and WASM theme parity', async () => {
  assert.deepEqual(DEFAULTS, { bg: '#FFFFFF', fg: '#27272A' });
  assert.equal(renderMermaidSync, renderMermaidSVG);
  assert.equal(renderMermaid, renderMermaidSVGAsync);
  assert.equal(renderMermaidAscii, renderMermaidASCII);

  const expectedThemes = [
    'zinc-light',
    'zinc-dark',
    'tokyo-night',
    'tokyo-night-storm',
    'tokyo-night-light',
    'catppuccin-mocha',
    'catppuccin-latte',
    'nord',
    'nord-light',
    'dracula',
    'github-light',
    'github-dark',
    'solarized-light',
    'solarized-dark',
    'one-dark',
    'everforest-light',
    'everforest-dark',
  ];
  for (const name of expectedThemes) {
    assert.ok(THEMES[name], `Missing built-in theme: ${name}`);
    assert.ok(THEMES[name].bg, `Theme ${name} missing bg`);
    assert.ok(THEMES[name].fg, `Theme ${name} missing fg`);
  }

  const wasmThemes = getBuiltinThemes();
  assert.deepEqual(Object.keys(wasmThemes).sort(), Object.keys(THEMES).sort());
  for (const name of expectedThemes) {
    assert.deepEqual(wasmThemes[name], THEMES[name], `JS/WASM mismatch on theme ${name}`);
  }

  // Verify initWasm accepts Uint8Array / ArrayBuffer cleanly
  const wasmBytes = fs.readFileSync(path.resolve(__dirname, '../wasm/merloom_wasm.wasm'));
  await initWasm(new Uint8Array(wasmBytes));
  await initWasm(wasmBytes.buffer.slice(wasmBytes.byteOffset, wasmBytes.byteOffset + wasmBytes.byteLength));
});

test('fromShikiTheme extracts VS Code / Shiki theme colors accurately', () => {
  const darkColors = fromShikiTheme({
    type: 'dark',
    colors: {
      'editor.background': '#272e33',
      'editor.foreground': '#dfd5be',
      'editorLineNumber.foreground': '#7a8478',
      focusBorder: '#a7c080',
      'editor.selectionBackground': '#2e383c',
      'editorWidget.border': '#526067',
    },
    tokenColors: [
      { scope: ['comment', 'punctuation.definition.comment'], settings: { foreground: '#859289' } },
      { scope: 'keyword', settings: { foreground: '#e67e80' } },
    ],
  });
  assert.deepEqual(darkColors, {
    bg: '#272e33',
    fg: '#dfd5be',
    line: '#7a8478',
    accent: '#a7c080',
    muted: '#859289',
    surface: '#2e383c',
    border: '#526067',
  });

  const fallbackLight = fromShikiTheme({ type: 'light' });
  assert.equal(fallbackLight.bg, '#ffffff');
  assert.equal(fallbackLight.fg, '#333333');

  const fallbackDark = fromShikiTheme({ type: 'dark' });
  assert.equal(fallbackDark.bg, '#1e1e1e');
  assert.equal(fallbackDark.fg, '#d4d4d4');
});

// ============================================================================
// 2. All 7 Diagram Types (SVG + Detailed + Parse AST)
// ============================================================================

test('Flowchart: all 12 flowchart shapes, subgraphs, classDef var(--...), cycles, edge styles', async () => {
  const source = `
flowchart TD
    subgraph Core["Core Pipeline"]
      direction LR
      N1[Rectangle] --> N2(Rounded)
      N2 -.->|dotted| N3{Diamond}
      N3 ==>|thick| N4([Stadium])
      N4 <--> N5((Circle))
    end
    subgraph Storage["Storage & IO"]
      N6[[Subroutine]] --> N7(((DoubleCircle)))
      N7 --> N8{{Hexagon}}
      N8 --> N9[(Cylinder)]
      N9 --> N10>Asymmetric]
      N10 --> N11[/Trapezoid\\]
      N11 --> N12[\\TrapezoidAlt/]
    end
    N5 --> N6
    N12 -->|retry cycle| N1

    classDef ok fill:var(--diagram-success),color:var(--diagram-bg)
    classDef accent fill:var(--diagram-info),stroke:var(--diagram-accent)
    class N1,N4 ok
    class N3,N9 accent
    style N12 stroke-width:2px
    linkStyle 0 stroke:#a7c080
`;

  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'flowchart');
  assert.equal(Object.keys(ast.nodes).length, 12);
  assert.equal(ast.subgraphs.length, 2);

  const detailed = renderMermaidSVGDetailed(source, THEMES['everforest-dark']);
  assertValidSvg(detailed.svg, 'flowchart-12-shapes');
  assert.equal(detailed.diagramType, 'flowchart');
  assert.ok(detailed.width > 100);
  assert.ok(detailed.height > 100);
  assert.ok(Array.isArray(detailed.warnings));
  assert.ok(detailed.svg.includes('var(--diagram-success)'));
  assert.ok(detailed.svg.includes('Core Pipeline'));
  assert.ok(detailed.svg.includes('TrapezoidAlt'));

  const asyncSvg = await renderMermaidSVGAsync(source, THEMES['everforest-dark']);
  assert.equal(asyncSvg, detailed.svg);
});

test('State diagram (stateDiagram-v2): state-start, state-end, composite, cycle, CJK', () => {
  const source = `
stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 开始任务
    state 处理中 {
      [*] --> 解析
      解析 --> 布局
      布局 --> 渲染
      渲染 --> [*]
    }
    处理中 --> 完成: 成功
    处理中 --> 失败: 异常
    失败 --> 空闲: 重试
    完成 --> [*]
`;
  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'flowchart');
  assert.equal(ast.isStateDiagram, true);

  const detailed = renderMermaidSVGDetailed(source, { theme: 'everforest-light' });
  assertValidSvg(detailed.svg, 'stateDiagram-v2');
  assert.equal(detailed.diagramType, 'state');
  assert.ok(detailed.svg.includes('空闲'));
  assert.ok(detailed.svg.includes('重试'));
});

test('Sequence diagram: actors, activations, blocks (loop/alt/opt), notes, autonumber', () => {
  const source = `
sequenceDiagram
    autonumber
    actor 用户 as User
    participant API as Gateway
    participant DB as Database
    Note over 用户,API: 鉴权请求流程
    用户->>+API: POST /login
    alt 缓存命中
      API-->>用户: 200 OK (Cached)
    else 缓存未命中
      loop 重试最多3次
        API->>+DB: SELECT user
        DB-->>-API: Row
      end
      Note right of DB: 记录审计日志
      API-->>-用户: 200 OK
    end
    opt 失败回滚
      API-xDB: Abort
    end
`;
  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'sequence');
  assert.equal(ast.actors.length, 3);
  assert.ok(ast.blocks.length >= 2);
  assert.ok(ast.notes.length >= 2);
  assert.equal(ast.autonumber, true);

  const detailed = renderMermaidSVGDetailed(source, THEMES['tokyo-night']);
  assertValidSvg(detailed.svg, 'sequenceDiagram');
  assert.equal(detailed.diagramType, 'sequence');
  assert.ok(detailed.svg.includes('Gateway'));
  assert.ok(detailed.svg.includes('POST /login'));
});

test('Class diagram: colon syntax, block syntax, all 6 UML relationships', () => {
  const source = `
classDiagram
    class Renderable {
      <<interface>>
      +render() String
    }
    Animal <|-- Duck : extends
    Animal <|-- Fish
    Pond *-- Duck : contains
    Flock o-- Duck : groups
    Duck --> Water : swimsIn
    Duck ..> Food : eats
    Duck ..|> Renderable : implements
    Animal: +int age
    Animal: +String gender
    Animal: +isMammal() bool
    Duck: +String beakColor
    Duck: +swim()
    Fish: -int size
    Fish: #canEat()
`;
  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'class');
  assert.ok(ast.classes.length >= 6);
  assert.equal(ast.relationships.length, 7);

  const detailed = renderMermaidSVGDetailed(source, THEMES['nord']);
  assertValidSvg(detailed.svg, 'classDiagram');
  assert.equal(detailed.diagramType, 'class');
  assert.ok(detailed.svg.includes('Renderable'));
  assert.ok(detailed.svg.includes('isMammal'));
});

test('ER diagram: crow-foot cardinalities, PK/FK/UK attributes, identifying vs non-identifying', () => {
  const source = `
erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE_ITEM : contains
    PRODUCT |o--o{ LINE_ITEM : referenced_by
    CUSTOMER }o..|| ADDRESS : lives_at
    CUSTOMER {
      uuid id PK "Primary identifier"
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
      int quantity
    }
`;
  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'er');
  assert.equal(ast.entities.length, 5);
  assert.equal(ast.relationships.length, 4);

  const detailed = renderMermaidSVGDetailed(source, THEMES['github-dark']);
  assertValidSvg(detailed.svg, 'erDiagram');
  assert.equal(detailed.diagramType, 'er');
  assert.ok(detailed.svg.includes('CUSTOMER'));
  assert.ok(detailed.svg.includes('PK'));
  assert.ok(detailed.svg.includes('FK'));
  assert.ok(detailed.svg.includes('UK'));
});

test('XYChart: vertical & horizontal, bar + line, interactive mode', () => {
  const vertical = `
xychart-beta
    title "Monthly Latency (ms)"
    x-axis [Jan, Feb, Mar, Apr, May, Jun]
    y-axis "Milliseconds" 0 --> 100
    bar [65, 52, 41, 28, 19, 12]
    line [70, 58, 45, 32, 22, 15]
`;
  const horizontal = `
xychart-beta horizontal
    title "Throughput by Engine"
    x-axis [Rust, Go, Node, Python]
    y-axis 0 --> 1200
    bar [1150, 780, 320, 140]
`;

  const astV = parseMermaid(vertical);
  assert.equal(astV.diagramType, 'xychart');
  assert.equal(astV.horizontal, false);
  assert.equal(astV.series.length, 2);

  const outV = renderMermaidSVGDetailed(vertical, {
    ...THEMES['everforest-dark'],
    interactive: true,
  });
  assertValidSvg(outV.svg, 'xychart-vertical');
  assert.equal(outV.diagramType, 'xychart');
  assert.ok(outV.svg.includes('Monthly Latency'));

  const outH = renderMermaidSVGDetailed(horizontal, THEMES['zinc-light']);
  assertValidSvg(outH.svg, 'xychart-horizontal');
  assert.equal(outH.diagramType, 'xychart');
  assert.ok(outH.svg.includes('Throughput by Engine'));
});

test('Pie chart (upgrade): pie showData with CJK & Latin slices', () => {
  const source = `
pie showData
    title 站点流量来源
    "Organic Search" : 48.5
    "Direct 访问" : 27.3
    "GitHub 推荐" : 16.2
    "RSS 订阅" : 8.0
`;
  const ast = parseMermaid(source);
  assert.equal(ast.diagramType, 'pie');
  assert.equal(ast.showData, true);
  assert.equal(ast.slices.length, 4);

  const detailed = renderMermaidSVGDetailed(source, THEMES['everforest-light']);
  assertValidSvg(detailed.svg, 'pie-chart');
  assert.equal(detailed.diagramType, 'pie');
  assert.ok(detailed.svg.includes('站点流量来源'));
  assert.ok(detailed.svg.includes('Organic Search'));
});

// ============================================================================
// 3. ALL Real Blog Diagrams (zh, en, ja, ru) in Scoped & External Modes
// ============================================================================

test('All real blog Mermaid blocks (zh, en, ja, ru) render in Scoped and External modes', (t) => {
  if (!BLOG_POST_DIR || !fs.existsSync(BLOG_POST_DIR)) {
    t.skip('Set MERLOOM_BLOG_DIR to run real blog diagram verification');
    return;
  }

  const locales = ['zh', 'en', 'ja', 'ru'];
  let totalBlocks = 0;

  for (const locale of locales) {
    const filePath = path.join(BLOG_POST_DIR, `${locale}.md`);
    const md = fs.readFileSync(filePath, 'utf8');
    const blocks = extractMermaidBlocks(md);
    assert.ok(blocks.length >= 5, `Expected >=5 Mermaid blocks in ${locale}.md, found ${blocks.length}`);

    for (let i = 0; i < blocks.length; i++) {
      const code = blocks[i];
      totalBlocks++;

      const blogOptsBase = {
        bg: 'var(--diagram-bg)',
        fg: 'var(--diagram-fg)',
        transparent: true,
      };

      // Scoped mode (default)
      const scoped = renderMermaidSVGDetailed(code, {
        ...blogOptsBase,
        styleMode: 'scoped',
      });
      assertValidSvg(scoped.svg, `${locale}#${i + 1}[scoped]`);
      assert.ok(scoped.svg.includes('--bg:var(--diagram-bg)'), `${locale}#${i + 1}: missing --bg var`);
      assert.ok(scoped.svg.includes('--fg:var(--diagram-fg)'), `${locale}#${i + 1}: missing --fg var`);
      assert.ok(!scoped.svg.includes('background:var(--bg)'), `${locale}#${i + 1}: transparent must omit background`);
      assert.ok(scoped.svg.includes('<style>'), `${locale}#${i + 1}: scoped mode must include <style>`);
      assert.ok(!/^\s*svg\s*\{/m.test(scoped.svg), `${locale}#${i + 1}: bare svg { CSS leak detected!`);
      assert.ok(!scoped.svg.includes('fonts.googleapis.com'), `${locale}#${i + 1}: unexpected Google Fonts @import`);

      // External mode (zero <style> block — zero sanitizer workarounds needed)
      const external = renderMermaidSVG(code, {
        ...blogOptsBase,
        styleMode: 'external',
      });
      assertValidSvg(external, `${locale}#${i + 1}[external]`);
      assert.ok(!external.includes('<style'), `${locale}#${i + 1}: external mode must omit <style>`);

      // Semantic classDef block preserves CSS vars
      if (code.includes('--diagram-success')) {
        assert.ok(scoped.svg.includes('var(--diagram-success)'), `${locale}#${i + 1}: missing --diagram-success`);
        assert.ok(scoped.svg.includes('var(--diagram-danger)'), `${locale}#${i + 1}: missing --diagram-danger`);
        assert.ok(scoped.svg.includes('var(--diagram-warning)'), `${locale}#${i + 1}: missing --diagram-warning`);
        assert.ok(scoped.svg.includes('var(--diagram-info)'), `${locale}#${i + 1}: missing --diagram-info`);
      }
    }
  }

  assert.equal(totalBlocks, 20, 'Expected 20 total blog diagrams across zh/en/ja/ru');
});

// ============================================================================
// 4. Zero Global CSS Leak, Unique Marker IDs, Accessibility & Font Opt-in
// ============================================================================

test('Zero global CSS leak, unique marker IDs across multiple SVGs, opt-in font imports, a11y', () => {
  const svg1 = renderMermaidSVG('graph TD\n  A[Alpha] --> B[Beta]');
  const svg2 = renderMermaidSVG('graph LR\n  X[Gamma] --> Y[Delta]');

  for (const [idx, svg] of [svg1, svg2].entries()) {
    assert.ok(!/(?:^|\n)\s*svg\s*\{/.test(svg), `svg${idx + 1}: bare svg { rule found`);
    assert.ok(!/(?:^|\n)\s*text\s*\{/.test(svg), `svg${idx + 1}: bare text { rule found`);
    assert.ok(!svg.includes('fonts.googleapis.com'), `svg${idx + 1}: Google Fonts leaked by default`);
  }

  const scope1 = extractScopeClass(svg1);
  const scope2 = extractScopeClass(svg2);
  assert.ok(scope1 && scope2, 'Both SVGs must have scoped mmd-* classes');
  assert.notEqual(scope1, scope2, 'Distinct diagrams must get distinct scope classes');

  const markers1 = new Set(extractMarkerIds(svg1));
  const markers2 = new Set(extractMarkerIds(svg2));
  assert.ok(markers1.size > 0 && markers2.size > 0, 'Flowchart SVGs should declare marker IDs');
  for (const id of markers1) {
    assert.ok(!markers2.has(id), `Marker ID collision between two SVGs on same page: ${id}`);
  }

  // Opt-in Google Fonts @import + ariaLabel + idPrefix
  const custom = renderMermaidSVG('graph TD\n  A --> B', {
    embedFontImports: true,
    ariaLabel: 'Release Pipeline & Checks',
    idPrefix: 'release-pipe',
  });
  assert.ok(custom.includes('fonts.googleapis.com'), 'embedFontImports: true should include Google Fonts');
  assert.ok(custom.includes('role="img"'), 'ariaLabel should add role="img"');
  assert.ok(custom.includes('aria-label="Release Pipeline &amp; Checks"'), 'ariaLabel should XML-escape');
  assert.ok(custom.includes('.release-pipe'), 'idPrefix should scope CSS rules');
});

// ============================================================================
// 5. CJK / JA / RU / EN Unicode & ASCII Box Alignment
// ============================================================================

test('CJK / JA / RU / EN Unicode & ASCII box alignment has exact visual column widths', () => {
  const cases = [
    {
      name: 'EN Flowchart',
      src: 'graph LR\n  A[Start] --> B[Process] --> C[Done]',
    },
    {
      name: 'ZH Flowchart (CJK)',
      src: 'graph TD\n  A[开始编译] --> B{检查语法}\n  B -->|通过| C[构建产物]\n  B -->|失败| D[编译错误]',
    },
    {
      name: 'JA State Diagram',
      src: 'stateDiagram-v2\n  [*] --> 待機中\n  待機中 --> 処理中: 開始\n  処理中 --> 完了: 成功',
    },
    {
      name: 'RU Flowchart (Cyrillic)',
      src: 'graph LR\n  A[Начало] --> B[Обработка] --> C[Готово]',
    },
    {
      name: 'ZH Sequence Diagram',
      src: 'sequenceDiagram\n  participant 客户端\n  participant 服务器\n  客户端->>服务器: 发送请求\n  服务器-->>客户端: 返回响应',
    },
    {
      name: 'JA Sequence Diagram',
      src: 'sequenceDiagram\n  participant クライアント\n  participant サーバー\n  クライアント->>サーバー: リクエスト',
    },
    {
      name: 'Class Diagram',
      src: 'classDiagram\n  Animal <|-- Duck\n  Animal: +int age\n  Duck: +swim()',
    },
    {
      name: 'ER Diagram',
      src: 'erDiagram\n  USER ||--o{ POST : writes\n  USER {\n    int id PK\n    string name\n  }',
    },
  ];

  for (const tc of cases) {
    for (const useAscii of [false, true]) {
      const modeLabel = `${tc.name} [${useAscii ? 'ASCII' : 'Unicode'}]`;
      const out = renderMermaidASCII(tc.src, { useAscii, colorMode: 'none' });
      assert.ok(out.trim().length > 0, `${modeLabel}: empty output`);
      if (useAscii) {
        assert.ok(!/[┌┐└┘╭╮╰╯─│]/.test(out), `${modeLabel}: ASCII mode leaked Unicode box chars`);
      } else {
        assert.ok(/[┌┐└┘╭╮╰╯─│]/.test(out), `${modeLabel}: Unicode mode missing box drawing chars`);
      }
      assertAlignedBoxes(out, { useAscii, label: modeLabel });
    }
  }
});

// ============================================================================
// 6. All 5 ASCII Color Modes (none, ansi16, ansi256, truecolor, html)
// ============================================================================

test('All 5 ASCII color modes (none, ansi16, ansi256, truecolor, html) + auto', () => {
  const src = 'graph LR\n  A[Build] --> B[Ship]';
  const theme = { fg: '#dfd5be', border: '#526067', line: '#7a8478', arrow: '#a7c080' };

  const none = renderMermaidASCII(src, { colorMode: 'none', theme });
  assert.ok(!none.includes('\x1b['), 'none mode must not contain ANSI escapes');
  assert.ok(!none.includes('<span'), 'none mode must not contain HTML spans');

  const ansi16 = renderMermaidASCII(src, { colorMode: 'ansi16', theme });
  assert.match(ansi16, /\x1b\[[0-9;]+m/, 'ansi16 mode must emit ANSI SGR codes');
  assert.ok(!ansi16.includes('\x1b[38;2;'), 'ansi16 mode must not emit 24-bit truecolor');

  const ansi256 = renderMermaidASCII(src, { colorMode: 'ansi256', theme });
  assert.ok(ansi256.includes('\x1b[38;5;'), 'ansi256 mode must emit 256-color escapes');

  const truecolor = renderMermaidASCII(src, { colorMode: 'truecolor', theme });
  assert.ok(truecolor.includes('\x1b[38;2;'), 'truecolor mode must emit 24-bit RGB escapes');

  const html = renderMermaidASCII(src, { colorMode: 'html', theme });
  assert.ok(html.includes('<span style="color:'), 'html mode must emit colored <span> tags');
  assert.ok(html.includes('</span>'), 'html mode must close <span> tags');

  const auto = renderMermaidASCII(src, { colorMode: 'auto', theme: 'everforest-dark' });
  assert.ok(auto.length > 0, 'auto mode should render cleanly');
});

// ============================================================================
// 7. Structured MermaidError with Line Number & Kind
// ============================================================================

test('Structured MermaidError preserves kind, line, and helpful message on invalid input', () => {
  assert.throws(
    () => renderMermaidSVG('   \n  '),
    (err) => {
      assert.ok(err instanceof MermaidError);
      assert.equal(err.kind, 'emptyInput');
      return true;
    },
  );

  assert.throws(
    () => renderMermaidSVG('unknownDiagramXYZ\n  A --> B'),
    (err) => {
      assert.ok(err instanceof MermaidError);
      assert.equal(err.kind, 'unsupportedDiagram');
      assert.equal(err.header, 'unknownDiagramXYZ');
      return true;
    },
  );

  // Pie chart with malformed slice line on line 3 should report a parse error with line number
  assert.throws(
    () => renderMermaidSVG('pie\n  "Valid" : 10\n  "Broken" : not_a_number'),
    (err) => {
      assert.ok(err instanceof MermaidError);
      assert.equal(err.kind, 'parse');
      assert.equal(typeof err.line, 'number');
      assert.ok(err.line >= 2, `Expected parse error line >= 2, got ${err.line}`);
      return true;
    },
  );

  // Sequence diagram unclosed block / bad syntax
  assert.throws(
    () => parseMermaid('xychart-beta\n  bar [not, valid, numbers]'),
    (err) => {
      assert.ok(err instanceof MermaidError);
      assert.ok(err instanceof MerloomError);
      assert.ok(err.kind === 'parse' || err.kind === 'render');
      if (err.kind === 'parse') {
        assert.equal(typeof err.line, 'number');
      }
      return true;
    },
  );
});

// ============================================================================
// 8. Structured Layout IR (`layoutMermaid`) & Edge Curve Styles (`curve`)
// ============================================================================

test('layoutMermaid emits positioned layout IR JSON and curve supports rounded/linear/basis', () => {
  const src = `
    flowchart LR
      A[Parse] --> B{Validate}
      B -->|OK| C[Render]
      B -->|Retry| A
  `;
  const layout = layoutMermaid(src, { padding: 32 });
  assert.equal(layout.diagramType, 'flowchart');
  assert.ok(layout.width > 0 && layout.height > 0);
  assert.equal(layout.nodes.length, 3);
  assert.equal(layout.edges.length, 3);
  for (const edge of layout.edges) {
    assert.ok(Array.isArray(edge.points) && edge.points.length >= 2);
  }

  const rounded = renderMermaidSVG(src, { curve: 'rounded' });
  const linear = renderMermaidSVG(src, { curve: 'linear' });
  const basis = renderMermaidSVG(src, { curve: 'basis' });

  assert.ok(rounded.includes(' Q'), 'rounded curve should include Q corner arcs');
  assert.ok(basis.includes(' Q'), 'basis curve should include smooth Q segments');
  assert.notEqual(rounded, linear, 'linear curve should differ from rounded curve');
  assert.notEqual(rounded, basis, 'basis curve should differ from rounded curve');
  const edgeLines = linear.split('\n').filter((l) => l.includes('class="edge"'));
  assert.ok(edgeLines.length > 0, 'linear SVG should emit at least one edge path');
  for (const line of edgeLines) {
    assert.ok(!line.includes(' Q'), `linear curve should not emit Q corners: ${line}`);
  }
});

// ============================================================================
// 9. Option Hardening & Regression Tests
// ============================================================================

test('Option normalization preserves theme colors when overrides are undefined', () => {
  const src = 'graph LR\n  A[Start] --> B[End]';

  const svg = renderMermaidSVG(src, { theme: 'everforest-dark', bg: undefined, fg: undefined });
  assertValidSvg(svg, 'theme-undefined-override');
  assert.ok(svg.includes('--bg:#272e33'), 'undefined bg must preserve everforest-dark #272e33');
  assert.ok(svg.includes('--fg:#dfd5be'), 'undefined fg must preserve everforest-dark #dfd5be');

  const customBg = renderMermaidSVG(src, { theme: 'everforest-dark', bg: '#112233', fg: undefined });
  assert.ok(customBg.includes('--bg:#112233'), 'explicit bg override must take effect');
  assert.ok(customBg.includes('--fg:#dfd5be'), 'undefined fg must still keep theme fg');
});

test('Unknown theme names throw structured MermaidError consistently in SVG and ASCII', () => {
  const src = 'graph LR\n  A --> B';

  for (const fn of [
    () => renderMermaidSVG(src, { theme: 'nonexistent-theme' }),
    () => renderMermaidSVGDetailed(src, { theme: 'nonexistent-theme' }),
    () => layoutMermaid(src, { theme: 'nonexistent-theme' }),
    () => renderMermaidASCII(src, { theme: 'nonexistent-theme' }),
  ]) {
    assert.throws(fn, (err) => {
      assert.ok(err instanceof MermaidError);
      assert.match(err.message, /Unknown theme 'nonexistent-theme'/);
      assert.ok(
        !err.message.includes('PartialAsciiTheme'),
        `must not leak raw Rust serde error: ${err.message}`,
      );
      return true;
    });
  }
});

test('fromShikiTheme sanitizes null and empty color values safely', () => {
  const darkSanitized = fromShikiTheme({
    type: 'dark',
    colors: {
      'editor.background': null,
      'editor.foreground': '',
      'editorLineNumber.foreground': '   ',
      focusBorder: '#a7c080',
      'editorWidget.border': null,
    },
    tokenColors: [
      { scope: 'comment', settings: { foreground: null } },
      { scope: ['comment'], settings: { foreground: '' } },
      { scope: ['comment', 'punctuation.definition.comment'], settings: { foreground: '#859289' } },
      { scope: 'keyword', settings: { foreground: '' } },
    ],
  });

  assert.equal(darkSanitized.bg, '#1e1e1e');
  assert.equal(darkSanitized.fg, '#d4d4d4');
  assert.equal(darkSanitized.accent, '#a7c080');
  assert.equal(darkSanitized.muted, '#859289');
  assert.equal(darkSanitized.line, undefined);
  assert.equal(darkSanitized.border, undefined);

  const lightSanitized = fromShikiTheme({
    type: 'light',
    colors: {
      'editor.background': '',
      'editor.foreground': null,
    },
  });
  assert.equal(lightSanitized.bg, '#ffffff');
  assert.equal(lightSanitized.fg, '#333333');
});

test('All SVG and HTML ASCII color slots + chart/pie palette support live CSS variables', () => {
  const siteColors = {
    bg: 'var(--diagram-bg)',
    fg: 'var(--diagram-fg)',
    line: 'var(--diagram-line)',
    accent: 'var(--diagram-accent)',
    muted: 'var(--text-muted)',
    surface: 'var(--diagram-node-fill)',
    border: 'var(--diagram-node-stroke)',
    groupFill: 'var(--diagram-group-fill)',
    groupHeader: 'var(--diagram-group-hdr)',
    innerStroke: 'var(--diagram-inner-stroke)',
    keyBadge: 'var(--diagram-key-badge)',
    palette: ['var(--diagram-accent)', 'var(--diagram-info)', 'var(--diagram-success)'],
    transparent: true,
  };

  const erSvg = renderMermaidSVG(
    'erDiagram\n  USER ||--o{ ORDER : places\n  USER {\n    int id PK\n  }',
    siteColors,
  );
  assertValidSvg(erSvg, 'er-site-css-vars');
  for (const decl of [
    '--group-fill:var(--diagram-group-fill)',
    '--group-hdr:var(--diagram-group-hdr)',
    '--inner-stroke:var(--diagram-inner-stroke)',
    '--key-badge:var(--diagram-key-badge)',
  ]) {
    assert.ok(erSvg.includes(decl), `missing ${decl} in ER SVG`);
  }
  assert.ok(erSvg.includes('fill="var(--_key-badge)"'), 'ER key badge should reference --_key-badge');

  const pieSvg = renderMermaidSVG(
    'pie showData\n  "Rust" : 60\n  "TS" : 30\n  "Go" : 10',
    siteColors,
  );
  assertValidSvg(pieSvg, 'pie-site-palette');
  assert.ok(pieSvg.includes('--series-1:var(--diagram-accent)'));
  assert.ok(pieSvg.includes('--series-2:var(--diagram-info)'));
  assert.ok(pieSvg.includes('--series-3:var(--diagram-success)'));
  assert.ok(pieSvg.includes('var(--series-1)'));
  assert.ok(pieSvg.includes('var(--series-2)'));
  assert.ok(pieSvg.includes('var(--series-3)'));

  const htmlPie = renderMermaidASCII('pie\n  "A" : 60\n  "B" : 40', {
    colorMode: 'html',
    theme: {
      fg: 'var(--diagram-fg)',
      border: 'var(--diagram-node-stroke)',
      palette: ['var(--diagram-accent)', 'var(--diagram-info)'],
    },
  });
  assert.ok(htmlPie.includes('color:var(--diagram-fg)'), 'HTML ASCII should preserve CSS var fg');
  assert.ok(htmlPie.includes('color:var(--diagram-accent)'), 'HTML ASCII should preserve CSS var palette[0]');
  assert.ok(htmlPie.includes('color:var(--diagram-info)'), 'HTML ASCII should preserve CSS var palette[1]');
});
