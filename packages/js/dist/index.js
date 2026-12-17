// Zero-dependency ESM wrapper around `merloom-wasm` (100% drop-in for `beautiful-mermaid`).

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8');

let cachedDefaultWasmUrl = null;
let wasmExports = null;
let initPromise = null;

/** Default bg/fg palette when no colors are specified (zinc light). */
export const DEFAULTS = Object.freeze({
  bg: '#FFFFFF',
  fg: '#27272A',
});

/**
 * All 15 `beautiful-mermaid` built-in themes + `everforest-light` & `everforest-dark`.
 * Mirrors `merloom_core::builtin_themes()`.
 */
export const THEMES = Object.freeze({
  'zinc-light': Object.freeze({ bg: '#FFFFFF', fg: '#27272A' }),
  'zinc-dark': Object.freeze({ bg: '#18181B', fg: '#FAFAFA' }),
  'tokyo-night': Object.freeze({
    bg: '#1a1b26',
    fg: '#a9b1d6',
    line: '#3d59a1',
    accent: '#7aa2f7',
    muted: '#565f89',
  }),
  'tokyo-night-storm': Object.freeze({
    bg: '#24283b',
    fg: '#a9b1d6',
    line: '#3d59a1',
    accent: '#7aa2f7',
    muted: '#565f89',
  }),
  'tokyo-night-light': Object.freeze({
    bg: '#d5d6db',
    fg: '#343b58',
    line: '#34548a',
    accent: '#34548a',
    muted: '#9699a3',
  }),
  'catppuccin-mocha': Object.freeze({
    bg: '#1e1e2e',
    fg: '#cdd6f4',
    line: '#585b70',
    accent: '#cba6f7',
    muted: '#6c7086',
  }),
  'catppuccin-latte': Object.freeze({
    bg: '#eff1f5',
    fg: '#4c4f69',
    line: '#9ca0b0',
    accent: '#8839ef',
    muted: '#9ca0b0',
  }),
  nord: Object.freeze({
    bg: '#2e3440',
    fg: '#d8dee9',
    line: '#4c566a',
    accent: '#88c0d0',
    muted: '#616e88',
  }),
  'nord-light': Object.freeze({
    bg: '#eceff4',
    fg: '#2e3440',
    line: '#aab1c0',
    accent: '#5e81ac',
    muted: '#7b88a1',
  }),
  dracula: Object.freeze({
    bg: '#282a36',
    fg: '#f8f8f2',
    line: '#6272a4',
    accent: '#bd93f9',
    muted: '#6272a4',
  }),
  'github-light': Object.freeze({
    bg: '#ffffff',
    fg: '#1f2328',
    line: '#d1d9e0',
    accent: '#0969da',
    muted: '#59636e',
  }),
  'github-dark': Object.freeze({
    bg: '#0d1117',
    fg: '#e6edf3',
    line: '#3d444d',
    accent: '#4493f8',
    muted: '#9198a1',
  }),
  'solarized-light': Object.freeze({
    bg: '#fdf6e3',
    fg: '#657b83',
    line: '#93a1a1',
    accent: '#268bd2',
    muted: '#93a1a1',
  }),
  'solarized-dark': Object.freeze({
    bg: '#002b36',
    fg: '#839496',
    line: '#586e75',
    accent: '#268bd2',
    muted: '#586e75',
  }),
  'one-dark': Object.freeze({
    bg: '#282c34',
    fg: '#abb2bf',
    line: '#4b5263',
    accent: '#c678dd',
    muted: '#5c6370',
  }),
  'everforest-light': Object.freeze({
    bg: '#fdf6e3',
    fg: '#2f3a3f',
    line: '#7f8b7d',
    accent: '#596d14',
    muted: '#5c6761',
    surface: '#f3ecd8',
    border: '#c5baa0',
  }),
  'everforest-dark': Object.freeze({
    bg: '#272e33',
    fg: '#dfd5be',
    line: '#7a8478',
    accent: '#a7c080',
    muted: '#9da9a0',
    surface: '#2e383c',
    border: '#526067',
  }),
});

