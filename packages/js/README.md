# merloom

Zero-dependency Rust + WebAssembly Mermaid renderer for **SVG**, CJK-aligned **Unicode / ASCII**, and structured **Layout JSON** — with no browser and no DOM required.

## Installation

Install the prebuilt JS + WASM tarball from GitHub Releases:

```bash
pnpm add https://github.com/Sylvan-Cheng/merloom/releases/download/v0.1.0/merloom-0.1.0.tgz
# or: npm install / bun add <same URL>
```

Requires Node.js >= 20.16 (or any modern browser / edge runtime with WebAssembly support).

## Quick Start

### Node.js (Synchronous)

In Node.js, `merloom` loads its bundled WebAssembly module automatically on first call:

```js
import {
  renderMermaidSVG,
  renderMermaidSVGDetailed,
  renderMermaidASCII,
  layoutMermaid,
  parseMermaid,
} from 'merloom';

// 1. Scoped SVG with live CSS variables
const svg = renderMermaidSVG(`
  flowchart TD
    A[Start] --> B{Valid?}
    B -->|Yes| C[Deploy]
`, {
  bg: 'var(--diagram-bg)',
  fg: 'var(--diagram-fg)',
  transparent: true,
  styleMode: 'scoped', // or 'external' to omit <style> entirely
  curve: 'rounded',    // 'rounded' | 'linear' | 'basis'
});

// 2. Detailed render output with dimensions & diagnostics
const { svg: pieSvg, width, height, diagramType, warnings } =
  renderMermaidSVGDetailed('pie showData\n  "Rust" : 65\n  "TS" : 35', {
    theme: 'zinc-dark',
  });

// 3. Unicode box-drawing or pure ASCII (with optional ANSI/HTML color)
const ascii = renderMermaidASCII('flowchart LR\n  A[Client] --> B[Server]', {
  useAscii: false,
  colorMode: 'truecolor',
  theme: 'zinc-dark',
});

// 4. Deterministic positioned layout IR & AST
const layout = layoutMermaid('flowchart LR\n  A[Parse] --> B[Render]');
const ast = parseMermaid('flowchart LR\n  A --> B');
```

### Browsers, Cloudflare Workers & Edge Runtimes

Call `await initWasm()` once before rendering (pass a statically imported `WebAssembly.Module` on Cloudflare Workers, or use `renderMermaidSVGAsync()` in standard browsers):

```js
import { initWasm, renderMermaidSVG } from 'merloom';

// Default relative WASM URL (standard bundlers / browsers):
await initWasm();

// Or pass an explicit URL, Response, ArrayBuffer, Uint8Array, or WebAssembly.Module:
// import wasmModule from 'merloom/wasm/merloom_wasm.wasm';
// await initWasm(wasmModule);

const svg = renderMermaidSVG('flowchart LR\n  A --> B', { theme: 'tokyo-night' });
```

## Features

- **7 Diagram Families**: Flowchart, State (`stateDiagram-v2`), Sequence, Class, ER, XYChart, and Pie Chart.
- **Zero Global CSS Leak**: Hash-scoped `.mmd-XXXXXXXX` rules and per-diagram marker IDs, or `styleMode: 'external'` to omit `<style>` altogether.
- **Theming & Live CSS Variables**: 17 built-in themes, `fromShikiTheme()`, and full CSS variable overrides across every color slot (`bg`, `fg`, `line`, `accent`, `muted`, `surface`, `border`, `groupFill`, `groupHeader`, `innerStroke`, `keyBadge`, and chart/pie `palette` / `--series-1..N`).
- **CJK & Multilingual Metrics**: Accurate East Asian double-width sizing in both SVG and Unicode/ASCII grids.
- **Structured Errors**: Throws `MerloomError` (alias `MermaidError`) with `kind`, `line`, `column`, and `snippet`.

## Links

- Repository & documentation: <https://github.com/Sylvan-Cheng/merloom>
- License: MIT
