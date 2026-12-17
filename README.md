<div align="center">

# Merloom

**Mermaid diagrams rendered in Rust — WebAssembly & native CLI, no browser required.**

Turn Mermaid syntax into scoped **SVG**, CJK-aligned **Unicode / ASCII**, or **Layout JSON** without Chromium, a DOM, or npm dependencies.

[![CI](https://github.com/Sylvan-Cheng/merloom/actions/workflows/ci.yml/badge.svg)](https://github.com/Sylvan-Cheng/merloom/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Sylvan-Cheng/merloom?display_name=tag&sort=semver)](https://github.com/Sylvan-Cheng/merloom/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

<p>
  <b>English</b> &middot; <a href="README.zh-CN.md">简体中文</a>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#gallery">Gallery</a> &middot;
  <a href="#installation">Install</a> &middot;
  <a href="#quick-start">Quick Start</a> &middot;
  <a href="#live-css-theming">Theming</a> &middot;
  <a href="#cli-usage">CLI</a> &middot;
  <a href="#performance">Performance</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.svg">
  <img alt="Merloom rendered architecture diagram" src="docs/assets/hero-light.svg">
</picture>

</div>

<details>
<summary>View Mermaid source for the diagram above (18 lines)</summary>

```text
flowchart LR
  Client([Client]) --> GW[API Gateway]
  subgraph Edge["Edge Layer"]
    direction LR
    GW -->|auth| Auth{Token Valid?}
    Auth -->|miss| Worker[App Worker]
    Auth -->|hit| Cache[(Redis Cache)]
  end
  subgraph Data["Data Plane"]
    direction LR
    Primary[(Primary DB)] -->|replicate| Replica[(Read Replica)]
  end
  Worker ==> Primary
  Replica --> Resp([Response])
  Cache --> Resp
  Worker -.->|retry| GW
  classDef entry fill:color-mix(in srgb, #2f81f7 14%, var(--bg)),stroke:#2f81f7,color:var(--fg)
  class Client,Resp entry
```

</details>

---

## Highlights

- **No Browser, No npm Dependencies**: Pure Rust (`#![forbid(unsafe_code)]` in `merloom-core` and `merloom-cli`) packaged as a standalone `.wasm` module, thin ESM wrapper, and native CLI binary.
- **Deterministic Orthogonal Layout**: Custom Sugiyama layering, orthogonal edge routing, exact shape clipping (12 flowchart + 2 state shapes), and collision-free labels produce byte-identical output across platforms.
- **Scoped CSS & Strict-CSP Ready**: Every SVG gets hash-scoped `.mmd-XXXXXXXX` rules and unique `<marker>` IDs, or pass `styleMode: 'external'` to omit `<style>` tags altogether.
- **Live CSS-Variable Theming**: All 12 color slots and chart palettes accept `var(--...)`, so static sites switch light and dark themes purely in CSS without re-rendering.
- **Accurate CJK & Multilingual Sizing**: East Asian double-width metrics prevent clipped SVG labels and broken right walls in terminal Unicode grids.
- **Offline & Sanitized**: No remote font `@import` by default, strict XML escaping, and CSS value filtering that blocks `url(...)`, `expression(...)`, and script injection.

---

## Gallery

All diagrams below are rendered directly by `merloom` using its built-in `github-light` and `github-dark` themes.

<table>
  <tr>
    <td width="50%" align="center">
      <sub><b>Sequence</b> — autonumber, activation-aware blocks &amp; cross-lifeline note</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-sequence-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-sequence-light.svg">
        <img alt="Sequence diagram preview" src="docs/assets/preview-sequence-light.svg">
      </picture>
    </td>
    <td width="50%" align="center">
      <sub><b>XYChart</b> — signed bars, zero-axis baseline &amp; monotone splines</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-xychart-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-xychart-light.svg">
        <img alt="XYChart preview" src="docs/assets/preview-xychart-light.svg">
      </picture>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center">
      <sub><b>ER Diagram</b> — composite PK/FK badges, aligned columns, comments &amp; crow's-foot markers</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-er-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-er-light.svg">
        <img alt="ER diagram preview" src="docs/assets/preview-er-light.svg">
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <sub><b>Pie Chart</b> — 2.5% narrow slice, <code>showData</code> &amp; aligned legend</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-pie-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-pie-light.svg">
        <img alt="Pie chart preview" src="docs/assets/preview-pie-light.svg">
      </picture>
    </td>
    <td width="50%" align="center">
      <sub><b>Class Diagram</b> — namespaces, italic <code>&lt;&lt;abstract&gt;&gt;</code>, nested generics &amp; cardinalities</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-class-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-class-light.svg">
        <img alt="UML class diagram preview" src="docs/assets/preview-class-light.svg">
      </picture>
    </td>
  </tr>
</table>

**CJK-Aligned Unicode Terminal Output** (`merloom --format unicode`):

<table>
  <tr>
    <td width="42%" valign="top">
      <sub><b>Mermaid source</b></sub>

```text
flowchart LR
  GW[API 网关] --> Cache[缓存 Cache]
  GW --> DB[数据库 DB]
  Cache --> Resp[响应 JSON]
  DB --> Resp
```

    </td>
    <td width="58%" valign="top">
      <sub><b>Rendered Unicode grid</b></sub>

```text
                 ┌────────────┐
               ┌►│ 缓存 Cache ├───┐
               │ └────────────┘   │
               │                  │
┌──────────┐   │                  │ ┌───────────┐
│ API 网关 ├───┤                  ├►│ 响应 JSON │
└──────────┘   │                  │ └───────────┘
               │ ┌───────────┐    │
               └►│ 数据库 DB ├────┘
                 └───────────┘
```

    </td>
  </tr>
</table>

### Supported Diagrams

Every diagram family renders to **SVG**, **Unicode / ASCII** (plain, ANSI 16/256/truecolor, or HTML), and **Layout JSON IR**.

| Diagram | Supported Syntax |
| :--- | :--- |
| **Flowchart** | `flowchart`, `flowchart-v2`, `flowchart-elk`, `graph` — 12 node shapes, nested subgraphs, local direction overrides, `classDef` / `style` / `linkStyle` |
| **State** | `stateDiagram`, `stateDiagram-v2` — composite states, `[*]` start/end shapes, cycles |
| **Sequence** | `sequenceDiagram` — participants, actors, nested activations, 7 block types (`loop`/`alt`/`opt`/`par`/`critical`/`break`/`rect`), notes, `autonumber` |
| **Class** | `classDiagram`, `classDiagram-v2` — namespaces, nested generics, annotations, all 6 UML relationships & cardinalities |
| **ER** | `erDiagram` — crow's-foot cardinalities, composite `PK`/`FK`/`UK` badges, attribute comments |
| **XYChart** | `xychart`, `xychart-beta` — vertical & horizontal signed bars, monotone cubic splines, CSS hover tooltips |
| **Pie** | `pie`, `pie showData` |

---

## Installation

### JavaScript / TypeScript (ESM, Node.js >= 20.16)

Install the prebuilt JS + WASM tarball from [GitHub Releases](https://github.com/Sylvan-Cheng/merloom/releases):

```bash
pnpm add https://github.com/Sylvan-Cheng/merloom/releases/download/v0.1.0/merloom-0.1.0.tgz
# or: npm install / bun add <same URL>
```

### CLI Binary

Download a prebuilt binary for Linux (`x86_64` / `aarch64`), macOS (`arm64`), or Windows (`x86_64`) from [GitHub Releases](https://github.com/Sylvan-Cheng/merloom/releases), or install via Cargo:

```bash
cargo install --git https://github.com/Sylvan-Cheng/merloom --tag v0.1.0 merloom-cli
```

### Rust Crate

```toml
[dependencies]
merloom-core = { git = "https://github.com/Sylvan-Cheng/merloom", tag = "v0.1.0" }
```

---

## Quick Start

### Node.js (Synchronous)

In Node.js, `merloom` loads its bundled `.wasm` module synchronously on first call — no async setup needed:

```ts
import {
  renderMermaidSVG,
  renderMermaidSVGDetailed,
  renderMermaidASCII,
  layoutMermaid,
  MerloomError,
} from 'merloom';

const svg = renderMermaidSVG(`
  flowchart LR
    A[Parse] --> B{Layout}
    B -->|SVG| C[Vector]
    B -->|Terminal| D[Unicode]
`, { theme: 'github-dark', curve: 'rounded' });

// Dimensions, diagramType, and non-fatal diagnostics
const { svg: pieSvg, width, height, warnings } =
  renderMermaidSVGDetailed('pie showData\n  "Rust" : 65\n  "TypeScript" : 35', { theme: 'tokyo-night' });

// Terminal Unicode / ASCII or HTML-colored output
const terminal = renderMermaidASCII('flowchart LR\n  A[Client] --> B[Server]', {
  colorMode: 'truecolor',
  theme: 'zinc-dark',
});

// Positioned layout coordinates for custom renderers
const layout = layoutMermaid('flowchart TD\n  A[Source] --> B[Target]');
```

### Error Handling & Diagnostics

Syntax and option errors throw `MerloomError` (also exported as `MermaidError`) with structured `kind`, `line`, `column`, and `snippet` fields; non-fatal notices (such as ignored directives) are returned in `warnings`:

```ts
try {
  renderMermaidSVG(untrustedSource);
} catch (err) {
  if (err instanceof MerloomError) {
    console.error(`[${err.kind}] line ${err.line ?? '?'}: ${err.message}`);
  }
}
```

<details>
<summary><b>Browsers, Vite, Cloudflare Workers, SSG &amp; Rust Examples</b></summary>

#### Browsers & Vite

In browsers, call `await initWasm()` once (or use `renderMermaidSVGAsync()` for SVG). Under Vite dev, exclude `merloom` from `optimizeDeps` or pass the `?url` asset explicitly:

```ts
import wasmUrl from 'merloom/wasm/merloom_wasm.wasm?url';
import { initWasm, renderMermaidSVG } from 'merloom';

await initWasm(wasmUrl);
const svg = renderMermaidSVG('flowchart LR\n  A --> B', { theme: 'tokyo-night' });
```

#### Cloudflare Workers / Edge Runtimes

Workers require a static `WebAssembly.Module` import passed to `initWasm()` before calling any render function:

```ts
import wasmModule from 'merloom/wasm/merloom_wasm.wasm';
import { initWasm, renderMermaidSVG } from 'merloom';

await initWasm(wasmModule);
export default {
  fetch() {
    const svg = renderMermaidSVG('flowchart LR\n  Edge --> Origin', { theme: 'github-dark' });
    return new Response(svg, { headers: { 'content-type': 'image/svg+xml' } });
  },
};
```

#### Static Sites & Markdown Pipelines (Astro / Remark / VitePress)

Render synchronously at build time in Node.js — zero headless browser and zero client JS shipped to visitors:

```ts
import { renderMermaidSVG } from 'merloom';

export function renderMarkdownMermaid(code: string) {
  return renderMermaidSVG(code, {
    bg: 'var(--diagram-bg)',
    fg: 'var(--diagram-fg)',
    transparent: true,
    styleMode: 'scoped',
  });
}
```

#### Rust (`merloom-core`)

```rust
use merloom_core::{
    CurveStyle, RenderOptions, StyleMode, get_theme, layout_diagram, render_svg,
};

fn main() -> merloom_core::Result<()> {
    let palette = get_theme("github-dark").unwrap();
    let opts = RenderOptions {
        bg: Some(palette.bg),
        fg: Some(palette.fg),
        line: palette.line,
        accent: palette.accent,
        muted: palette.muted,
        surface: palette.surface,
        border: palette.border,
        style_mode: Some(StyleMode::Scoped),
        curve: Some(CurveStyle::Rounded),
        ..Default::default()
    };
    let svg = render_svg("flowchart TD\n  A[Start] --> B[End]", &opts)?;
    let layout = layout_diagram("flowchart TD\n  A[Start] --> B[End]", &opts)?;
    println!("Rendered {} bytes ({:?})", svg.len(), layout.dimensions());
    Ok(())
}
```

</details>

---

## Live CSS Theming

Bake SVGs once at build time and switch light/dark themes purely in CSS — pass `var(--...)` into any color option:

```ts
const svg = renderMermaidSVG(source, {
  bg: 'var(--diagram-bg)',
  fg: 'var(--diagram-fg)',
  line: 'var(--diagram-line)',
  accent: 'var(--diagram-accent)',
  surface: 'var(--diagram-node-fill)',
  border: 'var(--diagram-node-stroke)',
  groupFill: 'var(--diagram-group-fill)',
  groupHeader: 'var(--diagram-group-hdr)',
  innerStroke: 'var(--diagram-inner-stroke)',
  palette: ['var(--chart-1)', 'var(--chart-2)', 'var(--chart-3)', 'var(--chart-4)'],
  transparent: true,
});
```

- **Default chart variables**: Without `palette`, XYChart and Pie fall back to `var(--series-1, var(--accent, #3b82f6))` through `var(--series-10, #5e81ac)` — define `--series-1..10` in CSS to theme all charts at once.
- **CSS variables in HTML terminal output**: `renderMermaidASCII(..., { colorMode: 'html', theme: { fg: 'var(--diagram-fg)', palette: ['var(--chart-1)', ...] } })` validates and preserves CSS variables.
- **VS Code / Shiki themes**: Spread `fromShikiTheme(theme)` directly into options (not under `theme:`):
  ```ts
  const svg = renderMermaidSVG(source, { ...fromShikiTheme(shikiTheme), transparent: true });
  ```

<details>
<summary><b>Required Host CSS for <code>styleMode: 'external'</code></b></summary>

`styleMode: 'external'` omits `<style>` blocks completely so SVGs pass strict HTML sanitizers and CSP rules. Add these base rules once in your site stylesheet:

```css
.mmd-svg {
  --_text:         var(--fg);
  --_text-sec:     var(--muted, color-mix(in srgb, var(--fg) 60%, var(--bg)));
  --_text-muted:   var(--muted, color-mix(in srgb, var(--fg) 40%, var(--bg)));
  --_text-faint:   color-mix(in srgb, var(--fg) 25%, var(--bg));
  --_line:         var(--line, color-mix(in srgb, var(--fg) 50%, var(--bg)));
  --_arrow:        var(--accent, color-mix(in srgb, var(--fg) 85%, var(--bg)));
  --_node-fill:    var(--surface, color-mix(in srgb, var(--fg) 3%, var(--bg)));
  --_node-stroke:  var(--border, color-mix(in srgb, var(--fg) 20%, var(--bg)));
  --_group-fill:   var(--group-fill, var(--bg));
  --_group-hdr:    var(--group-hdr, color-mix(in srgb, var(--fg) 5%, var(--bg)));
  --_inner-stroke: var(--inner-stroke, color-mix(in srgb, var(--fg) 12%, var(--bg)));
  --_key-badge:    var(--key-badge, color-mix(in srgb, var(--fg) 10%, var(--_node-fill)));
}
.mmd-svg text { font-family: 'Inter', system-ui, -apple-system, sans-serif; }
.mmd-svg .mono { font-family: 'JetBrains Mono', 'SF Mono', 'Fira Code', ui-monospace, monospace; }

/* Only needed if combining styleMode: 'external' with interactive: true (XYChart): */
.mmd-svg .xychart-tip { opacity: 0; pointer-events: none; transition: opacity 0.12s ease; }
.mmd-svg .xychart-tip-bg, .mmd-svg .xychart-tip-ptr { fill: var(--_text); }
.mmd-svg .xychart-tip-text { fill: var(--bg); font-size: 12px; font-weight: 500; }
.mmd-svg .xychart-bar-group:hover .xychart-tip,
.mmd-svg .xychart-dot-group:hover .xychart-tip { opacity: 1; }
```

</details>

<details>
<summary><b>12 Color Slots, 17 Built-in Themes &amp; Full Options Reference</b></summary>

#### Color Slots (`RenderOptions` / CLI)

| JS Option | CLI Flag | CSS Variable | Purpose |
| :--- | :--- | :--- | :--- |
| `bg` | `--bg` | `--bg` | Canvas background (default `#FFFFFF`) |
| `fg` | `--fg` | `--fg` | Primary text & ink (default `#27272A`) |
| `line` | `--line` | `--line` | Edges & connectors |
| `accent` | `--accent` | `--accent` | Arrowheads, highlights & default series 1 |
| `muted` | `--muted` | `--muted` | Edge labels, secondary text & annotations |
| `surface` | `--surface` | `--surface` | Node & card fill |
| `border` | `--border` | `--border` | Node, card & subgraph strokes |
| `groupFill` | `--group-fill` | `--group-fill` | Subgraph & container fill |
| `groupHeader` | `--group-header` | `--group-hdr` | Subgraph, class, ER & sequence block headers |
| `innerStroke` | `--inner-stroke` | `--inner-stroke` | Interior row & compartment dividers |
| `keyBadge` | `--key-badge` | `--key-badge` | ER `PK`/`FK`/`UK` badge fill |
| `palette` | `--palette` | `--series-1..N` | Custom XYChart & Pie series colors |

#### Built-in Themes (`THEMES`)

`zinc-light` · `zinc-dark` · `github-light` · `github-dark` · `tokyo-night` · `tokyo-night-storm` · `tokyo-night-light` · `catppuccin-mocha` · `catppuccin-latte` · `nord` · `nord-light` · `dracula` · `solarized-light` · `solarized-dark` · `one-dark` · `everforest-light` · `everforest-dark`

#### `RenderOptions` Defaults

- `font`: `'Inter'`
- `curve`: `'rounded'` (default) | `'linear'` | `'basis'`
- `styleMode`: `'scoped'` (default) | `'external'`
- `padding`: `40` · `nodeSpacing`: `24` · `layerSpacing`: `40` · `componentSpacing`: `nodeSpacing` (`24`)
- `transparent`: `false` · `interactive`: `false` · `embedFontImports`: `false`
- `ariaLabel`, `idPrefix`: accessibility and deterministic scope ID control

#### `AsciiRenderOptions` Defaults

- `useAscii`: `false` (Unicode box-drawing by default)
- `colorMode`: `'none'` (default) | `'auto'` | `'ansi16'` | `'ansi256'` | `'truecolor'` | `'html'`
- `paddingX`: `5` · `paddingY`: `5` · `boxBorderPadding`: `1`
- `theme`: built-in theme name or partial `{ fg, border, line, arrow, accent, bg, corner, junction, palette }`

</details>

---

## CLI Usage

```bash
# Render a file to SVG with a built-in theme
merloom diagram.mmd -o diagram.svg --theme github-dark --curve rounded

# Pipe stdin to auto-colored Unicode output
echo "flowchart LR; A[Build] --> B[Deploy]" | merloom --format unicode --color auto

# Bind color slots to CSS variables and omit <style>
merloom diagram.mmd \
  --bg "var(--diagram-bg)" --fg "var(--diagram-fg)" \
  --group-fill "var(--diagram-group-fill)" --group-header "var(--diagram-group-hdr)" \
  --palette "var(--chart-1), var(--chart-2), var(--chart-3)" \
  --transparent --style-mode external

# Print Layout JSON IR or SVG with metadata
merloom diagram.mmd --format json
merloom diagram.mmd --detailed
```

<details>
<summary><b>CLI Formats, Input Handling &amp; Exit Codes</b></summary>

- **Input / Output**: pass `[input.mmd]`, pipe stdin when omitted, use `-` for explicit stdin / `-o -` for stdout, and `--` before dash-prefixed filenames.
- **Formats (`-f, --format`)**: `svg` (default), `unicode` (alias `utf8`), `ascii`, `json` (alias `layout`). `--detailed` is valid only with `svg`.
- **Colors (`--color`)**: `none` (default), `auto` (detects TTY, `COLORTERM`, `WT_SESSION`, `TERM`; respects `NO_COLOR`), `ansi16`, `ansi256`, `truecolor`, `html`.
- **Themes & Help**: `merloom --list-themes`, `merloom --help`, `merloom --version`.
- **Exit codes**: `0` success · `1` I/O or diagram parse/render error · `2` invalid CLI arguments.

</details>

---

## Performance

Measured on Node.js v26.14.0 (`win32/x64`) with the standalone WASM build (`node packages/js/test/bench.mjs` and `node packages/js/test/stress-vs-bm.mjs`):

| Metric | Result |
| :--- | :--- |
| **Bundle Size** (`dist/index.js` + `merloom_wasm.wasm`) | **1,117.1 KB raw / 394.8 KB gzip** (pre-`wasm-opt`; CI releases run `wasm-opt -Oz`) |
| **Cold Start** (fresh Node process: import + first Flowchart SVG) | **22.3 ms** |
| **Sustained Throughput** (2,000 consecutive mixed renders) | **5,277 diagrams/sec** (`379 ms` total, `+1.3 MB` heap) |
| **500-Node Flowchart** (skip-layer edges & cycles) | **30.9 ms** |
| **8-Level Nested Subgraphs** (`LR`/`TD` alternating) | **0.74 ms** |
| **60-Node CJK Terminal Flowchart** | **1.04 ms** |

<details>
<summary><b>Warm Render Latency by Diagram Type (80 iterations)</b></summary>

| Diagram | Avg Latency | p95 Latency |
| :--- | ---: | ---: |
| Flowchart (10 nodes + `classDef` + cycle) | **0.343 ms** | 0.593 ms |
| State Diagram (CJK) | **0.149 ms** | 0.217 ms |
| Sequence Diagram (CJK) | **0.029 ms** | 0.038 ms |
| Class Diagram (UML) | **0.061 ms** | 0.084 ms |
| ER Diagram (4 entities) | **0.093 ms** | 0.111 ms |
| XYChart (Bar + Line) | **0.034 ms** | 0.052 ms |
| Pie Chart (`showData`) | **0.023 ms** | 0.034 ms |
| Unicode / ASCII (CJK Flowchart) | **0.038 ms** | 0.050 ms |

</details>

---

## Scope, Roadmap & Development

Merloom focuses on the **7 core Mermaid diagram families** (`flowchart`, `state`, `sequence`, `class`, `er`, `xychart`, `pie`) with deterministic SSR, edge, and CLI rendering. Additional diagram types (`gitGraph`, `mindmap`, `timeline`, `gantt`), error-recovery parsing, a native Typst WASM plugin, and optional CLI PNG export are tracked in [ROADMAP.md](ROADMAP.md).

<details>
<summary><b>Workspace Layout &amp; Local Development</b></summary>

```text
merloom/
├── crates/
│   ├── merloom-core/   # Core parser, Sugiyama/orthogonal layout, SVG & CJK ASCII renderers (#![forbid(unsafe_code)])
│   ├── merloom-wasm/   # Raw linear-memory WASM ABI (wasm32-unknown-unknown)
│   └── merloom-cli/    # Standalone native CLI binary (`merloom`)
├── packages/js/        # ESM + TypeScript package (`merloom`)
├── docs/assets/        # Adaptive light/dark vector previews rendered by Merloom
└── visual-showcase/    # Offline HTML gallery generator
```

```bash
# Rust checks & test suite (requires Rust 1.88+)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build size-optimized WASM (runs wasm-opt -Oz automatically when binaryen is installed)
rustup target add wasm32-unknown-unknown
node packages/js/scripts/build-wasm.mjs

# Run JS/WASM parity tests & generate offline gallery
node --test packages/js/test/parity.test.mjs
node visual-showcase/generate.mjs
```

</details>

## License

Licensed under the [MIT License](LICENSE).
