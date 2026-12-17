#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';

import {
  THEMES,
  renderMermaidASCII,
  renderMermaidSVGDetailed,
} from '../packages/js/dist/index.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const OUT_HTML = path.join(__dirname, 'index.html');
const BLOG_POST_DIR = process.env.MERLOOM_BLOG_DIR || '';

const SHOWCASE_THEMES = [
  { id: 'zinc-light', label: 'Zinc Light', dark: false },
  { id: 'zinc-dark', label: 'Zinc Dark', dark: true },
  { id: 'tokyo-night', label: 'Tokyo Night', dark: true },
  { id: 'github-light', label: 'GitHub Light', dark: false },
];

const DIAGRAM_GALLERY = [
  {
    id: 'flowchart',
    title: '1. Flowchart (Shapes, Subgraphs, Cycles & Styled Edges)',
    source: `flowchart TD
    subgraph Pipeline["Build Pipeline"]
      direction LR
      A([Trigger]) --> B[Parse AST]
      B --> C{Valid?}
      C -->|Yes| D[(Cache)]
      C -->|No| E{{Lint Error}}
    end
    D ==> F[[Sugiyama Layout]]
    F -.-> G((SVG Output))
    E --> B
    classDef ok fill:#2a9d8f,color:#ffffff,stroke:#1f7a6e
    classDef err fill:#e07a5f,color:#ffffff,stroke:#b8583e
    class A,G ok
    class E err`,
  },
  {
    id: 'state',
    title: '2. State Diagram (stateDiagram-v2, Composite & CJK)',
    source: `stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 收到请求
    state 处理中 {
      [*] --> 解析
      解析 --> 布局
      布局 --> 渲染
      渲染 --> [*]
    }
    处理中 --> 完成: 成功
    处理中 --> 失败: 超时
    失败 --> 空闲: 重试
    完成 --> [*]`,
  },
  {
    id: 'sequence',
    title: '3. Sequence Diagram (Actors, Activations, Blocks & Notes)',
    source: `sequenceDiagram
    autonumber
    actor 用户 as User
    participant API as Gateway
    participant DB as Postgres
    Note over 用户,API: 认证与查询流
    用户->>+API: GET /posts
    alt 命中缓存
      API-->>用户: 200 OK (Cache)
    else 未命中
      loop 重试策略
        API->>+DB: SELECT posts
        DB-->>-API: Rows
      end
      API-->>-用户: 200 OK
    end`,
  },
  {
    id: 'class',
    title: '4. Class Diagram (Interfaces, Visibility & UML Relationships)',
    source: `classDiagram
    class Renderer {
      <<interface>>
      +render(ast) String
    }
    Renderer <|.. SvgRenderer : implements
    Renderer <|.. AsciiRenderer : implements
    Engine *-- Parser : owns
    Engine o-- Theme : uses
    Engine --> Renderer : dispatches
    Parser: +parse(input) Diagram
    Theme: +String bg
    Theme: +String fg`,
  },
  {
    id: 'er',
    title: '5. ER Diagram (Crow-Foot Cardinality & PK/FK/UK Badges)',
    source: `erDiagram
    AUTHOR ||--o{ POST : writes
    POST ||--|{ TRANSLATION : has
    TAG }o--o{ POST : categorizes
    AUTHOR {
      uuid id PK
      string handle UK
      string name
    }
    POST {
      uuid id PK
      uuid author_id FK
      string slug UK
    }
    TRANSLATION {
      uuid post_id PK,FK
      string locale PK
      string title
    }`,
  },
  {
    id: 'xychart',
    title: '6. XYChart (Vertical Bar + Line, Interactive Hover)',
    interactive: true,
    source: `xychart-beta
    title "Render Latency Trend (ms)"
    x-axis [v0.1, v0.2, v0.3, v0.4, v0.5, v0.6]
    y-axis "Latency (ms)" 0 --> 50
    bar [42, 31, 22, 14, 7, 3]
    line [45, 34, 24, 15, 8, 3.5]`,
  },
  {
    id: 'xychart-horizontal',
    title: '6b. XYChart Horizontal (Bar Chart)',
    interactive: true,
    source: `xychart-beta horizontal
    title "Throughput (diagrams / sec)"
    x-axis [merloom, beautiful-mermaid, mermaid.js]
    y-axis 0 --> 2000
    bar [1850, 420, 95]`,
  },
  {
    id: 'pie',
    title: '7. Pie Chart (pie showData — Upgrade Beyond beautiful-mermaid)',
    source: `pie showData
    title 站点内容语言分布
    "中文 (zh)" : 42
    "English (en)" : 31
    "日本語 (ja)" : 16
    "Русский (ru)" : 11`,
  },
];

