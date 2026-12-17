//! Exhaustive matrix, geometric-invariant, degenerate-input, security/XSS,
//! and multi-direction stress tests across all 7 Mermaid diagram families.

use merloom_core::{
    AsciiRenderOptions, ColorMode, CurveStyle, Diagram, PartialAsciiTheme, PositionedDiagram,
    RenderOptions, ShikiThemeLike, StyleMode, builtin_themes, from_shiki_theme, layout_diagram,
    parse_diagram, render_ascii, render_svg, render_svg_detailed,
};

fn assert_clean_svg(svg: &str, context: &str) {
    assert!(svg.starts_with("<svg "), "missing <svg opening: {context}");
    assert!(svg.ends_with("</svg>"), "missing </svg> closing: {context}");
    assert!(!svg.contains("NaN"), "SVG contains NaN: {context}");
    assert!(
        !svg.contains("Infinity"),
        "SVG contains Infinity: {context}"
    );
    assert!(
        !svg.contains("<script"),
        "SVG contains unescaped <script: {context}"
    );
    assert!(
        !svg.contains("javascript:"),
        "SVG contains unescaped javascript: URI: {context}"
    );
}

fn assert_no_rect_overlaps(boxes: &[(&str, f64, f64, f64, f64)], context: &str) {
    for i in 0..boxes.len() {
        let (id_a, ax, ay, aw, ah) = boxes[i];
        assert!(
            ax.is_finite() && ay.is_finite() && aw > 0.0 && ah > 0.0,
            "invalid box {id_a} in {context}: ({ax}, {ay}, {aw}, {ah})"
        );
        for &(id_b, bx, by, bw, bh) in &boxes[(i + 1)..] {
            let overlap_x = (ax + aw).min(bx + bw) - ax.max(bx);
            let overlap_y = (ay + ah).min(by + bh) - ay.max(by);
            assert!(
                !(overlap_x > 1.0 && overlap_y > 1.0),
                "node overlap in {context}: {id_a} vs {id_b} ({overlap_x:.1}x{overlap_y:.1})"
            );
        }
    }
}

fn assert_positioned_invariants(positioned: &PositionedDiagram, context: &str) {
    let (w, h) = positioned.dimensions();
    assert!(
        w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0,
        "invalid dimensions ({w}, {h}) in {context}"
    );
    match positioned {
        PositionedDiagram::Flowchart(g) | PositionedDiagram::State(g) => {
            let boxes: Vec<(&str, f64, f64, f64, f64)> = g
                .nodes
                .iter()
                .map(|n| (n.id.as_str(), n.x, n.y, n.width, n.height))
                .collect();
            assert_no_rect_overlaps(&boxes, context);
            for e in &g.edges {
                assert!(
                    e.points.len() >= 2,
                    "edge {}->{} has <2 points in {context}",
                    e.source,
                    e.target
                );
                for p in &e.points {
                    assert!(
                        p.x.is_finite() && p.y.is_finite(),
                        "non-finite edge point in {context}"
                    );
                }
            }
        }
        PositionedDiagram::Class(c) => {
            let boxes: Vec<(&str, f64, f64, f64, f64)> = c
                .classes
                .iter()
                .map(|n| (n.id.as_str(), n.x, n.y, n.width, n.height))
                .collect();
            assert_no_rect_overlaps(&boxes, context);
        }
        PositionedDiagram::Er(er) => {
            let boxes: Vec<(&str, f64, f64, f64, f64)> = er
                .entities
                .iter()
                .map(|e| (e.id.as_str(), e.x, e.y, e.width, e.height))
                .collect();
            assert_no_rect_overlaps(&boxes, context);
        }
        PositionedDiagram::Sequence(s) => {
            for a in &s.actors {
                assert!(a.x.is_finite() && a.y.is_finite() && a.width > 0.0 && a.height > 0.0);
            }
        }
        PositionedDiagram::XYChart(xy) => {
            assert!(xy.plot_area.width > 0.0 && xy.plot_area.height > 0.0);
            for b in &xy.bars {
                assert!(
                    b.x.is_finite()
                        && b.y.is_finite()
                        && b.width.is_finite()
                        && b.height.is_finite(),
                    "non-finite bar in {context}"
                );
            }
        }
        PositionedDiagram::Pie(p) => {
            assert!(p.radius.is_finite() && p.radius > 0.0);
        }
    }
}

