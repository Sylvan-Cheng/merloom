use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::error::Diagnostic;
use crate::theme::DiagramColors;

// ============================================================================
// Diagram Dispatch & High-Level Results
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiagramType {
    Flowchart,
    State,
    Sequence,
    Class,
    Er,
    #[serde(rename = "xychart")]
    XYChart,
    Pie,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "diagramType", rename_all = "camelCase")]
pub enum Diagram {
    Flowchart(MermaidGraph),
    Sequence(SequenceDiagram),
    Class(ClassDiagram),
    Er(ErDiagram),
    #[serde(rename = "xychart", alias = "xYChart")]
    XYChart(XYChart),
    Pie(PieChart),
}

impl Diagram {
    pub fn diagram_type(&self) -> DiagramType {
        match self {
            Self::Flowchart(g) => {
                if g.is_state_diagram {
                    DiagramType::State
                } else {
                    DiagramType::Flowchart
                }
            }
            Self::Sequence(_) => DiagramType::Sequence,
            Self::Class(_) => DiagramType::Class,
            Self::Er(_) => DiagramType::Er,
            Self::XYChart(_) => DiagramType::XYChart,
            Self::Pie(_) => DiagramType::Pie,
        }
    }
}

/// Positioned layout IR returned by `layout_diagram` (machine-readable JSON for editors, Typst, agents).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "diagramType", rename_all = "camelCase")]
pub enum PositionedDiagram {
    Flowchart(PositionedGraph),
    State(PositionedGraph),
    Sequence(PositionedSequenceDiagram),
    Class(PositionedClassDiagram),
    Er(PositionedErDiagram),
    #[serde(rename = "xychart")]
    XYChart(Box<PositionedXYChart>),
    Pie(PositionedPieChart),
}

impl PositionedDiagram {
    pub fn diagram_type(&self) -> DiagramType {
        match self {
            Self::Flowchart(_) => DiagramType::Flowchart,
            Self::State(_) => DiagramType::State,
            Self::Sequence(_) => DiagramType::Sequence,
            Self::Class(_) => DiagramType::Class,
            Self::Er(_) => DiagramType::Er,
            Self::XYChart(_) => DiagramType::XYChart,
            Self::Pie(_) => DiagramType::Pie,
        }
    }

    pub fn dimensions(&self) -> (f64, f64) {
        match self {
            Self::Flowchart(g) | Self::State(g) => (g.width, g.height),
            Self::Sequence(s) => (s.width, s.height),
            Self::Class(c) => (c.width, c.height),
            Self::Er(e) => (e.width, e.height),
            Self::XYChart(x) => (x.width, x.height),
            Self::Pie(p) => (p.width, p.height),
        }
    }
}

/// Detailed SVG render response including geometry metadata and non-fatal diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderOutput {
    pub svg: String,
    pub width: f64,
    pub height: f64,
    pub diagram_type: DiagramType,
    pub warnings: Vec<Diagnostic>,
}

// ============================================================================
// Geometry Primitives
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

// ============================================================================
// Flowchart & State Diagram Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Direction {
    #[default]
    TD,
    TB,
    LR,
    BT,
    RL,
}