/**
 * Structured Mermaid parse / layout / render error preserving source location metadata.
 */
export class MermaidError extends Error {
  /**
   * @param {string} message
   * @param {Record<string, unknown> | undefined} [detail]
   */
  constructor(message, detail = undefined) {
    super(message);
    this.name = 'MermaidError';
    this.kind = typeof detail?.kind === 'string' ? detail.kind : 'render';
    this.line = typeof detail?.line === 'number' ? detail.line : undefined;
    this.column = typeof detail?.column === 'number' ? detail.column : undefined;
    this.snippet = typeof detail?.snippet === 'string' ? detail.snippet : undefined;
    this.header = typeof detail?.header === 'string' ? detail.header : undefined;
    this.detail = detail;
  }
}

/** Alias of `MermaidError` for native Merloom consumers. */
export const MerloomError = MermaidError;

function getNodeBuiltin(specifier) {
  if (typeof process !== 'undefined' && typeof process.getBuiltinModule === 'function') {
    return process.getBuiltinModule(specifier);
  }
  return null;
}

function getNodeFs() {
  return getNodeBuiltin('node:fs');
}

function getNodeUrl() {
  return getNodeBuiltin('node:url');
}

function getDefaultWasmUrl() {
  if (cachedDefaultWasmUrl) return cachedDefaultWasmUrl;
  const metaUrl = import.meta?.url;
  if (typeof metaUrl !== 'string' || !metaUrl) {
    throw new MermaidError(
      'Unable to resolve default merloom_wasm.wasm URL in this runtime. Pass a URL, Response, ArrayBuffer, Uint8Array, or WebAssembly.Module to initWasm().',
    );
  }
  cachedDefaultWasmUrl = new URL('../wasm/merloom_wasm.wasm', metaUrl);
  return cachedDefaultWasmUrl;
}

function resolveWasmUrl(src) {
  if (src instanceof URL) return src;
  const raw = String(src);
  const nodeUrl = getNodeUrl();
  if (nodeUrl && (/^[A-Za-z]:[\\/]/.test(raw) || raw.startsWith('\\\\'))) {
    return nodeUrl.pathToFileURL(raw);
  }
  if (nodeUrl && raw.startsWith('/') && !raw.startsWith('//') && getNodeFs()?.existsSync(raw)) {
    return nodeUrl.pathToFileURL(raw);
  }
  const metaUrl = import.meta?.url;
  if (typeof metaUrl === 'string' && metaUrl) {
    return new URL(raw, metaUrl);
  }
  return new URL(raw);
}

function instantiateBytesSync(bytes) {
  const mod = new WebAssembly.Module(bytes);
  const inst = new WebAssembly.Instance(mod, {});
  wasmExports = inst.exports;
  return wasmExports;
}

function ensureWasmSync() {
  if (wasmExports) return wasmExports;
  const fs = getNodeFs();
  if (!fs) {
    throw new MermaidError(
      'merloom WASM module is not initialized. Call `await initWasm()` before using synchronous APIs in browser or edge runtimes.',
      { kind: 'render', message: 'WASM module not initialized' },
    );
  }
  const bytes = fs.readFileSync(getDefaultWasmUrl());
  return instantiateBytesSync(bytes);
}

async function instantiateFromResponse(resp) {
  if (!resp.ok) {
    throw new MermaidError(
      `Failed to load merloom_wasm.wasm (${resp.status} ${resp.statusText})`,
    );
  }
  if (typeof WebAssembly.instantiateStreaming === 'function') {
    try {
      const { instance } = await WebAssembly.instantiateStreaming(resp.clone(), {});
      wasmExports = instance.exports;
      return;
    } catch {
      // Fall back when Content-Type is not application/wasm.
    }
  }
  const buf = await resp.arrayBuffer();
  const { instance } = await WebAssembly.instantiate(buf, {});
  wasmExports = instance.exports;
}