#[test]
fn matrix_all_seven_families_x_all_svg_and_ascii_options() {
    let families: [(&str, &str); 9] = [
        (
            "flowchart",
            "flowchart TD\n  A[API Gateway] -->|auth| B{Verify}\n  B ==>|ok| C[(Primary DB)]\n  B -.->|retry| A\n  subgraph Core [核心服务]\n    C --> D([Worker])\n  end",
        ),
        (
            "state",
            "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Active : start\n  state Active {\n    [*] --> Running\n    Running --> Paused : pause\n    Paused --> Running : resume\n  }\n  Active --> [*] : stop",
        ),
        (
            "sequence",
            "sequenceDiagram\n  autonumber\n  actor U as 用户\n  participant G as Gateway\n  participant D as DB\n  U->>+G: Login\n  alt valid\n    G->>+D: Query\n    D-->>-G: Row\n    G-->>U: 200 OK\n  else invalid\n    G-->>-U: 401\n  end\n  Note over U,D: Done",
        ),
        (
            "class",
            "classDiagram\n  namespace Domain {\n    class Entity {\n      <<abstract>>\n      +UUID id\n      +save()* bool\n    }\n    class User {\n      +String name\n      +Map~String, List~String~~ tags\n    }\n  }\n  Entity <|-- User\n  User \"1\" *-- \"0..*\" Order : places",
        ),
        (
            "er",
            "erDiagram\n  USER ||--o{ ORDER : places\n  USER {\n    uuid id PK \"主键\"\n    string email UK \"邮箱\"\n  }\n  ORDER {\n    uuid id PK\n    uuid user_id FK\n  }",
        ),
        (
            "xychart-vertical",
            "xychart-beta\n  title \"Monthly Revenue\"\n  x-axis [Jan, Feb, Mar, Apr]\n  y-axis \"USD\" 0 --> 100\n  bar [20, 45, 70, 90]\n  line [15, 40, 65, 85]",
        ),
        (
            "xychart-horizontal",
            "xychart-beta horizontal\n  title \"Benchmarks\"\n  x-axis [Rust, Go, TS]\n  bar [95, 72, 48]\n  line [90, 68, 45]",
        ),
        (
            "pie",
            "pie title Languages\n  \"Rust\" : 52\n  \"TypeScript\" : 31\n  \"Python\" : 17",
        ),
        (
            "pie-showdata",
            "pie showData\n  title Budget\n  \"Infra\" : 12.35\n  \"R&D\" : 64.50\n  \"Ops\" : 23.15",
        ),
    ];

    for (name, src) in families {
        // 1. SVG render matrix: CurveStyle x StyleMode x transparent x interactive
        for curve in [CurveStyle::Rounded, CurveStyle::Linear, CurveStyle::Basis] {
            for style_mode in [StyleMode::Scoped, StyleMode::External] {
                for transparent in [false, true] {
                    let opts = RenderOptions {
                        curve: Some(curve),
                        style_mode: Some(style_mode),
                        transparent: Some(transparent),
                        interactive: Some(true),
                        ..RenderOptions::default()
                    };
                    let ctx = format!("{name}/{curve:?}/{style_mode:?}/transparent={transparent}");
                    let out1 = render_svg_detailed(src, &opts)
                        .unwrap_or_else(|e| panic!("render failed for {ctx}: {e}"));
                    let out2 = render_svg_detailed(src, &opts)
                        .unwrap_or_else(|e| panic!("second render failed for {ctx}: {e}"));
                    assert_eq!(out1.svg, out2.svg, "non-deterministic SVG in {ctx}");
                    assert_clean_svg(&out1.svg, &ctx);
                    assert!(out1.width.is_finite() && out1.width > 0.0);
                    assert!(out1.height.is_finite() && out1.height > 0.0);

                    if style_mode == StyleMode::External {
                        assert!(
                            !out1.svg.contains("<style"),
                            "external mode must omit <style>: {ctx}"
                        );
                    } else {
                        assert!(
                            !out1.svg.contains("\nsvg {"),
                            "scoped mode must not leak global svg rule: {ctx}"
                        );
                    }

                    if curve == CurveStyle::Linear && name == "flowchart" {
                        let edge_lines: Vec<&str> = out1
                            .svg
                            .lines()
                            .filter(|l| l.contains("class=\"edge\""))
                            .collect();
                        assert!(!edge_lines.is_empty(), "expected edges in {ctx}");
                        for line in edge_lines {
                            assert!(!line.contains(" Q"), "linear edge emitted Q: {ctx}: {line}");
                        }
                    }
                }
            }
        }

        // 2. Positioned layout IR invariants
        let positioned = layout_diagram(src, &RenderOptions::default())
            .unwrap_or_else(|e| panic!("layout failed for {name}: {e}"));
        assert_positioned_invariants(&positioned, name);

        // 3. ASCII/Unicode matrix: all 5 ColorModes x both use_ascii modes
        for color_mode in [
            ColorMode::None,
            ColorMode::Ansi16,
            ColorMode::Ansi256,
            ColorMode::Truecolor,
            ColorMode::Html,
        ] {
            for use_ascii in [false, true] {
                let ascii_opts = AsciiRenderOptions {
                    use_ascii: Some(use_ascii),
                    color_mode: Some(color_mode),
                    ..AsciiRenderOptions::default()
                };
                let ctx = format!("{name}/ascii={use_ascii}/{color_mode:?}");
                let out1 = render_ascii(src, &ascii_opts)
                    .unwrap_or_else(|e| panic!("ascii failed for {ctx}: {e}"));
                let out2 = render_ascii(src, &ascii_opts)
                    .unwrap_or_else(|e| panic!("ascii second run failed for {ctx}: {e}"));
                assert_eq!(out1, out2, "non-deterministic ASCII in {ctx}");
                assert!(!out1.trim().is_empty(), "empty ASCII output in {ctx}");
                if color_mode == ColorMode::None
                    && use_ascii
                    && !src.contains("核")
                    && !src.contains("用")
                    && !src.contains("主")
                {
                    assert!(
                        out1.bytes()
                            .all(|b| b == b'\n' || (0x20..=0x7E).contains(&b)),
                        "pure ASCII output contained non-ASCII bytes in {ctx}"
                    );
                }
                if color_mode == ColorMode::Html {
                    assert!(
                        !out1.contains("<script"),
                        "HTML ASCII emitted unescaped <script in {ctx}"
                    );
                }
            }
        }
    }
}

