# Merloom Roadmap

Merloom is designed to stay **lean, deterministic, zero-dependency in JS/WASM, and editorial-grade in visual quality**. Below are high-leverage enhancements inspired by the broader Rust diagramming ecosystem (`merman`, `mmdflux`, `mermaid-rs-renderer`, `frankenmermaid`, `elkr`).

## Already Implemented
- [x] Pure-Rust zero-unsafe core (`merloom-core`) with 7 diagram families (Flowchart, State, Sequence, Class, ER, XYChart, Pie).
- [x] Self-contained Sugiyama layered layout + PAV overlap-free coordinates + 14-shape boundary clipping + orthogonal/rounded routing.
- [x] Selectable SVG edge curve styles (`--curve rounded | linear | basis`).
- [x] Structured layout IR export (`layout_diagram` / `layoutMermaid` / `merloom --format json`).
- [x] Hash-scoped zero-leak SVG CSS (`.mmd-XXXXXXXX`), unique marker IDs, `styleMode: "external"`, and opt-in font imports.
- [x] CJK-first double-width 2D canvas for exact Unicode/ASCII alignment + 5 color modes.
- [x] Adversarial & 500-node deterministic scalability test suite (`crates/merloom-core/tests/robustness.rs`).

## Planned Enhancements
- [ ] **Typst WASM Plugin (`crates/merloom-typst`)**: Thin `wasm32-unknown-unknown` plugin wrapper exposing `merloom` natively inside `.typ` documents via Typst's `#plugin(...)` API.
- [ ] **Optional Raster Export (`--features png` in `merloom-cli`)**: Opt-in PNG/WebP output via `resvg` on the native CLI without adding a single byte to `merloom-core` or `merloom-wasm`.
- [ ] **Error-Recovery Parser Mode**: Best-effort partial rendering with non-fatal `Diagnostic` warnings so a single typo in a markdown post never breaks an entire static site build.
- [ ] **Brandes–Köpf 4-Quadrant Alignment & Cross-Subgraph Port Constraints**: Upgrade `sugiyama.rs` for 50–500+ node dense multi-subgraph architectures while preserving determinism.
- [ ] **Cargo Fuzz & Upstream Fixture Corpus**: Continuous `cargo-fuzz` harness + expanded real-world golden fixture suite across GitHub Actions CI.
- [ ] **Additional Diagram Families**: `gitGraph`, `mindmap`, `timeline`, and `gantt` sharing the same theme tokens and scoped SVG architecture.