async function loadWasm(wasmSource) {
  const src = wasmSource === undefined ? getDefaultWasmUrl() : wasmSource;

  if (src instanceof WebAssembly.Module) {
    const inst = await WebAssembly.instantiate(src, {});
    wasmExports = inst.exports;
    return;
  }

  if (src instanceof ArrayBuffer || ArrayBuffer.isView(src)) {
    const bytes = src instanceof ArrayBuffer ? new Uint8Array(src) : src;
    const { instance } = await WebAssembly.instantiate(bytes, {});
    wasmExports = instance.exports;
    return;
  }

  if (typeof Response !== 'undefined' && src instanceof Response) {
    await instantiateFromResponse(src);
    return;
  }

  const url = resolveWasmUrl(src);
  if (url.protocol === 'file:') {
    const fs = getNodeFs();
    if (fs) {
      const bytes = await fs.promises.readFile(url);
      const { instance } = await WebAssembly.instantiate(bytes, {});
      wasmExports = instance.exports;
      return;
    }
  }

  if (typeof fetch !== 'function') {
    throw new MermaidError('Global fetch is unavailable; pass a Uint8Array or ArrayBuffer to initWasm().');
  }
  const resp = await fetch(url);
  await instantiateFromResponse(resp);
}

/**
 * Initialize the WebAssembly module asynchronously (for browsers, Cloudflare Workers, or custom WASM URLs).
 * In Node.js this is optional — synchronous APIs auto-load `wasm/merloom_wasm.wasm` on first call.
 *
 * @param {URL | string | ArrayBuffer | ArrayBufferView | Response | WebAssembly.Module} [wasmSource]
 * @returns {Promise<void>}
 */
export async function initWasm(wasmSource) {
  if (wasmSource === undefined) {
    if (wasmExports) return;
    if (initPromise) return initPromise;
  }

  const prev = initPromise;
  const pending = (async () => {
    if (prev) {
      try {
        await prev;
      } catch {
        // Ignore a previously failed init when explicitly retrying or supplying a new source.
      }
    }
    await loadWasm(wasmSource);
  })();

  initPromise = pending;
  try {
    await pending;
  } catch (err) {
    if (initPromise === pending) {
      initPromise = null;
    }
    throw err;
  }
}

function safeDealloc(exports, ptr, len) {
  if (ptr !== 0 && len > 0) {
    try {
      exports.dealloc(ptr, len);
    } catch {
      // Never mask an earlier WebAssembly.RuntimeError or decode failure.
    }
  }
}

function unpackPointer(packed) {
  const big = typeof packed === 'bigint' ? packed : BigInt(packed);
  const outPtr = Number((big >> 32n) & 0xffffffffn);
  const outLen = Number(big & 0xffffffffn);
  if (outPtr === 0 || outLen === 0) {
    throw new MermaidError('WASM module returned an empty buffer (allocation failure).');
  }
  return { outPtr, outLen };
}

function parseWireJson(text, context) {
  try {
    return JSON.parse(text);
  } catch (err) {
    throw new MermaidError(
      `Invalid JSON envelope from WASM (${context}): ${err instanceof Error ? err.message : String(err)}`,
    );
  }
}

function readEnvelope(exports, packed) {
  const { outPtr, outLen } = unpackPointer(packed);

  let jsonText;
  try {
    const view = new Uint8Array(exports.memory.buffer, outPtr, outLen);
    jsonText = decoder.decode(view);
  } finally {
    safeDealloc(exports, outPtr, outLen);
  }

  const envelope = parseWireJson(jsonText, 'response');
  if (envelope && envelope.ok === true) {
    return envelope.value;
  }
  throw new MermaidError(
    (envelope && typeof envelope.error === 'string' && envelope.error) || 'Mermaid rendering failed',
    envelope?.detail,
  );
}