const ASCII_SAMPLES = [
  {
    title: 'ZH Flowchart (CJK Alignment)',
    source: `graph TD
    A[开始编译] --> B{检查条件}
    B -->|满足| C[执行操作]
    B -->|不满足| D[结束]
    C --> D`,
  },
  {
    title: 'JA State Diagram (Unicode Box)',
    source: `stateDiagram-v2
    [*] --> 待機中
    待機中 --> 処理中: 開始
    処理中 --> 完了: 成功`,
  },
  {
    title: 'RU Flowchart (Cyrillic)',
    source: `graph LR
    A[Начало] --> B[Обработка] --> C[Готово]`,
  },
  {
    title: 'ZH Sequence Diagram (CJK)',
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
    title: 'Class Diagram (UML)',
    source: `classDiagram
    Animal <|-- Duck
    Animal: +int age
    Duck: +swim()`,
  },
  {
    title: 'ER Diagram',
    source: `erDiagram
    USER ||--o{ POST : writes
    USER {
      int id PK
      string email UK
    }`,
  },
  {
    title: 'XYChart Vertical (Bar + Line)',
    source: `xychart-beta
    title "Render Latency (ms)"
    x-axis [v1, v2, v3, v4, v5]
    y-axis 0 --> 50
    bar [42, 31, 22, 12, 4]
    line [45, 34, 24, 15, 5]`,
  },
  {
    title: 'Pie Chart (pie showData, Multilingual)',
    source: `pie showData
    title 站点内容语言分布
    "中文 (zh)" : 42
    "English (en)" : 31
    "日本語 (ja)" : 16
    "Русский (ru)" : 11`,
  },
];

