#![forbid(unsafe_code)]

pub mod error;
pub(crate) mod layout;
pub(crate) mod parser;
pub(crate) mod render;
pub(crate) mod text_metrics;
pub mod theme;
pub mod types;

pub use error::{Diagnostic, MermaidError, Result};
pub use theme::{
    DEFAULT_BG, DEFAULT_FG, DiagramColors, ShikiScope, ShikiThemeLike, ShikiTokenColor,
    ShikiTokenSettings, builtin_themes, compute_scope_id, from_shiki_theme, get_theme,
};
pub use types::{
    AsciiRenderOptions, AsciiTheme, ColorMode, CurveStyle, Diagram, DiagramType, Direction,
    EdgeStyle, MermaidEdge, MermaidGraph, MermaidNode, MermaidSubgraph, NodeShape,
    PartialAsciiTheme, Point, PositionedDiagram, PositionedEdge, PositionedGraph, PositionedGroup,
    PositionedNode, RenderOptions, RenderOutput, StyleMode,
};

/// Parse any supported Mermaid diagram and return the AST alongside non-fatal diagnostics.
pub fn parse_diagram(input: &str) -> Result<(Diagram, Vec<Diagnostic>)> {
    parser::parse_diagram(input)
}

/// Parse any supported Mermaid diagram into its typed AST.
pub fn parse_mermaid(input: &str) -> Result<Diagram> {
    let (diagram, _) = parser::parse_diagram(input)?;
    Ok(diagram)
}

/// Parse and lay out any supported Mermaid diagram into a deterministic, positioned layout IR.
/// Useful for tooling, custom renderers (Canvas2D / Typst), and LLM/agent pipelines.
pub fn layout_diagram(input: &str, options: &RenderOptions) -> Result<PositionedDiagram> {
    let (diagram, _) = parser::parse_diagram(input)?;
    layout_parsed_diagram(&diagram, options)
}

fn layout_parsed_diagram(diagram: &Diagram, options: &RenderOptions) -> Result<PositionedDiagram> {
    match diagram {
        Diagram::Flowchart(graph) => {
            let positioned = layout::flowchart::layout_flowchart(graph, options)?;
            if graph.is_state_diagram {
                Ok(PositionedDiagram::State(positioned))
            } else {
                Ok(PositionedDiagram::Flowchart(positioned))
            }
        }
        Diagram::Sequence(seq) => Ok(PositionedDiagram::Sequence(
            layout::sequence::layout_sequence(seq, options)?,
        )),
        Diagram::Class(cls) => Ok(PositionedDiagram::Class(
            layout::class_diagram::layout_class_diagram(cls, options)?,
        )),
        Diagram::Er(er) => Ok(PositionedDiagram::Er(
            layout::er_diagram::layout_er_diagram(er, options)?,
        )),
        Diagram::XYChart(xy) => Ok(PositionedDiagram::XYChart(Box::new(
            layout::xychart::layout_xychart(xy, options)?,
        ))),
        Diagram::Pie(pie) => Ok(PositionedDiagram::Pie(layout::pie::layout_pie_chart(
            pie, options,
        )?)),
    }
}

/// Render a Mermaid diagram into SVG along with resolved dimensions, diagram type, and diagnostics.
pub fn render_svg_detailed(input: &str, options: &RenderOptions) -> Result<RenderOutput> {
    let (diagram, warnings) = parser::parse_diagram(input)?;
    let positioned = layout_parsed_diagram(&diagram, options)?;
    let diagram_type = positioned.diagram_type();
    let (width, height) = positioned.dimensions();
    let scope_id = if options.id_prefix.as_deref().is_some_and(|p| {
        p.bytes()
            .any(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }) {
        theme::compute_scope_id("", options.id_prefix.as_deref())
    } else {
        let colors = options.colors();
        let seed = format!("{input}\0{}\0{}", colors.bg, colors.fg);
        theme::compute_scope_id(&seed, options.id_prefix.as_deref())
    };

    let svg = match &positioned {
        PositionedDiagram::Flowchart(g) | PositionedDiagram::State(g) => {
            render::svg::flowchart::render_flowchart_svg(g, &scope_id, options)
        }
        PositionedDiagram::Sequence(seq) => {
            render::svg::sequence::render_sequence_svg(seq, &scope_id, options)
        }
        PositionedDiagram::Class(cls) => {
            render::svg::class_diagram::render_class_svg(cls, &scope_id, options)
        }
        PositionedDiagram::Er(er) => render::svg::er_diagram::render_er_svg(er, &scope_id, options),
        PositionedDiagram::XYChart(xy) => {
            render::svg::xychart::render_xychart_svg(xy, &scope_id, options)
        }
        PositionedDiagram::Pie(pie) => render::svg::pie::render_pie_svg(pie, &scope_id, options),
    };

    Ok(RenderOutput {
        svg,
        width,
        height,
        diagram_type,
        warnings,
    })
}

/// Render a Mermaid diagram into a standalone, scoped SVG string.
pub fn render_svg(input: &str, options: &RenderOptions) -> Result<String> {
    Ok(render_svg_detailed(input, options)?.svg)
}

/// Render a Mermaid diagram into Unicode box-drawing or pure ASCII text.
pub fn render_ascii(input: &str, options: &AsciiRenderOptions) -> Result<String> {
    let (diagram, _) = parser::parse_diagram(input)?;
    render::ascii::render_diagram_ascii(&diagram, options)
}