function readRawEnvelope(exports, packed) {
  const { outPtr, outLen } = unpackPointer(packed);

  let status;
  let text;
  try {
    const view = new Uint8Array(exports.memory.buffer, outPtr, outLen);
    status = view[0];
    text = decoder.decode(view.subarray(1));
  } finally {
    safeDealloc(exports, outPtr, outLen);
  }

  if (status === 0) {
    return text;
  }
  if (status !== 1) {
    throw new MermaidError(`Unexpected WASM raw response status tag: ${status}`);
  }
  const envelope = parseWireJson(text, 'raw error');
  throw new MermaidError(
    (envelope && typeof envelope.error === 'string' && envelope.error) || 'Mermaid rendering failed',
    envelope?.detail,
  );
}

function invokeWasm(fnName, inputStr, readResult) {
  const exports = ensureWasmSync();
  const encoded = encoder.encode(inputStr);
  const inLen = encoded.byteLength;
  const inPtr = inLen > 0 ? exports.alloc(inLen) >>> 0 : 0;

  if (inLen > 0 && inPtr === 0) {
    throw new MermaidError('WASM allocation failed for input buffer.');
  }

  let packed;
  try {
    if (inLen > 0) {
      new Uint8Array(exports.memory.buffer, inPtr, inLen).set(encoded);
    }
    packed = exports[fnName](inPtr, inLen);
  } finally {
    safeDealloc(exports, inPtr, inLen);
  }

  return readResult(exports, packed);
}

function callWasmRaw(fnName, inputStr) {
  return invokeWasm(fnName, inputStr, readRawEnvelope);
}

function callWasm(fnName, inputStr) {
  return invokeWasm(fnName, inputStr, readEnvelope);
}

function callWasmNoArg(fnName) {
  const exports = ensureWasmSync();
  const packed = exports[fnName]();
  return readEnvelope(exports, packed);
}

function stripUndefined(obj) {
  const cleaned = {};
  for (const [key, value] of Object.entries(obj)) {
    if (value !== undefined) {
      cleaned[key] = value;
    }
  }
  return cleaned;
}

function resolveNamedTheme(themeName) {
  if (Object.hasOwn(THEMES, themeName)) {
    return THEMES[themeName];
  }
  const lower = themeName.toLowerCase();
  if (Object.hasOwn(THEMES, lower)) {
    return THEMES[lower];
  }
  throw new MermaidError(
    `Unknown theme '${themeName}'. Available themes: ${Object.keys(THEMES).join(', ')}`,
    { kind: 'render', message: `Unknown theme '${themeName}'` },
  );
}

function normalizeRenderOptions(options) {
  if (!options || typeof options !== 'object') return {};
  const { theme, ...rest } = options;
  const cleaned = stripUndefined(rest);
  if (theme === undefined || theme === null) {
    return cleaned;
  }
  if (typeof theme === 'string') {
    return { ...resolveNamedTheme(theme), ...cleaned };
  }
  throw new MermaidError('Invalid theme option: expected a built-in theme name', {
    kind: 'render',
    message: 'Invalid theme option',
  });
}

function resolveAutoColorMode() {
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    return 'html';
  }
  if (typeof process !== 'undefined' && process?.stdout) {
    if (!process.stdout.isTTY) return 'none';
    const env = process.env ?? {};
    if (env.NO_COLOR !== undefined && env.NO_COLOR !== '') return 'none';
    const ct = (env.COLORTERM || '').toLowerCase();
    if (ct === 'truecolor' || ct === '24bit') return 'truecolor';
    if (env.WT_SESSION !== undefined && env.WT_SESSION !== '') return 'truecolor';
    if ((env.TERM || '').includes('256color')) return 'ansi256';
    return 'ansi16';
  }
  return 'none';
}