impl Direction {
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::LR | Self::RL)
    }

    pub fn is_reversed(self) -> bool {
        matches!(self, Self::BT | Self::RL)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NodeShape {
    #[default]
    Rectangle,
    Rounded,
    Diamond,
    Stadium,
    Circle,
    Subroutine,
    Doublecircle,
    Hexagon,
    Cylinder,
    Asymmetric,
    Trapezoid,
    TrapezoidAlt,
    StateStart,
    StateEnd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MermaidNode {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeStyle {
    #[default]
    Solid,
    Dotted,
    Thick,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MermaidEdge {
    pub source: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub style: EdgeStyle,
    pub has_arrow_start: bool,
    pub has_arrow_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MermaidSubgraph {
    pub id: String,
    pub label: String,
    pub node_ids: Vec<String>,
    pub children: Vec<MermaidSubgraph>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MermaidGraph {
    pub direction: Direction,
    /// Nodes keyed by ID.
    pub nodes: BTreeMap<String, MermaidNode>,
    /// Preserves first-seen node declaration order (crucial for deterministic layout).
    #[serde(default)]
    pub node_order: Vec<String>,
    pub edges: Vec<MermaidEdge>,
    pub subgraphs: Vec<MermaidSubgraph>,
    pub class_defs: BTreeMap<String, BTreeMap<String, String>>,
    pub class_assignments: BTreeMap<String, String>,
    pub node_styles: BTreeMap<String, BTreeMap<String, String>>,
    /// Edge index (e.g. "0", "1") or "default" -> CSS property map.
    pub link_styles: BTreeMap<String, BTreeMap<String, String>>,
    /// True when parsed from `stateDiagram` / `stateDiagram-v2`.
    #[serde(default)]
    pub is_state_diagram: bool,
}

impl MermaidGraph {
    pub fn ensure_node(&mut self, id: &str, label: Option<String>, shape: Option<NodeShape>) {
        if let Some(existing) = self.nodes.get_mut(id) {
            // Upgrade bare-ID placeholder when explicit shape/label arrives later.
            if let Some(l) = label
                && (existing.label == existing.id || !l.is_empty())
            {
                existing.label = l;
            }
            if let Some(s) = shape
                && s != NodeShape::Rectangle
            {
                existing.shape = s;
            }
        } else {
            self.node_order.push(id.to_string());
            self.nodes.insert(
                id.to_string(),
                MermaidNode {
                    id: id.to_string(),
                    label: label.unwrap_or_else(|| id.to_string()),
                    shape: shape.unwrap_or(NodeShape::Rectangle),
                },
            );
        }
    }

    pub fn ordered_nodes(&self) -> Vec<&MermaidNode> {
        let mut out = Vec::with_capacity(self.nodes.len());
        for id in &self.node_order {
            if let Some(n) = self.nodes.get(id) {
                out.push(n);
            }
        }
        // Fallback if any node was inserted directly into `nodes` without `node_order`.
        if out.len() < self.nodes.len() {
            for (id, n) in &self.nodes {
                if !self.node_order.iter().any(|x| x == id) {
                    out.push(n);
                }
            }
        }
        out
    }

    /// Resolve merged inline styles for a node (classDef + explicit `style` overrides).
    pub fn resolve_node_style(&self, id: &str) -> Option<BTreeMap<String, String>> {
        let mut merged = BTreeMap::new();
        if let Some(class_name) = self.class_assignments.get(id) {
            for cls in class_name.split(',') {
                if let Some(defs) = self.class_defs.get(cls.trim()) {
                    for (k, v) in defs {
                        merged.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        if let Some(explicit) = self.node_styles.get(id) {
            for (k, v) in explicit {
                merged.insert(k.clone(), v.clone());
            }
        }
        if merged.is_empty() {
            None
        } else {
            Some(merged)
        }
    }

    /// Resolve merged inline styles for an edge by index ("default" + index override).
    pub fn resolve_edge_style(&self, edge_idx: usize) -> Option<BTreeMap<String, String>> {
        let mut merged = BTreeMap::new();
        if let Some(defs) = self.link_styles.get("default") {
            for (k, v) in defs {
                merged.insert(k.clone(), v.clone());
            }
        }
        if let Some(explicit) = self.link_styles.get(&edge_idx.to_string()) {
            for (k, v) in explicit {
                merged.insert(k.clone(), v.clone());
            }
        }
        if merged.is_empty() {
            None
        } else {
            Some(merged)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedGraph {
    pub width: f64,
    pub height: f64,
    pub nodes: Vec<PositionedNode>,
    pub edges: Vec<PositionedEdge>,
    pub groups: Vec<PositionedGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedNode {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_style: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedEdge {
    pub source: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub style: EdgeStyle,
    pub has_arrow_start: bool,
    pub has_arrow_end: bool,
    pub points: Vec<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_position: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_style: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedGroup {
    pub id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub children: Vec<PositionedGroup>,
}

// ============================================================================
// Sequence Diagram Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActorType {
    #[default]
    Participant,
    Actor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub actor_type: ActorType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LineStyle {
    #[default]
    Solid,
    Dashed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArrowHead {
    #[default]
    Filled,
    Open,
    Cross,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceMessage {
    pub from: String,
    pub to: String,
    pub label: String,
    pub line_style: LineStyle,
    pub arrow_head: ArrowHead,
    #[serde(default)]
    pub activate: bool,
    #[serde(default)]
    pub deactivate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockType {
    Loop,
    Alt,
    Opt,
    Par,
    Critical,
    Break,
    Rect,
}

impl BlockType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Loop => "loop",
            Self::Alt => "alt",
            Self::Opt => "opt",
            Self::Par => "par",
            Self::Critical => "critical",
            Self::Break => "break",
            Self::Rect => "rect",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockDivider {
    pub index: usize,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceBlock {
    #[serde(rename = "type")]
    pub block_type: BlockType,
    pub label: String,
    pub start_index: usize,
    pub end_index: usize,
    pub dividers: Vec<BlockDivider>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_indices: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotePosition {
    Left,
    Right,
    Over,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceNote {
    pub actor_ids: Vec<String>,
    pub text: String,
    pub position: NotePosition,
    /// Message index after which this note appears (-1 means before the first message).
    pub after_index: isize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceDiagram {
    pub actors: Vec<Actor>,
    pub messages: Vec<SequenceMessage>,
    pub blocks: Vec<SequenceBlock>,
    pub notes: Vec<SequenceNote>,
    #[serde(default)]
    pub autonumber: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedActor {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub actor_type: ActorType,
    /// Center x of the actor box
    pub x: f64,
    /// Top y of the actor box
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lifeline {
    pub actor_id: String,
    pub x: f64,
    pub top_y: f64,
    pub bottom_y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedMessage {
    pub from: String,
    pub to: String,
    pub label: String,
    pub line_style: LineStyle,
    pub arrow_head: ArrowHead,
    pub x1: f64,
    pub x2: f64,
    pub y: f64,
    pub is_self: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence_number: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activation {
    pub actor_id: String,
    pub x: f64,
    pub top_y: f64,
    pub bottom_y: f64,
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedBlockDivider {
    pub y: f64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedBlock {
    #[serde(rename = "type")]
    pub block_type: BlockType,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub dividers: Vec<PositionedBlockDivider>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedNote {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub actors: Vec<String>,
    pub position: NotePosition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedSequenceDiagram {
    pub width: f64,
    pub height: f64,
    pub actors: Vec<PositionedActor>,
    pub lifelines: Vec<Lifeline>,
    pub messages: Vec<PositionedMessage>,
    pub activations: Vec<Activation>,
    pub blocks: Vec<PositionedBlock>,
    pub notes: Vec<PositionedNote>,
}

// ============================================================================
// Class Diagram Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Visibility {
    #[serde(rename = "+")]
    Public,
    #[serde(rename = "-")]
    Private,
    #[serde(rename = "#")]
    Protected,
    #[serde(rename = "~")]
    Package,
    #[default]
    #[serde(rename = "")]
    None,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Public => "+",
            Self::Private => "-",
            Self::Protected => "#",
            Self::Package => "~",
            Self::None => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassMember {
    pub visibility: Visibility,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member_type: Option<String>,
    #[serde(default)]
    pub is_static: bool,
    #[serde(default)]
    pub is_abstract: bool,
    #[serde(default)]
    pub is_method: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassNode {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation: Option<String>,
    pub attributes: Vec<ClassMember>,
    pub methods: Vec<ClassMember>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RelationshipType {
    Inheritance,
    Composition,
    Aggregation,
    Association,
    Dependency,
    Realization,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MarkerEnd {
    From,
    To,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassRelationship {
    pub from: String,
    pub to: String,
    #[serde(rename = "type")]
    pub rel_type: RelationshipType,
    pub marker_at: MarkerEnd,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_cardinality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_cardinality: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassNamespace {
    pub name: String,
    pub class_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassDiagram {
    pub direction: Direction,
    pub classes: Vec<ClassNode>,
    pub relationships: Vec<ClassRelationship>,
    pub namespaces: Vec<ClassNamespace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedClassNode {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotation: Option<String>,
    pub attributes: Vec<ClassMember>,
    pub methods: Vec<ClassMember>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub header_height: f64,
    pub attr_height: f64,
    pub method_height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedClassRelationship {
    pub from: String,
    pub to: String,
    #[serde(rename = "type")]
    pub rel_type: RelationshipType,
    pub marker_at: MarkerEnd,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_cardinality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_cardinality: Option<String>,
    pub points: Vec<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_position: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedClassDiagram {
    pub width: f64,
    pub height: f64,
    pub classes: Vec<PositionedClassNode>,
    pub relationships: Vec<PositionedClassRelationship>,
    pub namespaces: Vec<PositionedGroup>,
}

// ============================================================================
// ER Diagram Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErKey {
    PK,
    FK,
    UK,
}

impl ErKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PK => "PK",
            Self::FK => "FK",
            Self::UK => "UK",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErAttribute {
    #[serde(rename = "type")]
    pub attr_type: String,
    pub name: String,
    pub keys: Vec<ErKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErEntity {
    pub id: String,
    pub label: String,
    pub attributes: Vec<ErAttribute>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cardinality {
    One,
    ZeroOne,
    Many,
    ZeroMany,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErRelationship {
    pub entity1: String,
    pub entity2: String,
    pub cardinality1: Cardinality,
    pub cardinality2: Cardinality,
    pub label: String,
    pub identifying: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErDiagram {
    pub entities: Vec<ErEntity>,
    pub relationships: Vec<ErRelationship>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedErEntity {
    pub id: String,
    pub label: String,
    pub attributes: Vec<ErAttribute>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub header_height: f64,
    pub row_height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedErRelationship {
    pub entity1: String,
    pub entity2: String,
    pub cardinality1: Cardinality,
    pub cardinality2: Cardinality,
    pub label: String,
    pub identifying: bool,
    pub points: Vec<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_position: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedErDiagram {
    pub width: f64,
    pub height: f64,
    pub entities: Vec<PositionedErEntity>,
    pub relationships: Vec<PositionedErRelationship>,
}

// ============================================================================
// XYChart Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NumericRange {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XYAxis {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<NumericRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum XYSeriesType {
    Bar,
    Line,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XYChartSeries {
    #[serde(rename = "type")]
    pub series_type: XYSeriesType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub data: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XYChart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub horizontal: bool,
    pub x_axis: XYAxis,
    pub y_axis: XYAxis,
    pub series: Vec<XYChartSeries>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextAnchor {
    Start,
    Middle,
    End,
}

impl TextAnchor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedTitle {
    pub text: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AxisTitle {
    pub text: String,
    pub x: f64,
    pub y: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AxisLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AxisTick {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub tx: f64,
    pub ty: f64,
    pub label_x: f64,
    pub label_y: f64,
    pub text_anchor: TextAnchor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedAxis {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<AxisTitle>,
    pub ticks: Vec<AxisTick>,
    pub line: AxisLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlotArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedBar {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub series_index: usize,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedLinePoint {
    pub x: f64,
    pub y: f64,
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedLine {
    pub points: Vec<PositionedLinePoint>,
    pub series_index: usize,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegendItem {
    pub label: String,
    pub x: f64,
    pub y: f64,
    #[serde(rename = "type")]
    pub series_type: XYSeriesType,
    pub series_index: usize,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedXYChart {
    pub width: f64,
    pub height: f64,
    pub horizontal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<PositionedTitle>,
    pub x_axis: PositionedAxis,
    pub y_axis: PositionedAxis,
    pub plot_area: PlotArea,
    pub bars: Vec<PositionedBar>,
    pub lines: Vec<PositionedLine>,
    pub grid_lines: Vec<AxisLine>,
    pub legend: Vec<LegendItem>,
}

// ============================================================================
// Pie Chart Types (Upgrade beyond beautiful-mermaid!)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieSlice {
    pub label: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieChart {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub show_data: bool,
    pub slices: Vec<PieSlice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedPieSlice {
    pub label: String,
    pub value: f64,
    pub percentage: f64,
    pub start_angle: f64,
    pub end_angle: f64,
    pub label_x: f64,
    pub label_y: f64,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedPieLegendItem {
    pub label: String,
    pub value: f64,
    pub percentage: f64,
    pub x: f64,
    pub y: f64,
    pub color_index: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionedPieChart {
    pub width: f64,
    pub height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<PositionedTitle>,
    pub cx: f64,
    pub cy: f64,
    pub radius: f64,
    pub show_data: bool,
    pub slices: Vec<PositionedPieSlice>,
    pub legend: Vec<PositionedPieLegendItem>,
}

// ============================================================================
// Render Options (100% Drop-in + Upgrades)
// ============================================================================

/// Controls how CSS rules are emitted in SVG output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StyleMode {
    /// Default: emits a hash-scoped `<style>` block (`.mmd-XXXXXXXX { ... }`) — zero global CSS leak!
    #[default]
    Scoped,
    /// Omits the `<style>` block entirely (host CSS supplies `--_*` variables; zero sanitizer workarounds needed).
    External,
}

/// Controls how edge polylines are drawn in SVG output (`flowchart`, `state`, `class`, `er`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CurveStyle {
    /// Default: crisp orthogonal polylines with softly rounded corners (`Q` arcs).
    #[default]
    Rounded,
    /// Sharp architectural right-angle polylines (`L` segments).
    Linear,
    /// Smooth B-spline / quadratic midpoint curves flowing through waypoints.
    Basis,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderOptions {
    pub bg: Option<String>,
    pub fg: Option<String>,
    pub line: Option<String>,
    pub accent: Option<String>,
    pub muted: Option<String>,
    pub surface: Option<String>,
    pub border: Option<String>,
    /// Optional subgraph/group container fill -> CSS variable `--group-fill`.
    pub group_fill: Option<String>,
    /// Optional subgraph/class/ER/sequence header tint -> CSS variable `--group-hdr`.
    pub group_header: Option<String>,
    /// Optional interior divider stroke (class/ER rows, separators) -> CSS variable `--inner-stroke`.
    pub inner_stroke: Option<String>,
    /// Optional ER PK/FK/UK key badge fill -> CSS variable `--key-badge`.
    pub key_badge: Option<String>,
    /// Optional custom series palette for XYChart & Pie charts (supports hex, `oklch(...)`,
    /// `color-mix(...)`, and live CSS variables such as `var(--chart-1)`).
    pub palette: Option<Vec<String>>,
    pub font: Option<String>,
    pub padding: Option<f64>,
    pub node_spacing: Option<f64>,
    pub layer_spacing: Option<f64>,
    pub component_spacing: Option<f64>,
    pub transparent: Option<bool>,
    pub interactive: Option<bool>,
    /// Upgrade: controls `<style>` scoping vs omission (default: `Scoped`).
    pub style_mode: Option<StyleMode>,
    /// Upgrade: controls edge polyline rendering style (`rounded` | `linear` | `basis`).
    pub curve: Option<CurveStyle>,
    /// Upgrade: whether to emit Google Fonts `@import` in `<style>` (default: `false`, privacy-first/offline-safe).
    pub embed_font_imports: Option<bool>,
    /// Upgrade: optional accessible title / aria-label for `<svg role="img">`.
    pub aria_label: Option<String>,
    /// Upgrade: explicit deterministic ID prefix (defaults to FNV-1a hash of diagram content).
    pub id_prefix: Option<String>,
}

impl RenderOptions {
    pub fn colors(&self) -> DiagramColors {
        DiagramColors {
            bg: self
                .bg
                .clone()
                .unwrap_or_else(|| crate::theme::DEFAULT_BG.to_string()),
            fg: self
                .fg
                .clone()
                .unwrap_or_else(|| crate::theme::DEFAULT_FG.to_string()),
            line: self.line.clone(),
            accent: self.accent.clone(),
            muted: self.muted.clone(),
            surface: self.surface.clone(),
            border: self.border.clone(),
        }
    }

    pub(crate) fn extended_color_vars<'a>(
        &'a self,
        palette: &'a [String],
    ) -> crate::theme::ExtendedColorVars<'a> {
        crate::theme::ExtendedColorVars {
            group_fill: self.group_fill.as_deref(),
            group_header: self.group_header.as_deref(),
            inner_stroke: self.inner_stroke.as_deref(),
            key_badge: self.key_badge.as_deref(),
            palette,
        }
    }

    pub fn font(&self) -> &str {
        self.font.as_deref().unwrap_or("Inter")
    }

    pub fn padding(&self) -> f64 {
        self.padding.unwrap_or(40.0).max(0.0)
    }

    pub fn node_spacing(&self) -> f64 {
        self.node_spacing.unwrap_or(24.0).max(4.0)
    }

    pub fn layer_spacing(&self) -> f64 {
        self.layer_spacing.unwrap_or(40.0).max(8.0)
    }

    pub fn component_spacing(&self) -> f64 {
        self.component_spacing
            .unwrap_or_else(|| self.node_spacing())
            .max(4.0)
    }

    pub fn transparent(&self) -> bool {
        self.transparent.unwrap_or(false)
    }

    pub fn interactive(&self) -> bool {
        self.interactive.unwrap_or(false)
    }

    pub fn style_mode(&self) -> StyleMode {
        self.style_mode.unwrap_or(StyleMode::Scoped)
    }

    pub fn curve_style(&self) -> CurveStyle {
        self.curve.unwrap_or(CurveStyle::Rounded)
    }

    pub fn embed_font_imports(&self) -> bool {
        self.embed_font_imports.unwrap_or(false)
    }
}

// ============================================================================
// ASCII / Unicode Renderer Options
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorMode {
    #[default]
    None,
    Auto,
    Ansi16,
    Ansi256,
    Truecolor,
    Html,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsciiTheme {
    pub fg: String,
    pub border: String,
    pub line: String,
    pub arrow: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub junction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<Vec<String>>,
}

impl Default for AsciiTheme {
    fn default() -> Self {
        Self {
            fg: "#e4e4e7".to_string(),
            border: "#71717a".to_string(),
            line: "#a1a1aa".to_string(),
            arrow: "#f4f4f5".to_string(),
            accent: Some("#3b82f6".to_string()),
            bg: Some("#18181b".to_string()),
            corner: None,
            junction: None,
            palette: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialAsciiTheme {
    pub fg: Option<String>,
    pub border: Option<String>,
    pub line: Option<String>,
    pub arrow: Option<String>,
    pub accent: Option<String>,
    pub bg: Option<String>,
    pub corner: Option<String>,
    pub junction: Option<String>,
    pub palette: Option<Vec<String>>,
}

impl PartialAsciiTheme {
    pub fn merge_into(&self, base: &AsciiTheme) -> AsciiTheme {
        AsciiTheme {
            fg: self.fg.clone().unwrap_or_else(|| base.fg.clone()),
            border: self.border.clone().unwrap_or_else(|| base.border.clone()),
            line: self.line.clone().unwrap_or_else(|| base.line.clone()),
            arrow: self.arrow.clone().unwrap_or_else(|| base.arrow.clone()),
            accent: self.accent.clone().or_else(|| base.accent.clone()),
            bg: self.bg.clone().or_else(|| base.bg.clone()),
            corner: self.corner.clone().or_else(|| base.corner.clone()),
            junction: self.junction.clone().or_else(|| base.junction.clone()),
            palette: self.palette.clone().or_else(|| base.palette.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsciiRenderOptions {
    pub use_ascii: Option<bool>,
    pub padding_x: Option<usize>,
    pub padding_y: Option<usize>,
    pub box_border_padding: Option<usize>,
    pub color_mode: Option<ColorMode>,
    pub theme: Option<PartialAsciiTheme>,
}

impl AsciiRenderOptions {
    pub fn use_ascii(&self) -> bool {
        self.use_ascii.unwrap_or(false)
    }

    pub fn padding_x(&self) -> usize {
        self.padding_x.unwrap_or(5).max(2)
    }

    pub fn padding_y(&self) -> usize {
        self.padding_y.unwrap_or(5).max(2)
    }

    pub fn box_border_padding(&self) -> usize {
        self.box_border_padding.unwrap_or(1)
    }

    pub fn color_mode(&self) -> ColorMode {
        match self.color_mode.unwrap_or(ColorMode::None) {
            // In core library (including WASM), Auto resolves to None unless caller picks ANSI/HTML.
            ColorMode::Auto => ColorMode::None,
            other => other,
        }
    }

    pub fn resolved_theme(&self) -> AsciiTheme {
        let base = AsciiTheme::default();
        match &self.theme {
            Some(partial) => partial.merge_into(&base),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagram_xychart_serializes_lowercase_and_accepts_legacy_alias() {
        let diag = Diagram::XYChart(XYChart::default());
        let json = serde_json::to_string(&diag).unwrap();
        assert!(json.contains(r#""diagramType":"xychart""#), "got {json}");

        let roundtrip: Diagram = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip, diag);

        let legacy = json.replace(r#""xychart""#, r#""xYChart""#);
        let from_legacy: Diagram = serde_json::from_str(&legacy).unwrap();
        assert_eq!(from_legacy, diag);
    }

    #[test]
    fn block_type_as_str_matches_keywords() {
        assert_eq!(BlockType::Loop.as_str(), "loop");
        assert_eq!(BlockType::Alt.as_str(), "alt");
        assert_eq!(BlockType::Opt.as_str(), "opt");
        assert_eq!(BlockType::Par.as_str(), "par");
        assert_eq!(BlockType::Critical.as_str(), "critical");
        assert_eq!(BlockType::Break.as_str(), "break");
        assert_eq!(BlockType::Rect.as_str(), "rect");
    }
}
