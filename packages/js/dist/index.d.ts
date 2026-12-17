export type Direction = 'TD' | 'TB' | 'LR' | 'BT' | 'RL';

export type DiagramType =
  | 'flowchart'
  | 'state'
  | 'sequence'
  | 'class'
  | 'er'
  | 'xychart'
  | 'pie';

export type StyleMode = 'scoped' | 'external';
export type CurveStyle = 'rounded' | 'linear' | 'basis';

export type NodeShape =
  | 'rectangle'
  | 'rounded'
  | 'diamond'
  | 'stadium'
  | 'circle'
  | 'subroutine'
  | 'doublecircle'
  | 'hexagon'
  | 'cylinder'
  | 'asymmetric'
  | 'trapezoid'
  | 'trapezoid-alt'
  | 'state-start'
  | 'state-end';

export type EdgeStyle = 'solid' | 'dotted' | 'thick';

export interface Point {
  x: number;
  y: number;
}

// ============================================================================
// Flowchart & State Diagram AST
// ============================================================================

export interface MermaidNode {
  id: string;
  label: string;
  shape: NodeShape;
}

export interface MermaidEdge {
  source: string;
  target: string;
  label?: string;
  style: EdgeStyle;
  hasArrowStart: boolean;
  hasArrowEnd: boolean;
}

export interface MermaidSubgraph {
  id: string;
  label: string;
  nodeIds: string[];
  children: MermaidSubgraph[];
  direction?: Direction;
}

export interface MermaidGraph {
  direction: Direction;
  nodes: Record<string, MermaidNode>;
  nodeOrder: string[];
  edges: MermaidEdge[];
  subgraphs: MermaidSubgraph[];
  classDefs: Record<string, Record<string, string>>;
  classAssignments: Record<string, string>;
  nodeStyles: Record<string, Record<string, string>>;
  linkStyles: Record<string, Record<string, string>>;
  isStateDiagram: boolean;
}

export interface PositionedNode {
  id: string;
  label: string;
  shape: NodeShape;
  x: number;
  y: number;
  width: number;
  height: number;
  inlineStyle?: Record<string, string>;
}

export interface PositionedEdge {
  source: string;
  target: string;
  label?: string;
  style: EdgeStyle;
  hasArrowStart: boolean;
  hasArrowEnd: boolean;
  points: Point[];
  labelPosition?: Point;
  inlineStyle?: Record<string, string>;
}

export interface PositionedGroup {
  id: string;
  label: string;
  x: number;
  y: number;
  width: number;
  height: number;
  children: PositionedGroup[];
}

export interface PositionedGraph {
  width: number;
  height: number;
  nodes: PositionedNode[];
  edges: PositionedEdge[];
  groups: PositionedGroup[];
}

// ============================================================================
// Sequence Diagram AST
// ============================================================================

export type ActorType = 'participant' | 'actor';
export type LineStyle = 'solid' | 'dashed';
export type ArrowHead = 'filled' | 'open' | 'cross';
export type BlockType = 'loop' | 'alt' | 'opt' | 'par' | 'critical' | 'break' | 'rect';
export type NotePosition = 'left' | 'right' | 'over';

export interface Actor {
  id: string;
  label: string;
  type: ActorType;
}

export interface SequenceMessage {
  from: string;
  to: string;
  label: string;
  lineStyle: LineStyle;
  arrowHead: ArrowHead;
  activate: boolean;
  deactivate: boolean;
}

export interface BlockDivider {
  index: number;
  label: string;
}

export interface SequenceBlock {
  type: BlockType;
  label: string;
  startIndex: number;
  endIndex: number;
  dividers: BlockDivider[];
  noteIndices?: number[];
}

export interface SequenceNote {
  actorIds: string[];
  text: string;
  position: NotePosition;
  afterIndex: number;
}

export interface SequenceDiagram {
  actors: Actor[];
  messages: SequenceMessage[];
  blocks: SequenceBlock[];
  notes: SequenceNote[];
  autonumber: boolean;
}