function normalizeAsciiOptions(options) {
  if (!options || typeof options !== 'object') return {};
  const out = stripUndefined(options);

  if (out.colorMode === 'auto') {
    out.colorMode = resolveAutoColorMode();
  }

  if (out.theme === null) {
    delete out.theme;
  } else if (typeof out.theme === 'string') {
    const t = resolveNamedTheme(out.theme);
    out.theme = stripUndefined({
      fg: t.fg,
      bg: t.bg,
      border: t.border ?? t.line,
      line: t.line,
      arrow: t.accent ?? t.fg,
      accent: t.accent,
    });
  } else if (out.theme && typeof out.theme === 'object' && !Array.isArray(out.theme)) {
    out.theme = stripUndefined(out.theme);
  } else if (out.theme !== undefined) {
    throw new MermaidError('Invalid ASCII theme option: expected a built-in theme name or theme object', {
      kind: 'render',
      message: 'Invalid ASCII theme option',
    });
  }

  return out;
}

function nonEmptyString(value) {
  return typeof value === 'string' && value.trim().length > 0 ? value : undefined;
}

function sanitizeShikiTheme(theme) {
  if (!theme || typeof theme !== 'object') {
    return {};
  }
  const clean = {};
  if (typeof theme.type === 'string') {
    clean.type = theme.type;
  }
  if (theme.colors && typeof theme.colors === 'object' && !Array.isArray(theme.colors)) {
    const colors = {};
    for (const [k, v] of Object.entries(theme.colors)) {
      const val = nonEmptyString(v);
      if (val !== undefined) {
        colors[k] = val;
      }
    }
    clean.colors = colors;
  }
  if (Array.isArray(theme.tokenColors)) {
    const tokenColors = [];
    for (const tc of theme.tokenColors) {
      if (!tc || typeof tc !== 'object') continue;
      const entry = {};
      if (typeof tc.scope === 'string') {
        entry.scope = tc.scope;
      } else if (Array.isArray(tc.scope)) {
        const scopes = tc.scope.filter((s) => typeof s === 'string');
        if (scopes.length > 0) {
          entry.scope = scopes;
        }
      }
      if (tc.settings && typeof tc.settings === 'object') {
        const fg = nonEmptyString(tc.settings.foreground);
        if (fg !== undefined) {
          entry.settings = { foreground: fg };
        }
      }
      if (entry.scope !== undefined && entry.settings !== undefined) {
        tokenColors.push(entry);
      }
    }
    clean.tokenColors = tokenColors;
  }
  return clean;
}

function assertSourceString(text) {
  if (typeof text !== 'string') {
    throw new MermaidError('Mermaid diagram input must be a string', {
      kind: 'parse',
      line: 1,
      message: 'Mermaid diagram input must be a string',
    });
  }
}

/**
 * Render Mermaid diagram text into a scoped SVG string — synchronously.
 * 100% drop-in compatible with `beautiful-mermaid`'s `renderMermaidSVG`.
 *
 * @param {string} text
 * @param {import('./index.d.ts').RenderOptions} [options]
 * @returns {string}
 */
export function renderMermaidSVG(text, options) {
  assertSourceString(text);
  const payload = JSON.stringify({
    source: text,
    options: normalizeRenderOptions(options),
  });
  return callWasmRaw('render_svg_raw', payload);
}

/**
 * Render Mermaid diagram text into `{ svg, width, height, diagramType, warnings }`.
 *
 * @param {string} text
 * @param {import('./index.d.ts').RenderOptions} [options]
 * @returns {import('./index.d.ts').RenderOutput}
 */
export function renderMermaidSVGDetailed(text, options) {
  assertSourceString(text);
  const payload = JSON.stringify({
    source: text,
    options: normalizeRenderOptions(options),
  });
  return callWasm('render_svg_detailed', payload);
}

/**
 * Render Mermaid diagram text into an SVG string — async wrapper.
 * Automatically invokes `await initWasm()` asynchronously if the WASM module is not yet initialized.
 *
 * @param {string} text
 * @param {import('./index.d.ts').RenderOptions} [options]
 * @returns {Promise<string>}
 */