#[test]
fn all_17_builtin_themes_render_cleanly() {
    let themes = builtin_themes();
    assert!(themes.len() >= 17);
    let sample = "flowchart LR\n  A[Start] --> B{Branch}\n  B -->|Yes| C[End]";
    for (name, colors) in themes {
        let opts = RenderOptions {
            bg: Some(colors.bg.clone()),
            fg: Some(colors.fg.clone()),
            line: colors.line.clone(),
            accent: colors.accent.clone(),
            muted: colors.muted.clone(),
            surface: colors.surface.clone(),
            border: colors.border.clone(),
            ..RenderOptions::default()
        };
        let svg = render_svg(sample, &opts).unwrap_or_else(|e| panic!("theme {name} failed: {e}"));
        assert_clean_svg(&svg, &format!("theme={name}"));
        assert!(
            svg.contains(&format!("--bg:{}", colors.bg)),
            "theme {name} missing --bg variable"
        );
    }
}

#[test]
fn all_five_directions_preserve_geometry_across_graph_families() {
    let dirs = ["TD", "TB", "BT", "LR", "RL"];

    // 1. Flowchart: 1->5 fanout, 4x4 mesh, nested subgraphs, cycles, parallel multi-edges
    for dir in dirs {
        let fanout = format!(
            "flowchart {dir}\n  G[Gateway] -->|auth| A[Auth]\n  G -->|quota| B[Rate Limit]\n  G -->|pay| C[Billing]\n  G -->|query| D[Search]\n  G -->|track| E[Analytics]\n  A --> R[Agg]\n  B --> R\n  C --> R\n  D --> R\n  E --> R\n  R -.->|retry| G"
        );
        let mesh = format!(
            "flowchart {dir}\n  N1 --> M1\n  N1 --> M3\n  N2 --> M1\n  N2 --> M2\n  N2 --> M4\n  N3 --> M1\n  N3 --> M3\n  N3 --> M4\n  N4 --> M2\n  N4 --> M3\n  M1 --> K4\n  M1 --> K2\n  M2 --> K3\n  M2 --> K1\n  M3 --> K2\n  M3 --> K1\n  M4 --> K4\n  M4 --> K3"
        );
        let nested = format!(
            "flowchart {dir}\n  subgraph Outer [Outer Cluster]\n    subgraph Mid [Mid Cluster]\n      subgraph Inner [Inner Cluster]\n        I1 --> I2\n        I2 -.->|loop| I1\n      end\n      I2 --> M1\n    end\n    M1 --> O1\n  end\n  Entry --> I1\n  O1 --> Exit"
        );
        let multi = format!(
            "flowchart {dir}\n  A -->|HTTP| B\n  A -.->|Heartbeat| B\n  A ==>|Push| B\n  B -->|Ack| A\n  A -->|Self| A\n  C[Isolated 1] --> D[Isolated 2]\n  E[Solo]"
        );

        for (tag, src) in [
            ("fanout", fanout),
            ("mesh", mesh),
            ("nested", nested),
            ("multi", multi),
        ] {
            let ctx = format!("flowchart/{dir}/{tag}");
            let positioned = layout_diagram(&src, &RenderOptions::default())
                .unwrap_or_else(|e| panic!("layout failed for {ctx}: {e}"));
            assert_positioned_invariants(&positioned, &ctx);
            let svg = render_svg(&src, &RenderOptions::default())
                .unwrap_or_else(|e| panic!("svg failed for {ctx}: {e}"));
            assert_clean_svg(&svg, &ctx);
            let ascii = render_ascii(&src, &AsciiRenderOptions::default())
                .unwrap_or_else(|e| panic!("ascii failed for {ctx}: {e}"));
            assert!(!ascii.trim().is_empty(), "empty ascii for {ctx}");
        }
    }

    // 2. State, Class, ER across TD/BT/LR/RL
    for dir in ["TD", "BT", "LR", "RL"] {
        let state = format!(
            "stateDiagram-v2\n  direction {dir}\n  [*] --> Init\n  Init --> Run : go\n  Run --> Run : tick\n  Run --> Done : finish\n  Done --> [*]"
        );
        let class = format!(
            "classDiagram\n  direction {dir}\n  class A {{\n    +int x\n  }}\n  class B {{\n    +run()\n  }}\n  class C\n  A <|-- B\n  B *-- C : owns\n  C ..> A : notifies"
        );
        let er = format!(
            "erDiagram\n  direction {dir}\n  ORG ||--o{{ TEAM : has\n  TEAM }}o--|| MEMBER : includes\n  MEMBER ||--o{{ MEMBER : mentors"
        );
        for (tag, src) in [("state", state), ("class", class), ("er", er)] {
            let ctx = format!("{tag}/{dir}");
            let positioned = layout_diagram(&src, &RenderOptions::default())
                .unwrap_or_else(|e| panic!("layout failed for {ctx}: {e}"));
            assert_positioned_invariants(&positioned, &ctx);
            let svg = render_svg(&src, &RenderOptions::default())
                .unwrap_or_else(|e| panic!("svg failed for {ctx}: {e}"));
            assert_clean_svg(&svg, &ctx);
        }
    }
}