function escapeHtml(s) {
  return String(s)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function extractMermaidBlocks(markdown) {
  const blocks = [];
  const re = /```mermaid\r?\n([\s\S]*?)```/g;
  let match;
  while ((match = re.exec(markdown)) !== null) {
    blocks.push(match[1].trim());
  }
  return blocks;
}

const errors = [];
let totalRendered = 0;
const tStart = performance.now();

// 1. Render all 7 diagram types across 4 themes
const galleryHtml = DIAGRAM_GALLERY.map((item) => {
  const cards = SHOWCASE_THEMES.map((themeMeta) => {
    const colors = THEMES[themeMeta.id];
    const t0 = performance.now();
    try {
      const out = renderMermaidSVGDetailed(item.source, {
        ...colors,
        interactive: Boolean(item.interactive),
      });
      const dt = (performance.now() - t0).toFixed(2);
      totalRendered++;
      return `
        <article class="card ${themeMeta.dark ? 'card-dark' : 'card-light'}" data-theme-card="${themeMeta.id}">
          <header class="card-head">
            <span class="badge">${escapeHtml(themeMeta.label)}</span>
            <span class="meta">${Math.round(out.width)}&times;${Math.round(out.height)}px &middot; ${out.diagramType} &middot; ${dt}ms</span>
          </header>
          <div class="svg-stage" style="background:${escapeHtml(colors.bg)}">
            ${out.svg}
          </div>
        </article>`;
    } catch (err) {
      errors.push(`${item.id} [${themeMeta.id}]: ${err.message}`);
      return `
        <article class="card card-error" data-theme-card="${themeMeta.id}">
          <header class="card-head"><span class="badge">${escapeHtml(themeMeta.label)}</span><span class="meta">ERROR</span></header>
          <pre class="error-box">${escapeHtml(err.message)}</pre>
        </article>`;
    }
  }).join('\n');

  return `
    <section class="diagram-section" id="sec-${item.id}">
      <h2>${escapeHtml(item.title)}</h2>
      <div class="grid-2">${cards}</div>
    </section>`;
}).join('\n');

// 2. Optionally render real multi-locale blog diagrams when MERLOOM_BLOG_DIR is provided
const BLOG_LOCALES = [
  { code: 'zh', label: '中文 (zh)' },
  { code: 'en', label: 'English (en)' },
  { code: 'ja', label: '日本語 (ja)' },
  { code: 'ru', label: 'Русский (ru)' },
];
const BLOG_DIAGRAM_TITLES = [
  'Blog #1: Flowchart',
  'Blog #2: Sequence Diagram',
  'Blog #3: Class Diagram',
  'Blog #4: State Diagram',
  'Blog #5: Semantic classDef + Cycle Flowchart',
];

const hasBlogDir =
  Boolean(BLOG_POST_DIR) &&
  BLOG_LOCALES.every((loc) => fs.existsSync(path.join(BLOG_POST_DIR, `${loc.code}.md`)));

let blogSectionHtml = '';
if (hasBlogDir) {
  const blogByLocale = BLOG_LOCALES.map((loc) => {
    const md = fs.readFileSync(path.join(BLOG_POST_DIR, `${loc.code}.md`), 'utf8');
    return { ...loc, blocks: extractMermaidBlocks(md) };
  });

  const blogRowsHtml = BLOG_DIAGRAM_TITLES.map((rowTitle, idx) => {
    const cols = blogByLocale.map((loc) => {
      const code = loc.blocks[idx];
      if (!code) return `<article class="card card-error"><pre>Missing block ${idx}</pre></article>`;
      const t0 = performance.now();
      try {
        const out = renderMermaidSVGDetailed(code, {
          bg: 'var(--diagram-bg)',
          fg: 'var(--diagram-fg)',
          transparent: true,
          styleMode: 'scoped',
          idPrefix: `blog-${loc.code}-${idx + 1}`,
        });
        const dt = (performance.now() - t0).toFixed(2);
        totalRendered++;
        return `
          <article class="card blog-card">
            <header class="card-head">
              <span class="badge">${escapeHtml(loc.label)}</span>
              <span class="meta">${Math.round(out.width)}&times;${Math.round(out.height)}px &middot; ${dt}ms</span>
            </header>
            <div class="svg-stage blog-stage">
              ${out.svg}
            </div>
          </article>`;
      } catch (err) {
        errors.push(`blog/${loc.code}#${idx + 1}: ${err.message}`);
        return `
          <article class="card card-error">
            <header class="card-head"><span class="badge">${escapeHtml(loc.label)}</span></header>
            <pre class="error-box">${escapeHtml(err.message)}</pre>
          </article>`;
      }
    }).join('\n');

    return `
      <div class="blog-row">
        <h3>${escapeHtml(rowTitle)}</h3>
        <div class="grid-4">${cols}</div>
      </div>`;
  }).join('\n');

  blogSectionHtml = `
    <section class="blog-section" id="sec-blog">
      <h2 style="margin-top:0">Production Multi-Locale Diagrams (ZH / EN / JA / RU &middot; Live CSS Variables)</h2>
      <p style="margin:0 0 12px;font-size:0.9rem;opacity:0.85">
        Rendered with <code>{ bg: 'var(--diagram-bg)', fg: 'var(--diagram-fg)', transparent: true, styleMode: 'scoped' }</code>.
        Toggle <strong>Blog CSS Vars</strong> above to verify zero-re-render theme switching and semantic <code>classDef</code> colors.
      </p>
      ${blogRowsHtml}
    </section>`;
} else {
  console.log(
    '[showcase] MERLOOM_BLOG_DIR not set or locale files not found; skipping optional blog diagram section.',
  );
}

// 3. Render Unicode & ASCII Terminal Cards
const asciiCardsHtml = ASCII_SAMPLES.map((sample) => {
  try {
    const unicodeHtml = renderMermaidASCII(sample.source, {
      useAscii: false,
      colorMode: 'html',
      theme: 'zinc-dark',
    });
    const plainAscii = renderMermaidASCII(sample.source, {
      useAscii: true,
      colorMode: 'none',
    });
    totalRendered += 2;
    return `
      <article class="card card-dark">
        <header class="card-head">
          <span class="badge">${escapeHtml(sample.title)}</span>
          <span class="meta">Unicode (HTML color) &amp; Pure ASCII</span>
        </header>
        <div class="ascii-split">
          <pre class="ascii-pre">${unicodeHtml}</pre>
          <pre class="ascii-pre ascii-plain">${escapeHtml(plainAscii)}</pre>
        </div>
      </article>`;
  } catch (err) {
    errors.push(`ascii/${sample.title}: ${err.message}`);
    return `
      <article class="card card-error">
        <header class="card-head"><span class="badge">${escapeHtml(sample.title)}</span></header>
        <pre class="error-box">${escapeHtml(err.message)}</pre>
      </article>`;
  }
}).join('\n');

const totalMs = (performance.now() - tStart).toFixed(1);

const html = `<!doctype html>
<html lang="en" data-blog-theme="dark">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Merloom Visual Showcase</title>
  <style>
    :root {
      color-scheme: dark;
      --page-bg: #111113;
      --page-fg: #e4e4e7;
      --panel-bg: #18181b;
      --panel-border: #2e2e33;
      --muted-fg: #a1a1aa;
      --accent: #3b82f6;
    }

    /* Live CSS custom properties for optional external site theme testing */
    [data-blog-theme="light"] .blog-section {
      --background: #fdf6e3;
      --surface-well: #f3ecd8;
      --surface-muted: #eae2cc;
      --foreground: #2f3a3f;
      --accent: #596d14;
      --info: #246b91;
      --success: #1d7555;
      --warning: #8f6200;
      --danger: #c4322f;
      --diagram-bg: var(--surface-well);
      --diagram-fg: var(--foreground);
      --diagram-success: var(--success);
      --diagram-danger: var(--danger);
      --diagram-warning: var(--warning);
      --diagram-info: var(--info);
      --diagram-accent: var(--accent);
      background: #f8f2e0;
      color: #2f3a3f;
      border-color: #dfd6bc;
    }

    [data-blog-theme="dark"] .blog-section {
      --background: #272e33;
      --surface-well: #2e383c;
      --surface-muted: #374145;
      --foreground: #dfd5be;
      --accent: #a7c080;
      --info: #7fbbb3;
      --success: #a7c080;
      --warning: #dbbc7f;
      --danger: #e67e80;
      --diagram-bg: var(--surface-well);
      --diagram-fg: var(--foreground);
      --diagram-success: var(--success);
      --diagram-danger: var(--danger);
      --diagram-warning: var(--warning);
      --diagram-info: var(--info);
      --diagram-accent: var(--accent);
      background: #232a2e;
      color: #dfd5be;
      border-color: #414b50;
    }

    * { box-sizing: border-box; }
    body {
      margin: 0;
      padding: 28px 32px 64px;
      background: var(--page-bg);
      color: var(--page-fg);
      font-family: 'Inter', 'Noto Sans SC', 'Noto Sans JP', system-ui, -apple-system, sans-serif;
      line-height: 1.5;
    }

    .topbar {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 16px;
      padding-bottom: 20px;
      margin-bottom: 28px;
      border-bottom: 1px solid var(--panel-border);
    }
    .topbar h1 { margin: 0; font-size: 1.55rem; letter-spacing: -0.02em; }
    .topbar p { margin: 4px 0 0; color: var(--muted-fg); font-size: 0.92rem; }
    .controls { display: flex; flex-wrap: wrap; gap: 8px; }
    .btn {
      cursor: pointer;
      border: 1px solid var(--panel-border);
      background: var(--panel-bg);
      color: var(--page-fg);
      padding: 6px 12px;
      border-radius: 6px;
      font-size: 0.85rem;
      font-weight: 500;
    }
    .btn.active, .btn:hover {
      border-color: var(--accent);
      color: var(--accent);
    }

    h2 {
      margin: 36px 0 14px;
      font-size: 1.2rem;
      border-left: 3px solid var(--accent);
      padding-left: 10px;
    }
    h3 { margin: 20px 0 10px; font-size: 0.98rem; opacity: 0.9; }

    .grid-2 {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 16px;
    }
    .grid-4 {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 14px;
    }
    @media (max-width: 960px) {
      .grid-2, .grid-4 { grid-template-columns: 1fr; }
    }

    .card {
      border: 1px solid var(--panel-border);
      border-radius: 10px;
      overflow: hidden;
      background: var(--panel-bg);
      display: flex;
      flex-direction: column;
    }
    .card.hidden { display: none; }
    .card-head {
      display: flex;
      justify-content: space-between;
      align-items: center;
      padding: 8px 12px;
      font-size: 0.82rem;
      border-bottom: 1px solid var(--panel-border);
      background: rgba(0, 0, 0, 0.14);
    }
    .badge { font-weight: 600; }
    .meta { color: var(--muted-fg); font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.76rem; }

    .svg-stage {
      padding: 16px;
      display: flex;
      justify-content: center;
      align-items: center;
      overflow-x: auto;
      min-height: 160px;
    }
    .svg-stage svg {
      max-width: 100%;
      height: auto;
      display: block;
    }

    .blog-section {
      margin-top: 40px;
      padding: 20px;
      border: 1px solid var(--panel-border);
      border-radius: 12px;
      transition: background 150ms ease, color 150ms ease;
    }
    .blog-section .card {
      background: var(--diagram-bg);
      border-color: color-mix(in srgb, var(--diagram-fg) 22%, var(--diagram-bg));
    }
    .blog-section .card-head {
      border-color: color-mix(in srgb, var(--diagram-fg) 15%, var(--diagram-bg));
      color: var(--diagram-fg);
    }
    .blog-section .meta {
      color: color-mix(in srgb, var(--diagram-fg) 65%, var(--diagram-bg));
    }
    .blog-stage { background: var(--diagram-bg); }

    .ascii-split {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
      gap: 1px;
      background: var(--panel-border);
    }
    @media (max-width: 960px) {
      .ascii-split { grid-template-columns: 1fr; }
    }
    .ascii-pre {
      margin: 0;
      padding: 14px 16px;
      background: #18181b;
      color: #e4e4e7;
      font-family: 'Sarasa Mono SC', 'JetBrains Mono', 'Cascadia Mono', 'Noto Sans Mono CJK SC', ui-monospace, monospace;
      font-size: 13px;
      line-height: 1.35;
      overflow-x: auto;
    }
    .ascii-plain { background: #111113; color: #d4d4d8; }

    .card-error { border-color: #ef4444; }
    .error-box { margin: 0; padding: 14px; color: #ff9e9e; white-space: pre-wrap; font-size: 0.82rem; }
  </style>
</head>
<body>
  <header class="topbar">
    <div>
      <h1>Merloom Visual Showcase</h1>
      <p>Pre-rendered via zero-dependency Rust + WASM (${totalRendered} diagrams in ${totalMs} ms &middot; Zero external font or network requests)</p>
    </div>
    <div class="controls">
      <button class="btn active" data-filter="all">All 4 Themes</button>
      <button class="btn" data-filter="zinc-light">Zinc Light</button>
      <button class="btn" data-filter="zinc-dark">Zinc Dark</button>
      <button class="btn" data-filter="tokyo-night">Tokyo Night</button>
      <button class="btn" data-filter="github-light">GitHub Light</button>
      ${hasBlogDir ? '<button class="btn" id="toggle-blog-theme">Blog CSS Vars: Dark &#9790;</button>' : ''}
    </div>
  </header>

  <main>
    ${galleryHtml}
    ${blogSectionHtml}

    <section class="diagram-section" id="sec-ascii">
      <h2>Unicode Box-Drawing &amp; Pure ASCII Terminal Showcase (CJK / JA / RU / EN)</h2>
      <div class="grid-2">${asciiCardsHtml}</div>
    </section>
  </main>

  <script>
    const filterBtns = document.querySelectorAll('[data-filter]');
    const themeCards = document.querySelectorAll('[data-theme-card]');
    for (const btn of filterBtns) {
      btn.addEventListener('click', () => {
        for (const b of filterBtns) b.classList.remove('active');
        btn.classList.add('active');
        const target = btn.getAttribute('data-filter');
        for (const card of themeCards) {
          const match = target === 'all' || card.getAttribute('data-theme-card') === target;
          card.classList.toggle('hidden', !match);
        }
      });
    }

    const blogToggle = document.getElementById('toggle-blog-theme');
    if (blogToggle) {
      blogToggle.addEventListener('click', () => {
        const root = document.documentElement;
        const next = root.getAttribute('data-blog-theme') === 'dark' ? 'light' : 'dark';
        root.setAttribute('data-blog-theme', next);
        blogToggle.textContent = next === 'dark' ? 'Blog CSS Vars: Dark ☾' : 'Blog CSS Vars: Light ☀';
      });
    }
  </script>
</body>
</html>
`;

fs.writeFileSync(OUT_HTML, html, 'utf8');
console.log(`[showcase] Generated ${OUT_HTML}`);
console.log(`[showcase] Rendered ${totalRendered} diagrams in ${totalMs} ms (${errors.length} errors)`);

if (errors.length > 0) {
  console.error('[showcase] Render errors encountered:');
  for (const e of errors) console.error('  -', e);
  process.exit(1);
}
