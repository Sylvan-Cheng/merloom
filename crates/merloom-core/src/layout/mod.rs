mod bounds;
pub mod class_diagram;
pub mod er_diagram;
pub mod flowchart;
pub mod pie;
pub mod routing;
pub mod sequence;
pub mod sugiyama;
pub mod xychart;

#[cfg(test)]
pub(crate) fn assert_boxes_overlap_free(boxes: &[(&str, f64, f64, f64, f64)]) {
    for (i, &(id_a, ax, ay, aw, ah)) in boxes.iter().enumerate() {
        assert!(
            ax.is_finite() && ay.is_finite() && aw > 0.0 && ah > 0.0,
            "Box '{id_a}' has invalid bounds: ({ax}, {ay}, {aw}x{ah})"
        );
        for &(id_b, bx, by, bw, bh) in &boxes[i + 1..] {
            let ox = ax < bx + bw - 1e-3 && bx < ax + aw - 1e-3;
            let oy = ay < by + bh - 1e-3 && by < ay + ah - 1e-3;
            assert!(
                !(ox && oy),
                "Overlap detected between '{id_a}' ({ax:.1},{ay:.1},{aw:.1}x{ah:.1}) and '{id_b}' ({bx:.1},{by:.1},{bw:.1}x{bh:.1})"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::parse_mermaid;
    use crate::types::{Diagram, PositionedGraph, RenderOptions};

    fn assert_no_overlaps_and_finite(pg: &PositionedGraph) {
        assert!(pg.width.is_finite() && pg.width > 0.0);
        assert!(pg.height.is_finite() && pg.height > 0.0);
        let boxes: Vec<(&str, f64, f64, f64, f64)> = pg
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.x, n.y, n.width, n.height))
            .collect();
        super::assert_boxes_overlap_free(&boxes);
        for e in &pg.edges {
            assert!(
                e.points.len() >= 2,
                "Edge {} -> {} must have >= 2 points",
                e.source,
                e.target
            );
            for p in &e.points {
                assert!(p.x.is_finite() && p.y.is_finite());
            }
        }
    }

    #[test]
    fn parsed_blog_zh_diagrams_layout_cleanly_end_to_end() {
        let opts = RenderOptions::default();

        // 1. Flowchart with diamond & skip edge
        let d1 = parse_mermaid(
            r#"graph TD
    A[开始] --> B{检查条件}
    B -->|满足| C[执行操作]
    B -->|不满足| D[结束]
    C --> D"#,
        )
        .unwrap();
        if let Diagram::Flowchart(g) = d1 {
            let pg = super::flowchart::layout_flowchart(&g, &opts).unwrap();
            assert_eq!(pg.nodes.len(), 4);
            assert_no_overlaps_and_finite(&pg);
        } else {
            panic!("Expected Flowchart");
        }

        // 2. Semantic flowchart with multi-layer cycle (Fix --> Check)
        let d2 = parse_mermaid(
            r#"graph TD
    Start[开始编译] --> Check{检查语法}
    Check -->|通过| Build[构建产物]
    Check -->|失败| Err[编译错误]
    Build --> Test{运行测试}
    Test -->|通过| Deploy[部署上线]
    Test -->|失败| Fix[修复代码]
    Err --> Fix
    Fix --> Check
    classDef ok fill:var(--diagram-success),color:var(--diagram-bg)
    class Start,Build,Deploy ok"#,
        )
        .unwrap();
        if let Diagram::Flowchart(g) = d2 {
            let pg = super::flowchart::layout_flowchart(&g, &opts).unwrap();
            assert_eq!(pg.nodes.len(), 7);
            assert_no_overlaps_and_finite(&pg);
            // Fix --> Check back-edge must wrap outside with >= 4 points!
            let fix_back = pg
                .edges
                .iter()
                .find(|e| e.source == "Fix" && e.target == "Check")
                .unwrap();
            assert!(fix_back.points.len() >= 4);
        } else {
            panic!("Expected Flowchart");
        }

        // 3. State diagram with CJK cycle (失败 --> 空闲: 重试)
        let d3 = parse_mermaid(
            r#"stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 开始
    处理中 --> 完成: 成功
    处理中 --> 失败: 出错
    失败 --> 空闲: 重试
    完成 --> [*]"#,
        )
        .unwrap();
        if let Diagram::Flowchart(g) = d3 {
            let pg = super::flowchart::layout_flowchart(&g, &opts).unwrap();
            assert_no_overlaps_and_finite(&pg);
            let retry = pg
                .edges
                .iter()
                .find(|e| e.source == "失败" && e.target == "空闲")
                .unwrap();
            assert!(retry.points.len() >= 4);
            assert!(retry.label_position.is_some());
        } else {
            panic!("Expected State Flowchart");
        }

        // 4. Sequence diagram with CJK participants
        let d4 = parse_mermaid(
            r#"sequenceDiagram
    participant 客户端
    participant 服务器
    participant 数据库
    客户端->>服务器: 发送请求
    服务器->>数据库: 查询数据
    数据库-->>服务器: 返回结果
    服务器-->>客户端: 响应数据"#,
        )
        .unwrap();
        if let Diagram::Sequence(s) = d4 {
            let ps = super::sequence::layout_sequence(&s, &opts).unwrap();
            assert_eq!(ps.actors.len(), 3);
            assert_eq!(ps.messages.len(), 4);
            assert!(ps.width > 200.0 && ps.height > 150.0);
        } else {
            panic!("Expected Sequence");
        }

        // 5. Class diagram
        let d5 = parse_mermaid(
            r#"classDiagram
    Animal <|-- Duck
    Animal <|-- Fish
    Animal: +int age
    Animal: +String gender
    Animal: +isMammal() bool
    Duck: +String beakColor
    Duck: +swim()
    Fish: -int size"#,
        )
        .unwrap();
        if let Diagram::Class(c) = d5 {
            let pc = super::class_diagram::layout_class_diagram(&c, &opts).unwrap();
            assert_eq!(pc.classes.len(), 3);
            assert_eq!(pc.relationships.len(), 2);
            assert!(pc.width.is_finite() && pc.height.is_finite());
        } else {
            panic!("Expected Class");
        }

        // 6. ER diagram
        let d6 = parse_mermaid(
            r#"erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE-ITEM : contains
    CUSTOMER {
        string name PK
        string email UK
    }"#,
        )
        .unwrap();
        if let Diagram::Er(er) = d6 {
            let pe = super::er_diagram::layout_er_diagram(&er, &opts).unwrap();
            assert_eq!(pe.entities.len(), 3);
            assert_eq!(pe.relationships.len(), 2);
            assert!(pe.width.is_finite() && pe.height.is_finite());
        } else {
            panic!("Expected ER");
        }

        // 7. XYChart
        let d7 = parse_mermaid(
            r#"xychart-beta
    title "月度访问量"
    x-axis [一月, 二月, 三月, 四月]
    y-axis "次数" 0 --> 500
    bar [120, 260, 380, 450]
    line [100, 240, 350, 470]"#,
        )
        .unwrap();
        if let Diagram::XYChart(xy) = d7 {
            let pxy = super::xychart::layout_xychart(&xy, &opts).unwrap();
            assert_eq!(pxy.bars.len(), 4);
            assert_eq!(pxy.lines.len(), 1);
            assert!(pxy.width.is_finite() && pxy.height.is_finite());
        } else {
            panic!("Expected XYChart");
        }

        // 8. Pie chart
        let d8 = parse_mermaid(
            r#"pie showData
    title 技术分布
    "Rust" : 65
    "TypeScript" : 25
    "CSS" : 10"#,
        )
        .unwrap();
        if let Diagram::Pie(pie) = d8 {
            let ppie = super::pie::layout_pie_chart(&pie, &opts).unwrap();
            assert_eq!(ppie.slices.len(), 3);
            assert_eq!(ppie.legend.len(), 3);
            assert!(ppie.width.is_finite() && ppie.height.is_finite());
        } else {
            panic!("Expected Pie");
        }
    }

    #[test]
    fn showcase_flowchart_back_edge_clears_subgraph_header_band() {
        let d = parse_mermaid(
            r#"flowchart TD
    subgraph Pipeline["Build Pipeline"]
      direction LR
      A([Trigger]) --> B[Parse AST]
      B --> C{Valid?}
      C -->|Yes| D[(Cache)]
      C -->|No| E{{Lint Error}}
    end
    D ==> F[[Sugiyama Layout]]
    F -.-> G((SVG Output))
    E --> B"#,
        )
        .unwrap();
        let Diagram::Flowchart(g) = d else {
            panic!("Expected Flowchart");
        };
        let pg = super::flowchart::layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_no_overlaps_and_finite(&pg);

        let pipeline = pg.groups.iter().find(|gr| gr.id == "Pipeline").unwrap();
        let header_bottom = pipeline.y + crate::text_metrics::GROUP_HEADER_HEIGHT;
        let back = pg
            .edges
            .iter()
            .find(|e| e.source == "E" && e.target == "B")
            .unwrap();
        assert!(
            back.points.len() >= 4,
            "E -> B should route cleanly around: {:?}",
            back.points
        );
        for p in &back.points {
            assert!(
                p.y >= header_bottom + 8.0,
                "Internal back-edge point ({:.1}, {:.1}) touches Build Pipeline header band (bottom={:.1})!",
                p.x,
                p.y,
                header_bottom
            );
            assert!(
                p.y <= pipeline.y + pipeline.height - 2.0,
                "Internal back-edge point ({:.1}, {:.1}) pokes past Pipeline bottom ({:.1})!",
                p.x,
                p.y,
                pipeline.y + pipeline.height
            );
        }
    }

    #[test]
    fn showcase_state_diagram_drops_straight_with_generous_label_clearance() {
        let d = parse_mermaid(
            r#"stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 收到请求
    state 处理中 {
      [*] --> 解析
      解析 --> 布局
      布局 --> 渲染
      渲染 --> [*]
    }
    处理中 --> 完成: 成功
    处理中 --> 失败: 超时
    失败 --> 空闲: 重试
    完成 --> [*]"#,
        )
        .unwrap();
        let Diagram::Flowchart(g) = d else {
            panic!("Expected State Flowchart");
        };
        let pg = super::flowchart::layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_no_overlaps_and_finite(&pg);

        let req_edge = pg
            .edges
            .iter()
            .find(|e| e.source == "空闲" && e.target == "处理中")
            .unwrap();
        // Must be a clean straight 2-point vertical drop (zero micro-jog)!
        assert_eq!(
            req_edge.points.len(),
            2,
            "空闲 --> 处理中 should drop straight with 2 points, got {:?}",
            req_edge.points
        );
        assert!((req_edge.points[0].x - req_edge.points[1].x).abs() < 1e-3);

        // Label "收到请求" must have generous clearance above 处理中's top border!
        let proc_group = pg.groups.iter().find(|gr| gr.id == "处理中").unwrap();
        let lbl = req_edge.label_position.unwrap();
        let clearance_to_target = proc_group.y - lbl.y;
        assert!(
            clearance_to_target >= 22.0,
            "Label center ({:.1}) too tight against 处理中 top ({:.1}): clearance={:.1}",
            lbl.y,
            proc_group.y,
            clearance_to_target
        );

        // R6: State machine `处理中` children `完成`/`失败` must be symmetrically balanced (< 4.0px drift)!
        let done = pg.nodes.iter().find(|n| n.id == "完成").unwrap();
        let fail = pg.nodes.iter().find(|n| n.id == "失败").unwrap();
        let proc_cx = proc_group.x + proc_group.width * 0.5;
        let done_cx = done.x + done.width * 0.5;
        let fail_cx = fail.x + fail.width * 0.5;
        let drift = ((done_cx + fail_cx) * 0.5 - proc_cx).abs();
        assert!(
            drift < 4.0,
            "完成 (cx={done_cx:.1}) and 失败 (cx={fail_cx:.1}) drifted from 处理中 (cx={proc_cx:.1}): drift={drift:.2}px"
        );

        // R4: Target-Projected Direct-Drop ports make 处理中 -> 完成 and 处理中 -> 失败 drop straight!
        for target_id in ["完成", "失败"] {
            let e = pg
                .edges
                .iter()
                .find(|e| e.source == "处理中" && e.target == target_id)
                .unwrap();
            assert_eq!(
                e.points.len(),
                2,
                "处理中 -> {target_id} should drop straight with 2 points, got {:?}",
                e.points
            );
            assert!(
                (e.points[0].x - e.points[1].x).abs() < 1e-3,
                "处理中 -> {target_id} must be vertical: {:?}",
                e.points
            );
        }

        assert_zero_edges_pierce_non_endpoint_nodes(&pg);
    }

    fn seg_hits_inset_box(
        a: crate::types::Point,
        b: crate::types::Point,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> bool {
        let rx = x + 1.0;
        let ry = y + 1.0;
        let rw = (w - 2.0).max(0.0);
        let rh = (h - 2.0).max(0.0);
        if rw <= 0.0 || rh <= 0.0 {
            return false;
        }
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let mut t0 = 0.0_f64;
        let mut t1 = 1.0_f64;
        for (p, q) in [
            (-dx, a.x - rx),
            (dx, rx + rw - a.x),
            (-dy, a.y - ry),
            (dy, ry + rh - a.y),
        ] {
            if p.abs() < 1e-12 {
                if q < 0.0 {
                    return false;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    if t > t1 {
                        return false;
                    }
                    if t > t0 {
                        t0 = t;
                    }
                } else {
                    if t < t0 {
                        return false;
                    }
                    if t < t1 {
                        t1 = t;
                    }
                }
            }
        }
        t1 > t0 + 1e-6
    }

    fn assert_zero_edges_pierce_non_endpoint_nodes(pg: &PositionedGraph) {
        for e in &pg.edges {
            for seg in e.points.windows(2) {
                for n in &pg.nodes {
                    if n.id == e.source || n.id == e.target {
                        continue;
                    }
                    assert!(
                        !seg_hits_inset_box(seg[0], seg[1], n.x, n.y, n.width, n.height),
                        "Edge {} -> {} segment ({:.1},{:.1})->({:.1},{:.1}) pierces node '{}' ({:.1},{:.1},{:.1}x{:.1})! full={:?}",
                        e.source,
                        e.target,
                        seg[0].x,
                        seg[0].y,
                        seg[1].x,
                        seg[1].y,
                        n.id,
                        n.x,
                        n.y,
                        n.width,
                        n.height,
                        e.points
                    );
                }
            }
        }
    }

    #[test]
    fn showcase_build_pipeline_zero_pierced_nodes_and_valid_diamond_legs() {
        let d = parse_mermaid(
            r#"flowchart TD
    subgraph Pipeline["Build Pipeline"]
      direction LR
      A([Trigger]) --> B[Parse AST]
      B --> C{Valid?}
      C -->|Yes| D[(Cache)]
      C -->|No| E{{Lint Error}}
    end
    D ==> F[[Sugiyama Layout]]
    F -.-> G((SVG Output))
    E --> B"#,
        )
        .unwrap();
        let Diagram::Flowchart(g) = d else {
            panic!("Expected Flowchart");
        };
        let pg = super::flowchart::layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_no_overlaps_and_finite(&pg);
        assert_zero_edges_pierce_non_endpoint_nodes(&pg);

        // R2: Subgraph boundary affinity orders `Lint Error` (E) above `Cache` (D) so `D ==> F`
        // drops cleanly out the bottom without crossing `E -> B` or piercing `E`!
        let node_c = pg.nodes.iter().find(|n| n.id == "C").unwrap();
        let node_d = pg.nodes.iter().find(|n| n.id == "D").unwrap();
        let node_e = pg.nodes.iter().find(|n| n.id == "E").unwrap();
        assert!(
            node_e.y + node_e.height * 0.5 < node_d.y + node_d.height * 0.5,
            "Expected Lint Error (E, y={:.1}) above Cache (D, y={:.1})",
            node_e.y,
            node_d.y
        );

        // R5: `Valid?` diamond side-exit edges (C -> D and C -> E) must exit top/bottom vertices
        // with >= 14px outward vertical leg and never cut inward!
        for target_id in ["D", "E"] {
            let e = pg
                .edges
                .iter()
                .find(|e| e.source == "C" && e.target == target_id)
                .unwrap();
            assert!(
                e.points.len() >= 3,
                "Valid? -> {target_id} should take diamond side exit: {:?}",
                e.points
            );
            let leg = (e.points[1].y - e.points[0].y).abs();
            assert!(
                leg >= 14.0,
                "Valid? -> {target_id} vertical side-exit leg too short ({leg:.2}px): {:?}",
                e.points
            );
            // Must go outward away from diamond center (never inward!)
            let c_cy = node_c.y + node_c.height * 0.5;
            assert!(
                (e.points[1].y - c_cy).abs() > (e.points[0].y - c_cy).abs() + 10.0,
                "Valid? -> {target_id} cut inward! pts={:?}",
                e.points
            );
        }

        // Cross-subgraph edge `D ==> F` exits Pipeline cleanly vertically and turns in the open gap below it.
        let pipeline = pg.groups.iter().find(|gr| gr.id == "Pipeline").unwrap();
        let df = pg
            .edges
            .iter()
            .find(|e| e.source == "D" && e.target == "F")
            .unwrap();
        assert_eq!(df.points.len(), 4);
        assert!(
            df.points[1].y > pipeline.y + pipeline.height + 5.0,
            "D ==> F horizontal jog (y={:.1}) should sit cleanly below Pipeline bottom ({:.1})",
            df.points[1].y,
            pipeline.y + pipeline.height
        );
    }

    #[test]
    fn showcase_uml_engine_and_renderer_share_symmetric_bus_and_clean_labels() {
        let d = parse_mermaid(
            r#"classDiagram
    class Renderer {
      <<interface>>
      +render(ast) String
    }
    Renderer <|.. SvgRenderer : implements
    Renderer <|.. AsciiRenderer : implements
    Engine *-- Parser : owns
    Engine o-- Theme : uses
    Engine --> Renderer : dispatches
    Parser: +parse(input) Diagram
    Theme: +String bg
    Theme: +String fg"#,
        )
        .unwrap();
        let Diagram::Class(c) = d else {
            panic!("Expected ClassDiagram");
        };
        let pc = super::class_diagram::layout_class_diagram(&c, &RenderOptions::default()).unwrap();

        // 1. Renderer's 2 realization branches share exact symmetric bus_y!
        let r_svg = pc
            .relationships
            .iter()
            .find(|r| r.from == "Renderer" && r.to == "SvgRenderer")
            .unwrap();
        let r_ascii = pc
            .relationships
            .iter()
            .find(|r| r.from == "Renderer" && r.to == "AsciiRenderer")
            .unwrap();
        assert_eq!(
            r_svg.points.len(),
            4,
            "Renderer->SvgRenderer: {:?}",
            r_svg.points
        );
        assert_eq!(
            r_ascii.points.len(),
            4,
            "Renderer->AsciiRenderer: {:?}",
            r_ascii.points
        );
        assert!(
            (r_svg.points[1].y - r_ascii.points[1].y).abs() < 1e-3,
            "Renderer 2-branch bus_y mismatch: svg={:.2} vs ascii={:.2}",
            r_svg.points[1].y,
            r_ascii.points[1].y
        );
        // Renderer's 2 hollow triangle ports spread cleanly >= 30px apart!
        assert!(
            (r_svg.points[0].x - r_ascii.points[0].x).abs() >= 30.0 - 1e-3,
            "Renderer ports too cramped: {:.2} vs {:.2}",
            r_svg.points[0].x,
            r_ascii.points[0].x
        );

        // 2. Engine's outer branches share exact symmetric bus_y!
        let eng_rels: Vec<_> = pc
            .relationships
            .iter()
            .filter(|r| r.from == "Engine")
            .collect();
        assert_eq!(eng_rels.len(), 3);
        let mut eng_ports: Vec<f64> = eng_rels.iter().map(|r| r.points[0].x).collect();
        eng_ports.sort_by(f64::total_cmp);
        for pair in eng_ports.windows(2) {
            assert!(
                pair[1] - pair[0] >= 24.0,
                "Engine ports too cramped: {eng_ports:?}"
            );
        }
        let jogged_eng: Vec<_> = eng_rels.iter().filter(|r| r.points.len() == 4).collect();
        if jogged_eng.len() >= 2 {
            // Outer opposite branches (leftmost and rightmost) share exact bus_y!
            let mut by_dst_x = jogged_eng.clone();
            by_dst_x.sort_by(|a, b| {
                a.points
                    .last()
                    .unwrap()
                    .x
                    .total_cmp(&b.points.last().unwrap().x)
            });
            let left_bus = by_dst_x.first().unwrap().points[1].y;
            let right_bus = by_dst_x.last().unwrap().points[1].y;
            assert!(
                (left_bus - right_bus).abs() < 1e-3,
                "Engine opposite branches should share symmetric bus_y: left={left_bus:.2}, right={right_bus:.2}, all={:?}",
                eng_rels
                    .iter()
                    .map(|r| (&r.to, &r.points))
                    .collect::<Vec<_>>()
            );
        }

        // 3. Zero label-vs-other-edge collisions across ALL UML relationships!
        for (i, rel) in pc.relationships.iter().enumerate() {
            let Some(lbl_pos) = rel.label_position else {
                continue;
            };
            let lbl_text = rel.label.as_deref().unwrap_or("");
            let m = crate::text_metrics::measure_multiline_text(
                lbl_text,
                crate::text_metrics::FONT_SIZE_EDGE,
                crate::text_metrics::FONT_WEIGHT_EDGE,
            );
            let lx = lbl_pos.x - (m.width + 6.0) * 0.5;
            let ly = lbl_pos.y - (m.height + 4.0) * 0.5;
            let lw = m.width + 6.0;
            let lh = m.height + 4.0;
            for (j, other) in pc.relationships.iter().enumerate() {
                if i == j {
                    continue;
                }
                for seg in other.points.windows(2) {
                    assert!(
                        !seg_hits_inset_box(seg[0], seg[1], lx, ly, lw, lh),
                        "UML label '{}' on {}->{} collides with {}->{} segment {:?}!",
                        lbl_text,
                        rel.from,
                        rel.to,
                        other.from,
                        other.to,
                        seg
                    );
                }
            }
        }
    }

    #[test]
    fn uml_inheritance_and_realization_marker_at_to_ranks_base_above_sub() {
        let d = parse_mermaid(
            r#"classDiagram
    Duck --|> Animal
    SvgRenderer ..|> Renderer"#,
        )
        .unwrap();
        let Diagram::Class(c) = d else {
            panic!("Expected ClassDiagram");
        };
        let pc = super::class_diagram::layout_class_diagram(&c, &RenderOptions::default()).unwrap();
        let animal = pc.classes.iter().find(|n| n.id == "Animal").unwrap();
        let duck = pc.classes.iter().find(|n| n.id == "Duck").unwrap();
        assert!(
            animal.y < duck.y,
            "Base class Animal (y={:.1}) must rank above subclass Duck (y={:.1})",
            animal.y,
            duck.y
        );
        let rel = pc
            .relationships
            .iter()
            .find(|r| r.from == "Duck" && r.to == "Animal")
            .unwrap();
        // Polyline runs from Duck (lower y = higher value) up to Animal (smaller y)!
        assert!(
            rel.points.first().unwrap().y > rel.points.last().unwrap().y,
            "Reversed polyline should run Duck -> Animal: {:?}",
            rel.points
        );

        let renderer = pc.classes.iter().find(|n| n.id == "Renderer").unwrap();
        let svg_r = pc.classes.iter().find(|n| n.id == "SvgRenderer").unwrap();
        assert!(
            renderer.y < svg_r.y,
            "Interface Renderer (y={:.1}) must rank above SvgRenderer (y={:.1})",
            renderer.y,
            svg_r.y
        );
    }

    #[test]
    fn blog_semantic_flowchart_diamonds_have_clean_side_legs_and_straight_spine() {
        let d = parse_mermaid(
            r#"graph TD
    Start[开始编译] --> Check{检查语法}
    Check -->|通过| Build[构建产物]
    Check -->|失败| Err[编译错误]
    Build --> Test{运行测试}
    Test -->|通过| Deploy[部署上线]
    Test -->|失败| Fix[修复代码]
    Err --> Fix
    Fix --> Check"#,
        )
        .unwrap();
        let Diagram::Flowchart(g) = d else {
            panic!("Expected Flowchart");
        };
        let pg = super::flowchart::layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_no_overlaps_and_finite(&pg);
        assert_zero_edges_pierce_non_endpoint_nodes(&pg);

        // Check & Test diamond side-exit edges never cut inward and have >= 14px horizontal leg!
        for (src_id, dst_id) in [
            ("Check", "Build"),
            ("Check", "Err"),
            ("Test", "Deploy"),
            ("Test", "Fix"),
        ] {
            let src = pg.nodes.iter().find(|n| n.id == src_id).unwrap();
            let e = pg
                .edges
                .iter()
                .find(|e| e.source == src_id && e.target == dst_id)
                .unwrap();
            let src_cx = src.x + src.width * 0.5;
            let src_cy = src.y + src.height * 0.5;
            // If it exited a side vertex (p0.y near src_cy), verify outward direction and >= 14px leg!
            if (e.points[0].y - src_cy).abs() < 2.0 {
                let leg = (e.points[1].x - e.points[0].x).abs();
                assert!(
                    leg >= 14.0,
                    "Diamond side-exit {src_id} -> {dst_id} horizontal leg too short ({leg:.2}px): {:?}",
                    e.points
                );
                assert!(
                    (e.points[1].x - src_cx).abs() > (e.points[0].x - src_cx).abs() + 10.0,
                    "Diamond side-exit {src_id} -> {dst_id} cut inward! pts={:?}",
                    e.points
                );
            }
        }

        // R3 + R6: Build -> Test drops straight!
        let bt = pg
            .edges
            .iter()
            .find(|e| e.source == "Build" && e.target == "Test")
            .unwrap();
        assert_eq!(
            bt.points.len(),
            2,
            "Build -> Test should be dead straight (2 points): {:?}",
            bt.points
        );
        assert!((bt.points[0].x - bt.points[1].x).abs() < 1e-3);

        // R3: Err -> Fix collapses cleanly (no 6-point multi-layer dummy staircase)!
        let ef = pg
            .edges
            .iter()
            .find(|e| e.source == "Err" && e.target == "Fix")
            .unwrap();
        assert!(
            ef.points.len() <= 4,
            "Err -> Fix should collapse multi-layer dummy staircase: {:?}",
            ef.points
        );

        // R1: `Test -->|失败| Fix` label must NOT slice `Err -> Fix`!
        let tf = pg
            .edges
            .iter()
            .find(|e| e.source == "Test" && e.target == "Fix")
            .unwrap();
        if let Some(lbl) = tf.label_position {
            let m = crate::text_metrics::measure_multiline_text(
                "失败",
                crate::text_metrics::FONT_SIZE_EDGE,
                crate::text_metrics::FONT_WEIGHT_EDGE,
            );
            let lx = lbl.x - (m.width + 6.0) * 0.5;
            let ly = lbl.y - (m.height + 4.0) * 0.5;
            for seg in ef.points.windows(2) {
                assert!(
                    !seg_hits_inset_box(seg[0], seg[1], lx, ly, m.width + 6.0, m.height + 4.0),
                    "Label '失败' ({:.1},{:.1}) slices Err -> Fix {:?}!",
                    lbl.x,
                    lbl.y,
                    seg
                );
            }
        }
    }

    #[test]
    fn showcase_er_author_and_tag_share_exact_bus_x() {
        let d = parse_mermaid(
            r#"erDiagram
    AUTHOR ||--o{ POST : writes
    POST ||--|{ TRANSLATION : has
    TAG }o--o{ POST : categorizes
    AUTHOR {
      uuid id PK
      string handle UK
      string name
    }
    POST {
      uuid id PK
      uuid author_id FK
      string slug UK
    }
    TRANSLATION {
      uuid post_id PK,FK
      string locale PK
      string title
    }"#,
        )
        .unwrap();
        let Diagram::Er(er) = d else {
            panic!("Expected ErDiagram");
        };
        let pe = super::er_diagram::layout_er_diagram(&er, &RenderOptions::default()).unwrap();
        let writes = pe
            .relationships
            .iter()
            .find(|r| r.entity1 == "AUTHOR" && r.entity2 == "POST")
            .unwrap();
        let cats = pe
            .relationships
            .iter()
            .find(|r| r.entity1 == "TAG" && r.entity2 == "POST")
            .unwrap();
        assert_eq!(writes.points.len(), 4);
        assert_eq!(cats.points.len(), 4);
        assert!(
            (writes.points[1].x - cats.points[1].x).abs() < 1e-3,
            "AUTHOR and TAG branches into POST must share exact bus_x: writes={:.2} vs cats={:.2}",
            writes.points[1].x,
            cats.points[1].x
        );
    }
}