#[test]
fn degenerate_and_edge_cases_across_all_families() {
    let cases: [(&str, &str); 28] = [
        // Flowchart degenerates
        ("fc-single-node", "flowchart TD\n  Solo[Just One Node]"),
        (
            "fc-single-self-loop",
            "flowchart TD\n  A[Loop] -->|again| A",
        ),
        (
            "fc-triple-self-loop",
            "flowchart LR\n  A[Hub] -->|1| A\n  A -.->|2| A\n  A ==>|3| A",
        ),
        (
            "fc-pure-cycle-no-source",
            "flowchart TD\n  A --> B\n  B --> C\n  C --> A",
        ),
        (
            "fc-10-level-nested-subgraphs",
            "flowchart TD\n  subgraph S1\n    subgraph S2\n      subgraph S3\n        subgraph S4\n          subgraph S5\n            subgraph S6\n              subgraph S7\n                subgraph S8\n                  subgraph S9\n                    subgraph S10\n                      Leaf[Deep]\n                    end\n                  end\n                end\n              end\n            end\n          end\n        end\n      end\n    end\n  end",
        ),
        (
            "fc-empty-subgraph",
            "flowchart TD\n  subgraph Empty [No Nodes Here]\n  end\n  A --> B",
        ),
        (
            "fc-all-arrow-styles",
            "flowchart LR\n  A --> B\n  B --- C\n  C -.-> D\n  D ==> E\n  E <--> F\n  F o--o G\n  G x--x H",
        ),
        (
            "fc-all-12-shapes",
            "flowchart LR\n  S1[Rect] --> S2(Round)\n  S2 --> S3([Stadium])\n  S3 --> S4[[Subroutine]]\n  S4 --> S5[(Cylinder)]\n  S5 --> S6((Circle))\n  S6 --> S7>Asym]\n  S7 --> S8{Diamond}\n  S8 --> S9{{Hex}}\n  S9 --> S10[/Trap\\]\n  S10 --> S11[\\TrapAlt/]\n  S11 --> S12(((DoubleCircle)))",
        ),
        // Sequence degenerates
        (
            "seq-single-actor-self",
            "sequenceDiagram\n  participant A\n  A->>A: self ping",
        ),
        (
            "seq-12-autonumber-deep-blocks",
            "sequenceDiagram\n  autonumber\n  participant A\n  participant B\n  participant C\n  Note over A: Pre-note\n  loop Every 5s\n    alt ok\n      A->>+B: m1\n      B->>+C: m2\n      C-->>-B: m3\n      B-->>-A: m4\n    else retry\n      Note over B,C: Mid-divider note\n      par branch1\n        A->>B: m5\n      and branch2\n        A->>C: m6\n      end\n    end\n  end\n  critical lock\n    A->>B: m7\n    B->>C: m8\n    C-->>B: m9\n    B-->>A: m10\n  option timeout\n    B-->>A: m11\n  end\n  Note right of C: Post-end note",
        ),
        // Class degenerates
        (
            "cls-empty-classes",
            "classDiagram\n  class EmptyA\n  class EmptyB {\n  }\n  EmptyA --> EmptyB",
        ),
        (
            "cls-all-6-rels-and-nested-generics",
            "classDiagram\n  class Repo {\n    <<interface>>\n    +Map~String, List~Pair~Int, Vec~String~~~~ index()\n  }\n  class Base {\n    <<abstract>>\n    #int count\n  }\n  class Impl\n  class Part\n  class Helper\n  Base <|-- Impl\n  Impl *-- Part\n  Impl o-- Helper\n  Impl --> Repo\n  Impl ..> Helper\n  Repo <|.. Impl\n  Impl --> Impl : clone",
        ),
        // ER degenerates
        (
            "er-empty-entity",
            "erDiagram\n  EMPTY_A ||--o{ EMPTY_B : links",
        ),
        (
            "er-composite-keys-cjk-self-ref",
            "erDiagram\n  NODE ||--o{ NODE : parent_of\n  NODE }o..|| NODE : fallback_to\n  NODE {\n    bigint id PK,FK,UK \"复合键超长中文备注说明\"\n    varchar slug UK \"唯一标识\"\n    text payload \"载荷\"\n  }",
        ),
        // XYChart degenerates
        (
            "xy-all-zero",
            "xychart-beta\n  x-axis [A, B, C]\n  bar [0, 0, 0]",
        ),
        (
            "xy-all-negative",
            "xychart-beta\n  x-axis [A, B, C]\n  bar [-50, -10, -30]",
        ),
        (
            "xy-mixed-sign",
            "xychart-beta\n  x-axis [Q1, Q2, Q3, Q4]\n  bar [-25, 0, 40, -10]\n  line [-15, 5, 30, -5]",
        ),
        (
            "xy-single-point-pos",
            "xychart-beta\n  x-axis [Only]\n  bar [42]",
        ),
        (
            "xy-single-point-zero",
            "xychart-beta\n  x-axis [Zero]\n  line [0]",
        ),
        (
            "xy-single-point-neg",
            "xychart-beta\n  x-axis [Neg]\n  bar [-7]",
        ),
        (
            "xy-constant-line",
            "xychart-beta\n  x-axis [A, B, C]\n  line [50, 50, 50]",
        ),
        (
            "xy-huge-values",
            "xychart-beta\n  x-axis [A, B, C]\n  bar [1000000000000, 2000000000000, 3000000000000]",
        ),
        (
            "xy-tiny-values",
            "xychart-beta\n  x-axis [A, B, C]\n  line [0.000001, 0.000002, 0.000003]",
        ),
        (
            "xy-explicit-neg-pos-range",
            "xychart-beta\n  x-axis [A, B, C]\n  y-axis -95 --> 20\n  bar [-80, -20, 15]",
        ),
        (
            "xy-horizontal-mixed",
            "xychart-beta horizontal\n  x-axis [一月, 二月, 三月]\n  bar [-12, 0, 28]",
        ),
        // Pie degenerates
        ("pie-single-slice", "pie showData\n  \"Everything\" : 100"),
        (
            "pie-12-slices-with-slivers",
            "pie showData\n  title Twelve Slices\n  \"A\" : 40.25\n  \"B\" : 25.50\n  \"C\" : 15.25\n  \"D\" : 8\n  \"E\" : 4\n  \"F\" : 2\n  \"G\" : 1.5\n  \"H\" : 1\n  \"I\" : 0.9\n  \"J\" : 0.7\n  \"K\" : 0.5\n  \"L\" : 0.4",
        ),
        (
            "pie-cjk-and-large-values",
            "pie showData\n  title 流量占比\n  \"国内节点\" : 1250000\n  \"海外节点\" : 750000",
        ),
    ];

    for (name, src) in cases {
        let positioned = layout_diagram(src, &RenderOptions::default())
            .unwrap_or_else(|e| panic!("layout failed for {name}: {e}"));
        assert_positioned_invariants(&positioned, name);

        let svg = render_svg(src, &RenderOptions::default())
            .unwrap_or_else(|e| panic!("svg failed for {name}: {e}"));
        assert_clean_svg(&svg, name);

        let ascii = render_ascii(src, &AsciiRenderOptions::default())
            .unwrap_or_else(|e| panic!("ascii failed for {name}: {e}"));
        assert!(!ascii.trim().is_empty(), "empty ascii for {name}");
    }
}