export async function renderMermaidSVGAsync(text, options) {
  assertSourceString(text);
  if (!wasmExports) {
    await initWasm();
  }
  return renderMermaidSVG(text, options);
}

/** Alias of `renderMermaidSVG` (`beautiful-mermaid` backwards compatibility). */
export const renderMermaidSync = renderMermaidSVG;

/** Alias of `renderMermaidSVGAsync` (`beautiful-mermaid` backwards compatibility). */
export const renderMermaid = renderMermaidSVGAsync;

/**
 * Render Mermaid diagram text to Unicode box-drawing or pure ASCII text — synchronously.
 *
 * @param {string} text
 * @param {import('./index.d.ts').AsciiRenderOptions} [options]
 * @returns {string}
 */
export function renderMermaidASCII(text, options) {
  assertSourceString(text);
  const payload = JSON.stringify({
    source: text,
    options: normalizeAsciiOptions(options),
  });
  return callWasmRaw('render_ascii_raw', payload);
}

/** Alias of `renderMermaidASCII` (`beautiful-mermaid` backwards compatibility). */
export const renderMermaidAscii = renderMermaidASCII;

/**
 * Parse any supported Mermaid diagram into its typed AST.
 *
 * @param {string} text
 * @returns {import('./index.d.ts').Diagram}
 */
export function parseMermaid(text) {
  assertSourceString(text);
  return callWasm('parse_mermaid', text);
}

/**
 * Parse and lay out any supported Mermaid diagram into a deterministic, positioned layout IR.
 *
 * @param {string} text
 * @param {import('./index.d.ts').RenderOptions} [options]
 * @returns {import('./index.d.ts').PositionedDiagram}
 */
export function layoutMermaid(text, options) {
  assertSourceString(text);
  const payload = JSON.stringify({
    source: text,
    options: normalizeRenderOptions(options),
  });
  return callWasm('layout_diagram', payload);
}

/**
 * Extract `DiagramColors` from a Shiki / VS Code theme object.
 * Delegates to Rust WASM when initialized (always in Node.js), with identical pure-JS fallback
 * before `initWasm()` in browsers.
 *
 * @param {import('./index.d.ts').ShikiThemeLike} theme
 * @returns {import('./index.d.ts').DiagramColors}
 */
export function fromShikiTheme(theme) {
  const sanitized = sanitizeShikiTheme(theme);
  if (wasmExports || getNodeFs()) {
    return callWasm('from_shiki_theme', JSON.stringify(sanitized));
  }
  const dark = sanitized.type === 'dark';
  const colors = sanitized.colors ?? {};
  const tokenColors = Array.isArray(sanitized.tokenColors) ? sanitized.tokenColors : [];
  const findToken = (target) => {
    for (const tc of tokenColors) {
      const scope = tc?.scope;
      const hit = Array.isArray(scope) ? scope.includes(target) : scope === target;
      if (hit && tc?.settings?.foreground) return tc.settings.foreground;
    }
    return undefined;
  };
  const out = {
    bg: colors['editor.background'] ?? (dark ? '#1e1e1e' : '#ffffff'),
    fg: colors['editor.foreground'] ?? (dark ? '#d4d4d4' : '#333333'),
  };
  const line = colors['editorLineNumber.foreground'];
  const accent = colors.focusBorder ?? findToken('keyword');
  const muted = findToken('comment') ?? colors['editorLineNumber.foreground'];
  const surface = colors['editor.selectionBackground'];
  const border = colors['editorWidget.border'];
  if (line !== undefined) out.line = line;
  if (accent !== undefined) out.accent = accent;
  if (muted !== undefined) out.muted = muted;
  if (surface !== undefined) out.surface = surface;
  if (border !== undefined) out.border = border;
  return out;
}

/**
 * Fetch the built-in theme palette map directly from the compiled WASM binary.
 *
 * @returns {Record<string, import('./index.d.ts').DiagramColors>}
 */
export function getBuiltinThemes() {
  return callWasmNoArg('builtin_themes');
}
