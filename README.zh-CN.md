<div align="center">

# Merloom

**Rust 编写的 Mermaid 渲染引擎，提供无依赖 WebAssembly 包与原生 CLI。**

不依赖浏览器、DOM 或第三方 JS 库，将 Mermaid 语法直接渲染为样式隔离的 **SVG**、对齐 CJK 宽度的 **Unicode / ASCII 字符画**，以及 **Layout JSON**。

[![CI](https://github.com/Sylvan-Cheng/merloom/actions/workflows/ci.yml/badge.svg)](https://github.com/Sylvan-Cheng/merloom/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Sylvan-Cheng/merloom?display_name=tag&sort=semver)](https://github.com/Sylvan-Cheng/merloom/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

<p>
  <a href="README.md">English</a> &middot; <b>简体中文</b>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#效果预览">效果预览</a> &middot;
  <a href="#安装">安装</a> &middot;
  <a href="#快速上手">快速上手</a> &middot;
  <a href="#站点动态换色">动态换色</a> &middot;
  <a href="#cli-用法">CLI</a> &middot;
  <a href="#性能与包体">性能</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.svg">
  <img alt="Merloom 渲染的架构流程图" src="docs/assets/hero-light.svg">
</picture>

</div>

<details>
<summary>查看上方架构图的 Mermaid 源码（18 行）</summary>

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

## 核心特性

- **无浏览器、无 npm 依赖**：`merloom-core` 与 `merloom-cli` 为纯 Rust 且禁用 `unsafe`（`#![forbid(unsafe_code)]`），打包为独立 `.wasm` 与轻量 ESM 入口，同时提供跨平台 CLI 二进制。
- **确定性正交布局**：内置 Sugiyama 分层、正交布线、节点边界精确裁切（12 种流程图 + 2 种状态图形状）与无碰撞标签排版，相同输入跨平台输出字节级一致。
- **样式隔离与严格 CSP 兼容**：每张 SVG 自动生成独立的 `.mmd-XXXXXXXX` 作用域与 `<marker>` ID；开启 `styleMode: 'external'` 可完全不输出 `<style>` 标签，适配严格的 HTML 过滤与 CSP。
- **CSS 变量动态换色**：全部 12 项颜色参数与图表色板均支持 `var(--...)`，静态站切换明暗主题时无需重绘。
- **准确的 CJK 与多语言测宽**：SVG 布局与终端字符网格均计算东亚双宽字符宽度，中、日、韩、俄、英混排不截断文字、不撑裂框线。
- **默认离线与安全过滤**：默认不注入外链字体 `@import`，严格转义 XML，并拦截 `url(...)`、`expression(...)` 等危险 CSS 值。

---

## 效果预览

以下全部矢量图均由 `merloom` 使用内置 `github-light` / `github-dark` 主题直接渲染，自动跟随明暗主题切换。

<table>
  <tr>
    <td width="50%" align="center">
      <sub><b>时序图（Sequence）</b> · 自动编号、块标签避让激活条与跨线备注</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-sequence-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-sequence-light.svg">
        <img alt="时序图预览" src="docs/assets/preview-sequence-light.svg">
      </picture>
    </td>
    <td width="50%" align="center">
      <sub><b>柱线图（XYChart）</b> · 正负柱体、零轴基线与单调平滑曲线</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-xychart-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-xychart-light.svg">
        <img alt="XYChart 预览" src="docs/assets/preview-xychart-light.svg">
      </picture>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center">
      <sub><b>实体关系图（ER）</b> · 复合 PK/FK 标记、列对齐、属性备注与乌鸦脚（Crow's Foot）基数符号</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-er-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-er-light.svg">
        <img alt="ER 图预览" src="docs/assets/preview-er-light.svg">
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <sub><b>饼图（Pie）</b> · 2.5% 细扇区、<code>showData</code> 与对齐图例</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-pie-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-pie-light.svg">
        <img alt="饼图预览" src="docs/assets/preview-pie-light.svg">
      </picture>
    </td>
    <td width="50%" align="center">
      <sub><b>类图（Class）</b> · 命名空间、斜体 <code>&lt;&lt;abstract&gt;&gt;</code>、嵌套泛型与基数</sub><br><br>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/assets/preview-class-dark.svg">
        <source media="(prefers-color-scheme: light)" srcset="docs/assets/preview-class-light.svg">
        <img alt="UML 类图预览" src="docs/assets/preview-class-light.svg">
      </picture>
    </td>
  </tr>
</table>

**CJK 双宽对齐的终端 Unicode 输出**（`merloom --format unicode`）：

<table>
  <tr>
    <td width="42%" valign="top">
      <sub><b>Mermaid 源码</b></sub>

```text
flowchart LR
  GW[API 网关] --> Cache[缓存 Cache]
  GW --> DB[数据库 DB]
  Cache --> Resp[响应 JSON]
  DB --> Resp
```

    </td>
    <td width="58%" valign="top">
      <sub><b>渲染后的 Unicode 字符网格</b></sub>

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

### 支持的图表类型

以下 7 类图表均支持输出 **SVG**、**Unicode / ASCII**（无色、ANSI 16/256/真彩色或 HTML）及 **Layout JSON IR**。

| 图表类型 | 支持语法 |
| :--- | :--- |
| **流程图（Flowchart）** | `flowchart`、`flowchart-v2`、`flowchart-elk`、`graph` —— 12 种节点形状、多层嵌套子图与局部方向覆盖、`classDef` / `style` / `linkStyle` |
| **状态图（State）** | `stateDiagram`、`stateDiagram-v2` —— 复合状态、`[*]` 起终点形状、环路 |
| **时序图（Sequence）** | `sequenceDiagram` —— 参与者、角色、嵌套激活条、7 类控制块（`loop`/`alt`/`opt`/`par`/`critical`/`break`/`rect`）、备注、`autonumber` |
| **类图（Class）** | `classDiagram`、`classDiagram-v2` —— 命名空间、嵌套泛型、注解、6 种 UML 关系与基数 |
| **ER 图（ER）** | `erDiagram` —— 乌鸦脚（Crow's Foot）基数符号、复合 `PK`/`FK`/`UK` 标记、属性备注 |
| **柱线图（XYChart）** | `xychart`、`xychart-beta` —— 纵/横向正负柱状图、单调平滑曲线、纯 CSS 悬浮提示 |
| **饼图（Pie）** | `pie`、`pie showData` |

---

## 安装

### JavaScript / TypeScript（ESM，Node.js >= 20.16）

从 [GitHub Releases](https://github.com/Sylvan-Cheng/merloom/releases) 直接安装预构建的 JS + WASM 包：

```bash
pnpm add https://github.com/Sylvan-Cheng/merloom/releases/download/v0.1.0/merloom-0.1.0.tgz
# 或使用 npm install / bun add 安装同一链接
```

### CLI 二进制

在 [GitHub Releases](https://github.com/Sylvan-Cheng/merloom/releases) 下载对应平台的预编译二进制（Linux `x86_64` / `aarch64`、macOS `arm64`、Windows `x86_64`），或通过 Cargo 安装：

```bash
cargo install --git https://github.com/Sylvan-Cheng/merloom --tag v0.1.0 merloom-cli
```

### Rust Crate

```toml
[dependencies]
merloom-core = { git = "https://github.com/Sylvan-Cheng/merloom", tag = "v0.1.0" }
```

---

## 快速上手

### Node.js（同步调用）

在 Node.js 环境下，首次调用会自动同步加载内置 `.wasm` 模块，无需手动异步初始化：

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
    A[解析] --> B{布局}
    B -->|矢量| C[SVG 输出]
    B -->|终端| D[Unicode 输出]
`, { theme: 'github-dark', curve: 'rounded' });

// 获取尺寸、图表类型与非致命诊断信息
const { svg: pieSvg, width, height, warnings } =
  renderMermaidSVGDetailed('pie showData\n  "Rust" : 65\n  "TypeScript" : 35', { theme: 'tokyo-night' });

// 终端 Unicode / ASCII 或带颜色的 HTML 输出
const terminal = renderMermaidASCII('flowchart LR\n  A[客户端] --> B[服务器]', {
  colorMode: 'truecolor',
  theme: 'zinc-dark',
});

// 获取布局坐标 IR，供自定义渲染器使用
const layout = layoutMermaid('flowchart TD\n  A[起点] --> B[终点]');
```

### 错误处理与诊断信息

语法或参数错误会抛出 `MerloomError`（别名 `MermaidError`），携带 `kind`、`line`、`column` 与 `snippet` 字段；非致命提示（如被忽略的指令）会通过 `warnings` 返回：

```ts
try {
  renderMermaidSVG(untrustedSource);
} catch (err) {
  if (err instanceof MerloomError) {
    console.error(`[${err.kind}] 第 ${err.line ?? '?'} 行：${err.message}`);
  }
}
```

<details>
<summary><b>浏览器、Vite、Cloudflare Workers、静态站与 Rust 调用示例</b></summary>

#### 浏览器与 Vite

在浏览器中渲染前调用一次 `await initWasm()`（渲染 SVG 也可直接用 `renderMermaidSVGAsync()`）。使用 Vite 开发服务器时，建议将 `merloom` 加入 `optimizeDeps.exclude`，或显式传入 `?url` 资源路径：

```ts
import wasmUrl from 'merloom/wasm/merloom_wasm.wasm?url';
import { initWasm, renderMermaidSVG } from 'merloom';

await initWasm(wasmUrl);
const svg = renderMermaidSVG('flowchart LR\n  A --> B', { theme: 'tokyo-night' });
```

#### Cloudflare Workers / 边缘运行时

Workers 要求在调用渲染函数前静态导入 `WebAssembly.Module` 并传入 `initWasm()`：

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

#### 静态站与 Markdown 管线（Astro / Remark / VitePress）

构建期在 Node.js 中直接同步生成 SVG，不需要无头浏览器，也不向客户端发送任何运行时 JS：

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

#### Rust（`merloom-core`）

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
    let svg = render_svg("flowchart TD\n  A[开始] --> B[结束]", &opts)?;
    let layout = layout_diagram("flowchart TD\n  A[开始] --> B[结束]", &opts)?;
    println!("Rendered {} bytes ({:?})", svg.len(), layout.dimensions());
    Ok(())
}
```

</details>

---

## 站点动态换色

构建期生成一次 SVG，站点切换明暗主题时仅靠 CSS 即可自动跟随 —— 所有颜色参数都支持直接传入 `var(--...)`：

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

- **图表默认回退变量**：不传 `palette` 时，XYChart 与 Pie 默认使用 `var(--series-1, var(--accent, #3b82f6))` 至 `var(--series-10, #5e81ac)`，在站点 CSS 中定义 `--series-1..10` 即可统一配色。
- **HTML 字符画同样支持**：`renderMermaidASCII(..., { colorMode: 'html', theme: { fg: 'var(--diagram-fg)', palette: ['var(--chart-1)', ...] } })` 会校验并保留其中的 CSS 变量。
- **复用 VS Code / Shiki 主题**：将 `fromShikiTheme(theme)` 的返回值直接展开传入选项（不要赋给 `theme` 字段）：
  ```ts
  const svg = renderMermaidSVG(source, { ...fromShikiTheme(shikiTheme), transparent: true });
  ```

<details>
<summary><b>使用 <code>styleMode: 'external'</code> 时需在站点 CSS 中提供的规则</b></summary>

开启 `styleMode: 'external'` 后，SVG 不包含任何 `<style>` 标签，可直接通过严格的 HTML 过滤与 CSP 策略。请在站点全局样式中补充一次以下基础规则：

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

/* 仅当同时启用 styleMode: 'external' 与 interactive: true（XYChart）时需要： */
.mmd-svg .xychart-tip { opacity: 0; pointer-events: none; transition: opacity 0.12s ease; }
.mmd-svg .xychart-tip-bg, .mmd-svg .xychart-tip-ptr { fill: var(--_text); }
.mmd-svg .xychart-tip-text { fill: var(--bg); font-size: 12px; font-weight: 500; }
.mmd-svg .xychart-bar-group:hover .xychart-tip,
.mmd-svg .xychart-dot-group:hover .xychart-tip { opacity: 1; }
```

</details>

<details>
<summary><b>12 项颜色参数、17 套内置主题与完整选项参考</b></summary>

#### 颜色参数（`RenderOptions` / CLI）

| JS 参数 | CLI 选项 | 对应 CSS 变量 | 作用范围 |
| :--- | :--- | :--- | :--- |
| `bg` | `--bg` | `--bg` | 画布背景（默认 `#FFFFFF`） |
| `fg` | `--fg` | `--fg` | 主文字与前景（默认 `#27272A`） |
| `line` | `--line` | `--line` | 连线与边 |
| `accent` | `--accent` | `--accent` | 箭头、强调色与默认第 1 序列色 |
| `muted` | `--muted` | `--muted` | 边标签、次级文本与注释 |
| `surface` | `--surface` | `--surface` | 节点与卡片底色 |
| `border` | `--border` | `--border` | 节点、卡片与子图描边 |
| `groupFill` | `--group-fill` | `--group-fill` | 子图与分组容器背景 |
| `groupHeader` | `--group-header` | `--group-hdr` | 子图、类图、ER 与时序块标题栏 |
| `innerStroke` | `--inner-stroke` | `--inner-stroke` | 卡片内部分隔线 |
| `keyBadge` | `--key-badge` | `--key-badge` | ER `PK`/`FK`/`UK` 标记底色 |
| `palette` | `--palette` | `--series-1..N` | XYChart 与 Pie 自定义序列色板 |

#### 17 套内置主题（`THEMES`）

`zinc-light` · `zinc-dark` · `github-light` · `github-dark` · `tokyo-night` · `tokyo-night-storm` · `tokyo-night-light` · `catppuccin-mocha` · `catppuccin-latte` · `nord` · `nord-light` · `dracula` · `solarized-light` · `solarized-dark` · `one-dark` · `everforest-light` · `everforest-dark`

#### `RenderOptions` 默认值

- `font`：`'Inter'`
- `curve`：`'rounded'`（默认）/ `'linear'` / `'basis'`
- `styleMode`：`'scoped'`（默认）/ `'external'`
- `padding`：`40` · `nodeSpacing`：`24` · `layerSpacing`：`40` · `componentSpacing`：`nodeSpacing`（`24`）
- `transparent`：`false` · `interactive`：`false` · `embedFontImports`：`false`
- `ariaLabel`、`idPrefix`：无障碍描述与固定作用域 ID 前缀

#### `AsciiRenderOptions` 默认值

- `useAscii`：`false`（默认输出 Unicode 制表符）
- `colorMode`：`'none'`（默认）/ `'auto'` / `'ansi16'` / `'ansi256'` / `'truecolor'` / `'html'`
- `paddingX`：`5` · `paddingY`：`5` · `boxBorderPadding`：`1`
- `theme`：内置主题名或局部覆盖对象 `{ fg, border, line, arrow, accent, bg, corner, junction, palette }`

</details>

---

## CLI 用法

```bash
# 使用内置主题将文件渲染为 SVG
merloom diagram.mmd -o diagram.svg --theme github-dark --curve rounded

# 从 stdin 读取，输出自动检测终端配色的 Unicode 字符画
echo "flowchart LR; A[构建] --> B[部署]" | merloom --format unicode --color auto

# 绑定站点 CSS 变量，不生成 <style> 标签
merloom diagram.mmd \
  --bg "var(--diagram-bg)" --fg "var(--diagram-fg)" \
  --group-fill "var(--diagram-group-fill)" --group-header "var(--diagram-group-hdr)" \
  --palette "var(--chart-1), var(--chart-2), var(--chart-3)" \
  --transparent --style-mode external

# 输出 Layout JSON IR，或带尺寸与诊断信息的完整结果
merloom diagram.mmd --format json
merloom diagram.mmd --detailed
```

<details>
<summary><b>CLI 格式、输入输出约定与退出码</b></summary>

- **输入与输出**：支持位置参数 `[input.mmd]`、省略时读取管道 stdin、显式传 `-` 读 stdin / `-o -` 写 stdout，以及 `--` 处理 `-` 开头的文件名。
- **输出格式（`-f, --format`）**：`svg`（默认）、`unicode`（别名 `utf8`）、`ascii`、`json`（别名 `layout`）。`--detailed` 仅支持 `svg` 格式。
- **终端配色（`--color`）**：`none`（默认）、`auto`（自动检测 TTY、`COLORTERM`、`WT_SESSION`、`TERM`，并遵守 `NO_COLOR`）、`ansi16`、`ansi256`、`truecolor`、`html`。
- **主题与帮助**：`merloom --list-themes`、`merloom --help`、`merloom --version`。
- **退出码**：`0` 成功 · `1` I/O 或图表解析/渲染错误 · `2` 命令行参数无效。

</details>

---

## 性能与包体

测试环境：Node.js v26.14.0（`win32/x64`），独立 WASM 包（复现命令：`node packages/js/test/bench.mjs`、`node packages/js/test/stress-vs-bm.mjs`）：

| 指标 | 结果 |
| :--- | :--- |
| **运行时包体**（`dist/index.js` + `merloom_wasm.wasm`） | **1,117.1 KB raw / 394.8 KB gzip**（未过 `wasm-opt`；CI Release 会额外执行 `wasm-opt -Oz`） |
| **冷启动**（新 Node 进程导入 + 渲染首张流程图 SVG） | **22.3 ms** |
| **持续吞吐**（连续 2,000 次混合图表渲染） | **5,277 图/秒**（总耗时 `379 ms`，堆增长 `+1.3 MB`） |
| **500 节点流程图**（含跨层边与环路） | **30.9 ms** |
| **8 层嵌套子图**（`LR`/`TD` 交替） | **0.74 ms** |
| **60 节点中文终端流程图** | **1.04 ms** |

<details>
<summary><b>预热后各图表渲染耗时（80 次迭代）</b></summary>

| 图表类型 | 平均耗时 | p95 耗时 |
| :--- | ---: | ---: |
| 流程图（10 节点 + `classDef` + 环路） | **0.343 ms** | 0.593 ms |
| 状态图（中文） | **0.149 ms** | 0.217 ms |
| 时序图（中文） | **0.029 ms** | 0.038 ms |
| 类图（UML 关系） | **0.061 ms** | 0.084 ms |
| ER 图（4 实体） | **0.093 ms** | 0.111 ms |
| XYChart（柱线混合） | **0.034 ms** | 0.052 ms |
| 饼图（`showData`） | **0.023 ms** | 0.034 ms |
| 终端 Unicode / ASCII（中文流程图） | **0.038 ms** | 0.050 ms |

</details>

---

## 当前边界、路线图与本地开发

Merloom 当前聚焦于 **7 类核心 Mermaid 图表**（`flowchart`、`state`、`sequence`、`class`、`er`、`xychart`、`pie`）的确定性 SSR、边缘渲染与 CLI 输出。其余图类（`gitGraph`、`mindmap`、`timeline`、`gantt`）、容错解析、原生 Typst WASM 插件与 CLI PNG 导出均记录在 [ROADMAP.md](ROADMAP.md)。

<details>
<summary><b>仓库结构与本地开发命令</b></summary>

```text
merloom/
├── crates/
│   ├── merloom-core/   # 核心解析器、Sugiyama/正交布局、SVG 与 CJK 终端渲染（#![forbid(unsafe_code)]）
│   ├── merloom-wasm/   # 线性内存 WebAssembly 绑定（wasm32-unknown-unknown）
│   └── merloom-cli/    # 独立原生命令行程序（merloom）
├── packages/js/        # ESM + TypeScript 封装包（merloom）
├── docs/assets/        # 由 Merloom 渲染的明暗自适应矢量预览图
└── visual-showcase/    # 单文件离线预览页生成器
```

```bash
# Rust 检查与测试（需要 Rust 1.88+）
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 编译体积优化版 WASM（装有 binaryen 时自动执行 wasm-opt -Oz）
rustup target add wasm32-unknown-unknown
node packages/js/scripts/build-wasm.mjs

# 运行 JS/WASM 一致性与回归测试（node:test）并生成离线预览页
node --test packages/js/test/parity.test.mjs
node visual-showcase/generate.mjs
```

</details>

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