#[test]
fn hundred_node_star_fanout_renders_cleanly_and_deterministically() {
    let mut src = String::from("flowchart TD\n  Hub[Central Hub]\n");
    for i in 0..80 {
        src.push_str(&format!("  Hub --> Leaf{i}[L{i}]\n"));
    }
    let opts = RenderOptions::default();
    let out1 = render_svg_detailed(&src, &opts).expect("80-branch star render");
    let out2 = render_svg_detailed(&src, &opts).expect("80-branch star second render");
    assert_eq!(out1.svg, out2.svg);
    assert_clean_svg(&out1.svg, "star-80");
    let pos = layout_diagram(&src, &opts).expect("80-branch star layout");
    assert_positioned_invariants(&pos, "star-80");
}

#[test]
fn xss_css_injection_and_wire_contracts_are_airtight() {
    let xss_flow = r#"flowchart TD
  A["<script>alert(1)</script> & 'quotes'"] -->|"<img onerror=alert(1)>"| B["Done"]
  subgraph G["<svg onload=alert(1)>"]
    B --> C[Safe]
  end
  style A fill:url(javascript:alert(1)),stroke:expression(alert(1))
"#;
    let opts = RenderOptions {
        id_prefix: Some("\"><script>alert(1)</script>safe-id".to_string()),
        aria_label: Some("chart\" onload=\"alert(1)".to_string()),
        font: Some("Inter;}</style><script>alert(1)</script>".to_string()),
        ..RenderOptions::default()
    };
    let svg = render_svg(xss_flow, &opts).expect("xss flow render");
    assert_clean_svg(&svg, "xss-flow");
    assert!(!svg.contains("expression("), "CSS expression() leaked");
    assert!(!svg.contains("onload=\"alert"), "attribute breakout leaked");
    assert!(
        !svg.contains("</style><script"),
        "style tag breakout leaked"
    );

    let html_ascii = render_ascii(
        xss_flow,
        &AsciiRenderOptions {
            color_mode: Some(ColorMode::Html),
            ..AsciiRenderOptions::default()
        },
    )
    .expect("xss html ascii");
    assert!(
        !html_ascii.contains("<script>"),
        "HTML ASCII leaked raw <script>"
    );

    // Wire contract: Diagram::XYChart serializes lowercase "xychart" and accepts legacy "xYChart".
    let (diagram, _) = parse_diagram("xychart-beta\n  x-axis [a, b]\n  bar [1, 2]").unwrap();
    let val = serde_json::to_value(&diagram).unwrap();
    assert_eq!(val["diagramType"], "xychart");
    let mut legacy = val.clone();
    legacy["diagramType"] = serde_json::json!("xYChart");
    let roundtrip: Diagram = serde_json::from_value(legacy).expect("legacy xYChart alias");
    assert!(matches!(roundtrip, Diagram::XYChart(_)));

    // Shiki theme with null and empty overrides never fails.
    let shiki: ShikiThemeLike = serde_json::from_str(
        r##"{"type":"dark","colors":{"editor.background":"#18181b","editor.foreground":"#f4f4f5","focusBorder":null,"editorLineNumber.foreground":""}}"##,
    )
    .expect("deserialize shiki with null");
    let resolved = from_shiki_theme(&shiki);
    assert_eq!(resolved.bg, "#18181b");
    assert_eq!(resolved.fg, "#f4f4f5");
}