export interface PositionedActor {
  id: string;
  label: string;
  type: ActorType;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Lifeline {
  actorId: string;
  x: number;
  topY: number;
  bottomY: number;
}

export interface PositionedMessage {
  from: string;
  to: string;
  label: string;
  lineStyle: LineStyle;
  arrowHead: ArrowHead;
  x1: number;
  x2: number;
  y: number;
  isSelf: boolean;
  sequenceNumber?: number;
}

export interface Activation {
  actorId: string;
  x: number;
  topY: number;
  bottomY: number;
  width: number;
}

export interface PositionedBlockDivider {
  y: number;
  label: string;
}

export interface PositionedBlock {
  type: BlockType;
  label: string;
  x: number;
  y: number;
  width: number;
  height: number;
  dividers: PositionedBlockDivider[];
}

export interface PositionedNote {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
  actors: string[];
  position: NotePosition;
}

export interface PositionedSequenceDiagram {
  width: number;
  height: number;
  actors: PositionedActor[];
  lifelines: Lifeline[];
  messages: PositionedMessage[];
  activations: Activation[];
  blocks: PositionedBlock[];
  notes: PositionedNote[];
}

// ============================================================================
// Class Diagram AST
// ============================================================================

export type Visibility = '+' | '-' | '#' | '~' | '';
export type RelationshipType =
  | 'inheritance'
  | 'composition'
  | 'aggregation'
  | 'association'
  | 'dependency'
  | 'realization';
export type MarkerEnd = 'from' | 'to';

export interface ClassMember {
  visibility: Visibility;
  name: string;
  memberType?: string;
  isStatic: boolean;
  isAbstract: boolean;
  isMethod: boolean;
  params?: string;
}

export interface ClassNode {
  id: string;
  label: string;
  annotation?: string;
  attributes: ClassMember[];
  methods: ClassMember[];
}

export interface ClassRelationship {
  from: string;
  to: string;
  type: RelationshipType;
  markerAt: MarkerEnd;
  label?: string;
  fromCardinality?: string;
  toCardinality?: string;
}

export interface ClassNamespace {
  name: string;
  classIds: string[];
}

export interface ClassDiagram {
  direction: Direction;
  classes: ClassNode[];
  relationships: ClassRelationship[];
  namespaces: ClassNamespace[];
}

export interface PositionedClassNode {
  id: string;
  label: string;
  annotation?: string;
  attributes: ClassMember[];
  methods: ClassMember[];
  x: number;
  y: number;
  width: number;
  height: number;
  headerHeight: number;
  attrHeight: number;
  methodHeight: number;
}

export interface PositionedClassRelationship {
  from: string;
  to: string;
  type: RelationshipType;
  markerAt: MarkerEnd;
  label?: string;
  fromCardinality?: string;
  toCardinality?: string;
  points: Point[];
  labelPosition?: Point;
}

export interface PositionedClassDiagram {
  width: number;
  height: number;
  classes: PositionedClassNode[];
  relationships: PositionedClassRelationship[];
  namespaces: PositionedGroup[];
}

// ============================================================================
// ER Diagram AST
// ============================================================================

export type ErKey = 'PK' | 'FK' | 'UK';
export type Cardinality = 'one' | 'zero-one' | 'many' | 'zero-many';

export interface ErAttribute {
  type: string;
  name: string;
  keys: ErKey[];
  comment?: string;
}

export interface ErEntity {
  id: string;
  label: string;
  attributes: ErAttribute[];
}

export interface ErRelationship {
  entity1: string;
  entity2: string;
  cardinality1: Cardinality;
  cardinality2: Cardinality;
  label: string;
  identifying: boolean;
}

export interface ErDiagram {
  entities: ErEntity[];
  relationships: ErRelationship[];
}

export interface PositionedErEntity {
  id: string;
  label: string;
  attributes: ErAttribute[];
  x: number;
  y: number;
  width: number;
  height: number;
  headerHeight: number;
  rowHeight: number;
}

export interface PositionedErRelationship {
  entity1: string;
  entity2: string;
  cardinality1: Cardinality;
  cardinality2: Cardinality;
  label: string;
  identifying: boolean;
  points: Point[];
  labelPosition?: Point;
}

export interface PositionedErDiagram {
  width: number;
  height: number;
  entities: PositionedErEntity[];
  relationships: PositionedErRelationship[];
}

// ============================================================================
// XYChart & Pie Chart AST
// ============================================================================

export interface NumericRange {
  min: number;
  max: number;
}

export interface XYAxis {
  title?: string;
  categories?: string[];
  range?: NumericRange;
}

export type XYSeriesType = 'bar' | 'line';

export interface XYChartSeries {
  type: XYSeriesType;
  label?: string;
  data: number[];
}

export interface XYChart {
  title?: string;
  horizontal: boolean;
  xAxis: XYAxis;
  yAxis: XYAxis;
  series: XYChartSeries[];
}

export interface PieSlice {
  label: string;
  value: number;
}

export interface PieChart {
  title?: string;
  showData: boolean;
  slices: PieSlice[];
}

export type TextAnchor = 'start' | 'middle' | 'end';

export interface PositionedTitle {
  text: string;
  x: number;
  y: number;
}

export interface AxisTitle {
  text: string;
  x: number;
  y: number;
  rotate?: number;
}

export interface AxisLine {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

export interface AxisTick {
  label: string;
  x: number;
  y: number;
  tx: number;
  ty: number;
  labelX: number;
  labelY: number;
  textAnchor: TextAnchor;
}

export interface PositionedAxis {
  title?: AxisTitle;
  ticks: AxisTick[];
  line: AxisLine;
}

export interface PlotArea {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface PositionedBar {
  x: number;
  y: number;
  width: number;
  height: number;
  value: number;
  label?: string;
  seriesIndex: number;
  colorIndex: number;
}

export interface PositionedLinePoint {
  x: number;
  y: number;
  value: number;
  label?: string;
}

export interface PositionedLine {
  points: PositionedLinePoint[];
  seriesIndex: number;
  colorIndex: number;
}

export interface LegendItem {
  label: string;
  x: number;
  y: number;
  type: XYSeriesType;
  seriesIndex: number;
  colorIndex: number;
}

export interface PositionedXYChart {
  width: number;
  height: number;
  horizontal: boolean;
  title?: PositionedTitle;
  xAxis: PositionedAxis;
  yAxis: PositionedAxis;
  plotArea: PlotArea;
  bars: PositionedBar[];
  lines: PositionedLine[];
  gridLines: AxisLine[];
  legend: LegendItem[];
}

export interface PositionedPieSlice {
  label: string;
  value: number;
  percentage: number;
  startAngle: number;
  endAngle: number;
  labelX: number;
  labelY: number;
  colorIndex: number;
}

export interface PositionedPieLegendItem {
  label: string;
  value: number;
  percentage: number;
  x: number;
  y: number;
  colorIndex: number;
}

export interface PositionedPieChart {
  width: number;
  height: number;
  title?: PositionedTitle;
  cx: number;
  cy: number;
  radius: number;
  showData: boolean;
  slices: PositionedPieSlice[];
  legend: PositionedPieLegendItem[];
}

export type PositionedDiagram =
  | ({ diagramType: 'flowchart' } & PositionedGraph)
  | ({ diagramType: 'state' } & PositionedGraph)
  | ({ diagramType: 'sequence' } & PositionedSequenceDiagram)
  | ({ diagramType: 'class' } & PositionedClassDiagram)
  | ({ diagramType: 'er' } & PositionedErDiagram)
  | ({ diagramType: 'xychart' } & PositionedXYChart)
  | ({ diagramType: 'pie' } & PositionedPieChart);

export type Diagram =
  | ({ diagramType: 'flowchart' } & MermaidGraph)
  | ({ diagramType: 'sequence' } & SequenceDiagram)
  | ({ diagramType: 'class' } & ClassDiagram)
  | ({ diagramType: 'er' } & ErDiagram)
  | ({ diagramType: 'xychart' } & XYChart)
  | ({ diagramType: 'pie' } & PieChart);

// ============================================================================
// Themes, Options, Diagnostics & Errors
// ============================================================================

export interface DiagramColors {
  /** Background color -> CSS variable --bg */
  bg: string;
  /** Foreground / primary text color -> CSS variable --fg */
  fg: string;
  /** Edge/connector color -> CSS variable --line */
  line?: string;
  /** Arrow heads, highlights, special nodes -> CSS variable --accent */
  accent?: string;
  /** Secondary text, edge labels -> CSS variable --muted */
  muted?: string;
  /** Node/box fill tint -> CSS variable --surface */
  surface?: string;
  /** Node/group stroke color -> CSS variable --border */
  border?: string;
}

export interface RenderOptions {
  /** Optional built-in theme name (explicit color fields override theme defaults). */
  theme?: ThemeName;
  /** Background color -> CSS variable --bg. Default: '#FFFFFF' */
  bg?: string;
  /** Foreground / primary text color -> CSS variable --fg. Default: '#27272A' */
  fg?: string;
  /** Edge/connector color -> CSS variable --line */
  line?: string;
  /** Arrow heads, highlights -> CSS variable --accent */
  accent?: string;
  /** Secondary text, edge labels -> CSS variable --muted */
  muted?: string;
  /** Node/box fill tint -> CSS variable --surface */
  surface?: string;
  /** Node/group stroke color -> CSS variable --border */
  border?: string;
  /** Subgraph/group container background -> CSS variable --group-fill */
  groupFill?: string;
  /** Subgraph/class/ER/sequence header tint -> CSS variable --group-hdr */
  groupHeader?: string;
  /** Interior divider stroke (class/ER rows, separators) -> CSS variable --inner-stroke */
  innerStroke?: string;
  /** ER key badge (PK/FK/UK) fill -> CSS variable --key-badge */
  keyBadge?: string;
  /** Custom series colors for XYChart & Pie -> CSS variables --series-1..N (supports hex or var(--...)) */
  palette?: string[];
  /** Font family for all text. Default: 'Inter' */
  font?: string;
  /** Canvas padding in px. Default: 40 */
  padding?: number;
  /** Horizontal spacing between sibling nodes. Default: 24 */
  nodeSpacing?: number;
  /** Vertical spacing between layers. Default: 40 */
  layerSpacing?: number;
  /** Spacing between disconnected components. Default: nodeSpacing (24) */
  componentSpacing?: number;
  /** Render with transparent background (no background style on SVG). Default: false */
  transparent?: boolean;
  /** Enable hover tooltips on chart data points (xychart only). Default: false */
  interactive?: boolean;
  /** Upgrade: controls `<style>` scoping vs omission. Default: 'scoped' */
  styleMode?: StyleMode;
  /** Upgrade: controls SVG edge curve style ('rounded' | 'linear' | 'basis'). Default: 'rounded' */
  curve?: CurveStyle;
  /** Upgrade: whether to include Google Fonts `@import` in `<style>`. Default: false */
  embedFontImports?: boolean;
  /** Upgrade: accessible label for `<svg role="img" aria-label="...">`. */
  ariaLabel?: string;
  /** Upgrade: explicit deterministic CSS/marker scope ID prefix. */
  idPrefix?: string;
}

export interface Diagnostic {
  line?: number | null;
  column?: number | null;
  code: string;
  message: string;
}

export interface RenderOutput {
  svg: string;
  width: number;
  height: number;
  diagramType: DiagramType;
  warnings: Diagnostic[];
}

export interface ShikiThemeLike {
  type?: string;
  colors?: Record<string, string | null | undefined>;
  tokenColors?: Array<{
    scope?: string | string[] | null;
    settings?: {
      foreground?: string | null;
    };
  }>;
}

export interface AsciiTheme {
  fg: string;
  border: string;
  line: string;
  arrow: string;
  accent?: string;
  bg?: string;
  corner?: string;
  junction?: string;
  /** Custom series colors for ASCII/Unicode/HTML XYChart & Pie charts (supports hex, or CSS var(...) in HTML mode). */
  palette?: string[];
}

export type ColorMode = 'none' | 'auto' | 'ansi16' | 'ansi256' | 'truecolor' | 'html';

export interface AsciiRenderOptions {
  /** true = pure ASCII (+,-,|,>), false = Unicode box-drawing (┌,─,│,►). Default: false */
  useAscii?: boolean;
  /** Horizontal spacing between nodes. Default: 5 */
  paddingX?: number;
  /** Vertical spacing between nodes. Default: 5 */
  paddingY?: number;
  /** Padding inside node boxes. Default: 1 */
  boxBorderPadding?: number;
  /** Color mode: 'none' | 'auto' | 'ansi16' | 'ansi256' | 'truecolor' | 'html'. Default: 'none' */
  colorMode?: ColorMode;
  /** Partial ASCII theme overrides or a built-in theme name. */
  theme?: Partial<AsciiTheme> | ThemeName;
}

export type MermaidErrorKind =
  | 'emptyInput'
  | 'unsupportedDiagram'
  | 'parse'
  | 'layout'
  | 'render';

export interface MermaidErrorDetail {
  kind: MermaidErrorKind;
  line?: number;
  column?: number | null;
  message?: string;
  snippet?: string | null;
  header?: string;
}

export declare class MermaidError extends Error {
  readonly kind: MermaidErrorKind | string;
  readonly line?: number;
  readonly column?: number;
  readonly snippet?: string;
  readonly header?: string;
  readonly detail?: MermaidErrorDetail | Record<string, unknown>;
  constructor(message: string, detail?: MermaidErrorDetail | Record<string, unknown>);
}

export type MerloomError = MermaidError;
export declare const MerloomError: typeof MermaidError;

export type WasmSource =
  | URL
  | string
  | ArrayBuffer
  | ArrayBufferView
  | Response
  | WebAssembly.Module;

export declare const DEFAULTS: Readonly<{
  bg: '#FFFFFF';
  fg: '#27272A';
}>;

export declare const THEMES: Readonly<{
  'zinc-light': Readonly<DiagramColors>;
  'zinc-dark': Readonly<DiagramColors>;
  'tokyo-night': Readonly<DiagramColors>;
  'tokyo-night-storm': Readonly<DiagramColors>;
  'tokyo-night-light': Readonly<DiagramColors>;
  'catppuccin-mocha': Readonly<DiagramColors>;
  'catppuccin-latte': Readonly<DiagramColors>;
  nord: Readonly<DiagramColors>;
  'nord-light': Readonly<DiagramColors>;
  dracula: Readonly<DiagramColors>;
  'github-light': Readonly<DiagramColors>;
  'github-dark': Readonly<DiagramColors>;
  'solarized-light': Readonly<DiagramColors>;
  'solarized-dark': Readonly<DiagramColors>;
  'one-dark': Readonly<DiagramColors>;
  'everforest-light': Readonly<DiagramColors>;
  'everforest-dark': Readonly<DiagramColors>;
}>;

export type ThemeName = keyof typeof THEMES;

export declare function initWasm(wasmSource?: WasmSource): Promise<void>;
export declare function renderMermaidSVG(text: string, options?: RenderOptions): string;
export declare function renderMermaidSVGDetailed(text: string, options?: RenderOptions): RenderOutput;
export declare function renderMermaidSVGAsync(text: string, options?: RenderOptions): Promise<string>;
export declare const renderMermaidSync: typeof renderMermaidSVG;
export declare const renderMermaid: typeof renderMermaidSVGAsync;
export declare function renderMermaidASCII(text: string, options?: AsciiRenderOptions): string;
export declare const renderMermaidAscii: typeof renderMermaidASCII;
export declare function parseMermaid(text: string): Diagram;
export declare function layoutMermaid(text: string, options?: RenderOptions): PositionedDiagram;
export declare function fromShikiTheme(theme: ShikiThemeLike): DiagramColors;
export declare function getBuiltinThemes(): Record<string, DiagramColors>;
