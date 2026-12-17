//! Robustness, determinism, adversarial-input fuzzing, curve-style, layout-JSON,
//! and large-graph scalability tests for `merloom-core`.

use merloom_core::{
    AsciiRenderOptions, ColorMode, CurveStyle, PositionedDiagram, RenderOptions, layout_diagram,
    parse_diagram, render_ascii, render_svg, render_svg_detailed,
};

#[test]
fn adversarial_and_malformed_inputs_never_panic() {
    let corpus = [
        "",
        "   \n\t\r\n  ",
        "%% just a comment",
        "\u{FEFF}---\ntitle: frontmatter\n---\n",
        "flowchart",
        "flowchart TD\n",
        "flowchart TD\n  A[unterminated label",
        "flowchart TD\n  A(((broken",
        "flowchart TD\n  subgraph\n  end\n  end\n  end",
        "flowchart TD\n  A --> --> --> B",
        "flowchart TD\n  classDef x ;;;{{{}}}<<>>",
        "flowchart TD\n  A[\"<script>alert(1)</script> & 'quotes'\"] --> B[🦀🔥中日本語Кириллица]",
        "flowchart TD\n  A[a\0b] --> B[c\u{200B}\u{FE0F}d]",
        "stateDiagram-v2\n  [*] --> [*]",
        "stateDiagram-v2\n  state s {\n  state s2 {\n  state s3 {\n  A --> B",
        "sequenceDiagram\n  loop\n  alt\n  else\n  end\n  end\n  end\n  Note over : empty",
        "classDiagram\n  class A {\n  }\n  A <|--",
        "erDiagram\n  A ||--o{",
        "erDiagram\n  A { int id PK,FK \"unterminated }",
        "xychart-beta\n  bar []\n  line [NaN, inf, -inf]",
        "xychart-beta\n  x-axis [a, b]\n  y-axis 10 --> 10\n  bar [0, 0]",
        "pie\n  \"Zero\" : 0\n  \"Neg\" : -5",
        "pie showData\n  \"OnlyOne\" : 100",
        "unknownDiagram\n  foo --> bar",
    ];

    let svg_opts = RenderOptions::default();
    let ascii_opts = AsciiRenderOptions {
        color_mode: Some(ColorMode::Html),
        ..AsciiRenderOptions::default()
    };

    for input in corpus {
        let _ = parse_diagram(input);
        let _ = layout_diagram(input, &svg_opts);
        if let Ok(svg) = render_svg(input, &svg_opts) {
            assert!(
                !svg.contains("NaN"),
                "SVG contained NaN for input: {input:?}"
            );
            assert!(
                !svg.contains("Infinity"),
                "SVG contained Infinity for input: {input:?}"
            );
            assert!(
                !svg.contains("<script>"),
                "SVG failed to escape <script> for input: {input:?}"
            );
        }
        let _ = render_ascii(input, &ascii_opts);
    }
}

#[test]
fn large_500_node_graph_layouts_and_renders_deterministically_without_stack_overflow() {
    let mut src = String::from("flowchart TD\n");
    for i in 0..500 {
        src.push_str(&format!("  N{i}[Node {i}]\n"));
        if i > 0 {
            src.push_str(&format!("  N{} --> N{i}\n", i - 1));
        }
        if i >= 5 && i % 25 == 0 {
            // Add cross-layer shortcuts and periodic back-edges (cycles).
            src.push_str(&format!("  N{} --> N{i}\n", i - 5));
            src.push_str(&format!("  N{i} -.-> N{}\n", i - 4));
        }
    }

    let opts = RenderOptions::default();
    let out1 = render_svg_detailed(&src, &opts).expect("500-node render succeeds");
    let out2 = render_svg_detailed(&src, &opts).expect("500-node second render succeeds");

    assert_eq!(
        out1.svg, out2.svg,
        "output must be byte-for-byte deterministic"
    );
    assert!(out1.width.is_finite() && out1.width > 100.0);
    assert!(out1.height.is_finite() && out1.height > 1000.0);
    assert!(!out1.svg.contains("NaN"));
    assert!(!out1.svg.contains("Infinity"));

    let layout = layout_diagram(&src, &opts).expect("500-node layout IR succeeds");
    let PositionedDiagram::Flowchart(g) = layout else {
        panic!("expected Flowchart positioned IR");
    };
    assert_eq!(g.nodes.len(), 500);
    assert!(g.edges.len() > 500);
}

#[test]
fn layout_diagram_ir_and_curve_styles_work_across_diagram_types() {
    let flow = "flowchart LR\n  A[Start] --> B{Check}\n  B -->|Yes| C[Done]\n  B -->|No| A";
    for curve in [CurveStyle::Rounded, CurveStyle::Linear, CurveStyle::Basis] {
        let opts = RenderOptions {
            curve: Some(curve),
            ..RenderOptions::default()
        };
        let svg = render_svg(flow, &opts).expect("render with curve style");
        assert!(svg.starts_with("<svg "));
        match curve {
            CurveStyle::Linear => {
                // Edge paths should not emit rounded Q commands when linear is selected.
                let edge_lines: Vec<&str> = svg
                    .lines()
                    .filter(|l| l.contains("class=\"edge\""))
                    .collect();
                assert!(
                    !edge_lines.is_empty(),
                    "expected at least one rendered edge path in linear SVG"
                );
                for line in edge_lines {
                    assert!(
                        !line.contains(" Q"),
                        "linear curve should not emit Q: {line}"
                    );
                }
            }
            CurveStyle::Rounded | CurveStyle::Basis => {
                assert!(
                    svg.contains(" Q"),
                    "rounded/basis curves should emit smooth Q commands"
                );
            }
        }
    }

    let samples = [
        ("flowchart TD\n  A --> B", "flowchart"),
        ("stateDiagram-v2\n  [*] --> Idle", "state"),
        ("sequenceDiagram\n  A->>B: Hi", "sequence"),
        ("classDiagram\n  A <|-- B", "class"),
        ("erDiagram\n  A ||--o{ B : has", "er"),
        ("xychart-beta\n  x-axis [a, b]\n  bar [1, 2]", "xychart"),
        ("pie\n  \"A\" : 60\n  \"B\" : 40", "pie"),
    ];

    for (src, expected_tag) in samples {
        let positioned = layout_diagram(src, &RenderOptions::default()).expect("layout IR");
        let val = serde_json::to_value(&positioned).expect("serialize layout IR");
        assert_eq!(val["diagramType"], expected_tag);
        let (w, h) = positioned.dimensions();
        assert!(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite());
    }
}