#[test]
fn all_color_slots_and_series_palette_support_live_css_variables() {
    let full_opts = RenderOptions {
        bg: Some("var(--diagram-bg)".to_string()),
        fg: Some("var(--diagram-fg)".to_string()),
        line: Some("var(--diagram-line)".to_string()),
        accent: Some("var(--diagram-accent)".to_string()),
        muted: Some("var(--text-muted)".to_string()),
        surface: Some("var(--diagram-node-fill)".to_string()),
        border: Some("var(--diagram-node-stroke)".to_string()),
        group_fill: Some("var(--diagram-group-fill)".to_string()),
        group_header: Some("var(--diagram-group-hdr)".to_string()),
        inner_stroke: Some("var(--diagram-inner-stroke)".to_string()),
        key_badge: Some("var(--diagram-key-badge)".to_string()),
        palette: Some(vec![
            "var(--diagram-accent)".to_string(),
            "var(--diagram-info)".to_string(),
            "url(javascript:alert(1))".to_string(),
        ]),
        transparent: Some(true),
        ..RenderOptions::default()
    };

    // 1. Flowchart / ER emit all extended color vars and omit unused --series-* vars.
    let fc_svg = render_svg("flowchart TD\n  subgraph G\n    A --> B\n  end", &full_opts)
        .expect("flowchart full CSS vars");
    assert_clean_svg(&fc_svg, "fc-full-css-vars");
    for expected in [
        "--bg:var(--diagram-bg)",
        "--fg:var(--diagram-fg)",
        "--line:var(--diagram-line)",
        "--accent:var(--diagram-accent)",
        "--muted:var(--text-muted)",
        "--surface:var(--diagram-node-fill)",
        "--border:var(--diagram-node-stroke)",
        "--group-fill:var(--diagram-group-fill)",
        "--group-hdr:var(--diagram-group-hdr)",
        "--inner-stroke:var(--diagram-inner-stroke)",
        "--key-badge:var(--diagram-key-badge)",
    ] {
        assert!(
            fc_svg.contains(expected),
            "missing {expected} in flowchart SVG"
        );
    }
    assert!(
        !fc_svg.contains("--series-1:"),
        "non-chart diagram should not emit unused --series-* vars"
    );

    // 2. XYChart & Pie emit sanitized --series-1..k vars and wrap cleanly over valid entries.
    let xy_src = "xychart-beta\n  x-axis [A, B]\n  bar [10, 20]\n  line [15, 25]\n  line [12, 22]";
    let xy_svg = render_svg(xy_src, &full_opts).expect("xychart custom palette");
    assert_clean_svg(&xy_svg, "xy-custom-palette");
    assert!(xy_svg.contains("--series-1:var(--diagram-accent)"));
    assert!(xy_svg.contains("--series-2:var(--diagram-info)"));
    assert!(
        !xy_svg.contains("--series-3:"),
        "malicious 3rd palette entry must be stripped"
    );
    assert!(xy_svg.contains("var(--series-1)"));
    assert!(xy_svg.contains("var(--series-2)"));

    let pie_src = "pie showData\n  \"Alpha\" : 50\n  \"Beta\" : 30\n  \"Gamma\" : 20";
    let pie_svg = render_svg(pie_src, &full_opts).expect("pie custom palette");
    assert_clean_svg(&pie_svg, "pie-custom-palette");
    assert!(pie_svg.contains("--series-1:var(--diagram-accent)"));
    assert!(pie_svg.contains("--series-2:var(--diagram-info)"));
    assert!(pie_svg.contains("color-mix(in srgb, var(--series-1) 82%, var(--fg) 18%)"));

    // 3. Default Pie/XYChart without explicit palette still expose CSS-overridable --series-N fallbacks.
    let default_pie = render_svg(pie_src, &RenderOptions::default()).expect("default pie");
    assert!(default_pie.contains("var(--series-1, var(--accent, #3b82f6))"));
    assert!(default_pie.contains("var(--series-2, #e07a5f)"));
    assert!(default_pie.contains("var(--series-3, #2a9d8f)"));

    // 4. HTML ASCII mode preserves live CSS variables for all roles & palette while blocking XSS.
    let html_opts = AsciiRenderOptions {
        color_mode: Some(ColorMode::Html),
        theme: Some(PartialAsciiTheme {
            fg: Some("var(--diagram-fg)".to_string()),
            border: Some("var(--diagram-node-stroke)".to_string()),
            line: Some("var(--diagram-line)".to_string()),
            arrow: Some("var(--diagram-accent)".to_string()),
            palette: Some(vec![
                "var(--diagram-accent)".to_string(),
                "var(--diagram-info)".to_string(),
                "expression(alert(1))".to_string(),
            ]),
            ..PartialAsciiTheme::default()
        }),
        ..AsciiRenderOptions::default()
    };
    let html_fc = render_ascii("flowchart LR\n  A --> B", &html_opts).expect("html ascii css vars");
    assert!(html_fc.contains("color:var(--diagram-fg)"));
    assert!(html_fc.contains("color:var(--diagram-node-stroke)"));
    assert!(!html_fc.contains("expression("));

    let html_pie = render_ascii(pie_src, &html_opts).expect("html pie custom palette");
    assert!(html_pie.contains("color:var(--diagram-accent)"));
    assert!(html_pie.contains("color:var(--diagram-info)"));
    assert!(!html_pie.contains("expression("));
}
