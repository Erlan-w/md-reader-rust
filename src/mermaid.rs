/// mermaid.rs — Lightweight native GPUI renderer for Mermaid diagrams.
///
/// Supports:
///   • `flowchart` / `graph` (`TD`, `TB`, `BT`, `LR`, `RL`)
///   • `sequenceDiagram` (participants, actors, solid/dashed arrows, self-calls)
///
/// Falls back gracefully to a styled source code card for unsupported diagram types.
use std::collections::{HashMap, VecDeque};

use gpui::{
    canvas, div, point, prelude::*, px, rgb, rgba, AnyElement, FontWeight, PathBuilder, Pixels,
    Point,
};

const BG_CARD: u32 = 0x12141a;
const CODE_BG: u32 = 0x0d0f14;
const SURFACE2: u32 = 0x1a1d26;
const BORDER: u32 = 0x252830;
const ACCENT: u32 = 0x5eead4;
const ACCENT2: u32 = 0xfbbf24;
const ACCENT_BORDER: u32 = 0x5eead440;
const TEXT: u32 = 0xe4e6ed;
const TEXT_SECONDARY: u32 = 0x8b8fa3;
const MUTED: u32 = 0x5a5e72;

/// Render a Mermaid block natively in GPUI.
pub fn render(block_id: usize, code: &str, mono_font: &'static str) -> AnyElement {
    let trimmed = code.trim();
    if let Some(first_line) = trimmed.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("%%")) {
        let lower = first_line.to_ascii_lowercase();
        if lower.starts_with("flowchart") || lower.starts_with("graph") {
            if let Some(graph) = parse_flowchart(trimmed) {
                return render_flowchart(block_id, &graph, mono_font);
            }
        } else if lower.starts_with("sequencediagram") {
            if let Some(seq) = parse_sequence(trimmed) {
                return render_sequence(block_id, &seq, mono_font);
            }
        }
    }

    render_fallback_source(code, mono_font)
}

fn render_fallback_source(code: &str, mono_font: &'static str) -> AnyElement {
    div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .bg(rgb(CODE_BG))
        .border_1()
        .border_color(rgba(ACCENT_BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(16.0))
                .py(px(7.0))
                .bg(rgb(BG_CARD))
                .border_b_1()
                .border_color(rgb(BORDER))
                .font_family(mono_font)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(ACCENT))
                .child("MERMAID DIAGRAM (source)"),
        )
        .child(
            div()
                .px(px(18.0))
                .py(px(14.0))
                .font_family(mono_font)
                .text_size(px(13.0))
                .line_height(px(21.5))
                .text_color(rgb(TEXT))
                .child(code.to_string()),
        )
        .into_any_element()
}

// ══════════════════════════════════════════════════════════════════════════════
// Flowchart / Graph
// ══════════════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlowDir {
    TopDown,
    BottomUp,
    LeftRight,
    RightLeft,
}

impl FlowDir {
    fn label(self) -> &'static str {
        match self {
            FlowDir::TopDown => "TD",
            FlowDir::BottomUp => "BT",
            FlowDir::LeftRight => "LR",
            FlowDir::RightLeft => "RL",
        }
    }

    fn is_horizontal(self) -> bool {
        matches!(self, FlowDir::LeftRight | FlowDir::RightLeft)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeShape {
    Rect,
    Rounded,
    Stadium,
    Diamond,
}

#[derive(Clone)]
struct FlowNode {
    label: String,
    shape: NodeShape,
}

#[derive(Clone)]
struct FlowEdge {
    from: usize,
    to: usize,
    label: Option<String>,
    dashed: bool,
    thick: bool,
    has_arrow: bool,
}

struct Flowchart {
    dir: FlowDir,
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
}

fn parse_flowchart(code: &str) -> Option<Flowchart> {
    let mut lines = code
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));

    let header = lines.next()?;
    let mut header_parts = header.split_whitespace();
    let _kw = header_parts.next()?;
    let dir = match header_parts.next().unwrap_or("TD").to_ascii_uppercase().as_str() {
        "LR" => FlowDir::LeftRight,
        "RL" => FlowDir::RightLeft,
        "BT" => FlowDir::BottomUp,
        _ => FlowDir::TopDown,
    };

    let mut nodes: Vec<FlowNode> = Vec::new();
    let mut node_map: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<FlowEdge> = Vec::new();

    for line in lines {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("subgraph")
            || lower == "end"
            || lower.starts_with("style ")
            || lower.starts_with("classdef ")
            || lower.starts_with("class ")
            || lower.starts_with("linkstyle ")
            || lower.starts_with("direction ")
            || lower.starts_with("click ")
        {
            continue;
        }

        // Strip trailing semicolon if present
        let line = line.trim_end_matches(';').trim();
        if line.is_empty() {
            continue;
        }

        let segments = split_flow_statement(line);
        if segments.is_empty() {
            continue;
        }

        let mut prev_idx: Option<usize> = None;
        for (node_spec, edge_spec) in segments {
            let spec = node_spec.trim();
            if spec.is_empty() {
                continue;
            }
            let curr_idx = upsert_node(&mut nodes, &mut node_map, spec);
            if let (Some(from), Some(edge)) = (prev_idx, edge_spec) {
                edges.push(FlowEdge {
                    from,
                    to: curr_idx,
                    label: edge.label,
                    dashed: edge.dashed,
                    thick: edge.thick,
                    has_arrow: edge.has_arrow,
                });
            }
            prev_idx = Some(curr_idx);
        }
    }

    if nodes.is_empty() {
        return None;
    }

    Some(Flowchart { dir, nodes, edges })
}

struct ParsedEdgeSpec {
    label: Option<String>,
    dashed: bool,
    thick: bool,
    has_arrow: bool,
}

/// Split a flowchart line like `A[Start] -->|Yes| B{Check} --> C(End)` into
/// `(node_token, incoming_edge_spec)` pairs.
fn split_flow_statement(line: &str) -> Vec<(String, Option<ParsedEdgeSpec>)> {
    let mut result = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut cur = String::new();
    let mut incoming: Option<ParsedEdgeSpec> = None;
    let mut bracket_depth: i32 = 0;
    let mut in_quotes = false;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
            i += 1;
            continue;
        }
        if !in_quotes {
            match ch {
                '[' | '(' | '{' => {
                    bracket_depth += 1;
                    cur.push(ch);
                    i += 1;
                    continue;
                }
                ']' | ')' | '}' => {
                    bracket_depth = (bracket_depth - 1).max(0);
                    cur.push(ch);
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }

        if !in_quotes && bracket_depth == 0 {
            if let Some((edge, consumed)) = try_parse_edge_at(&chars[i..]) {
                let node_str = cur.trim().to_string();
                if !node_str.is_empty() {
                    result.push((node_str, incoming.take()));
                }
                cur.clear();
                incoming = Some(edge);
                i += consumed;
                continue;
            }
        }

        cur.push(ch);
        i += 1;
    }

    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        result.push((tail, incoming));
    }

    result
}

fn try_parse_edge_at(slice: &[char]) -> Option<(ParsedEdgeSpec, usize)> {
    let s: String = slice.iter().collect();

    // Order matters: longest tokens first.
    let arrow_tokens = [
        ("-.->", true, false, true),
        ("--->", false, false, true),
        ("===>", false, true, true),
        ("-->", false, false, true),
        ("==>", false, true, true),
        ("---", false, false, false),
        ("===", false, true, false),
        ("-.-", true, false, false),
        ("->", false, false, true),
    ];

    // Check `-- label -->` syntax
    if let Some(rest) = s.strip_prefix("-- ") {
        if let Some(end_idx) = rest.find(" -->") {
            let label = rest[..end_idx].trim();
            let consumed = 3 + end_idx + 4;
            return Some((
                ParsedEdgeSpec {
                    label: if label.is_empty() {
                        None
                    } else {
                        Some(label.to_string())
                    },
                    dashed: false,
                    thick: false,
                    has_arrow: true,
                },
                consumed,
            ));
        }
    }

    // Check `-. label .->` syntax
    if let Some(rest) = s.strip_prefix("-. ") {
        if let Some(end_idx) = rest.find(" .->") {
            let label = rest[..end_idx].trim();
            let consumed = 3 + end_idx + 4;
            return Some((
                ParsedEdgeSpec {
                    label: if label.is_empty() {
                        None
                    } else {
                        Some(label.to_string())
                    },
                    dashed: true,
                    thick: false,
                    has_arrow: true,
                },
                consumed,
            ));
        }
    }

    for (tok, dashed, thick, has_arrow) in arrow_tokens {
        if let Some(after) = s.strip_prefix(tok) {
            let mut consumed = tok.chars().count();
            let mut label = None;

            // Optional `|label|` directly after arrow
            if let Some(after_bar) = after.strip_prefix('|') {
                if let Some(close_idx) = after_bar.find('|') {
                    let lbl = after_bar[..close_idx].trim();
                    if !lbl.is_empty() {
                        label = Some(lbl.to_string());
                    }
                    consumed += 1 + after_bar[..close_idx].chars().count() + 1;
                }
            }

            return Some((
                ParsedEdgeSpec {
                    label,
                    dashed,
                    thick,
                    has_arrow,
                },
                consumed,
            ));
        }
    }

    None
}

fn upsert_node(
    nodes: &mut Vec<FlowNode>,
    map: &mut HashMap<String, usize>,
    spec: &str,
) -> usize {
    let (id, parsed_label, shape) = parse_node_spec(spec);
    if let Some(&idx) = map.get(&id) {
        if let Some(lbl) = parsed_label {
            nodes[idx].label = lbl;
            nodes[idx].shape = shape;
        }
        return idx;
    }
    let idx = nodes.len();
    let label = parsed_label.unwrap_or_else(|| id.clone());
    nodes.push(FlowNode {
        label,
        shape,
    });
    map.insert(id, idx);
    idx
}

fn parse_node_spec(spec: &str) -> (String, Option<String>, NodeShape) {
    let spec = spec.trim();

    // Stadium: A([Label])
    if let Some((id, inner)) = extract_delimited(spec, "([", "])") {
        return (id, Some(strip_quotes(inner)), NodeShape::Stadium);
    }
    // Circle: A((Label))
    if let Some((id, inner)) = extract_delimited(spec, "((", "))") {
        return (id, Some(strip_quotes(inner)), NodeShape::Stadium);
    }
    // Diamond: A{Label}
    if let Some((id, inner)) = extract_delimited(spec, "{", "}") {
        return (id, Some(strip_quotes(inner)), NodeShape::Diamond);
    }
    // Rounded: A(Label)
    if let Some((id, inner)) = extract_delimited(spec, "(", ")") {
        return (id, Some(strip_quotes(inner)), NodeShape::Rounded);
    }
    // Rect: A[Label]
    if let Some((id, inner)) = extract_delimited(spec, "[", "]") {
        return (id, Some(strip_quotes(inner)), NodeShape::Rect);
    }

    (spec.to_string(), None, NodeShape::Rect)
}

fn extract_delimited<'a>(s: &'a str, open: &str, close: &str) -> Option<(String, &'a str)> {
    let open_pos = s.find(open)?;
    let id = s[..open_pos].trim();
    if id.is_empty() {
        return None;
    }
    let after_open = &s[open_pos + open.len()..];
    let inner = after_open.strip_suffix(close)?;
    Some((id.to_string(), inner.trim()))
}

fn strip_quotes(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

struct NodeLayout {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn compute_flowchart_layout(graph: &Flowchart) -> (Vec<NodeLayout>, f32, f32) {
    let n = graph.nodes.len();
    let mut in_deg = vec![0usize; n];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];

    for e in &graph.edges {
        if e.from != e.to {
            adj[e.from].push(e.to);
            in_deg[e.to] += 1;
        }
    }

    // Assign layer via Kahn topological pass (handles cycles safely).
    let mut layer = vec![0usize; n];
    let mut queue: VecDeque<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    let mut visited = 0usize;

    while let Some(u) = queue.pop_front() {
        visited += 1;
        for &v in &adj[u] {
            if layer[u] + 1 > layer[v] {
                layer[v] = layer[u] + 1;
            }
            in_deg[v] -= 1;
            if in_deg[v] == 0 {
                queue.push_back(v);
            }
        }
    }

    // If there are cycles, place remaining nodes on progressive layers.
    if visited < n {
        let max_existing = layer.iter().copied().max().unwrap_or(0);
        for (i, deg) in in_deg.iter().enumerate() {
            if *deg > 0 {
                layer[i] = max_existing.max(i % (max_existing + 2));
            }
        }
    }

    let max_layer = layer.iter().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (i, &l) in layer.iter().enumerate() {
        layers[l].push(i);
    }

    if matches!(graph.dir, FlowDir::BottomUp | FlowDir::RightLeft) {
        layers.reverse();
    }

    let pad = 28.0_f32;
    let gap_main = 56.0_f32;
    let gap_cross = 28.0_f32;
    let node_h = 40.0_f32;

    let widths: Vec<f32> = graph
        .nodes
        .iter()
        .map(|node| {
            let char_count = node.label.chars().count() as f32;
            (char_count * 7.6 + 34.0).clamp(96.0, 220.0)
        })
        .collect();

    let mut positions: Vec<NodeLayout> = (0..n)
        .map(|i| NodeLayout {
            x: 0.0,
            y: 0.0,
            w: widths[i],
            h: node_h,
        })
        .collect();

    let mut total_w = 0.0_f32;
    let mut total_h = 0.0_f32;

    if !graph.dir.is_horizontal() {
        let max_row_w = layers
            .iter()
            .map(|row| {
                let sum: f32 = row.iter().map(|&i| widths[i]).sum();
                sum + gap_cross * (row.len().saturating_sub(1) as f32)
            })
            .fold(0.0_f32, f32::max);

        total_w = (max_row_w + pad * 2.0).max(260.0);
        let mut y = pad;
        for row in &layers {
            let row_w: f32 = row.iter().map(|&i| widths[i]).sum::<f32>()
                + gap_cross * (row.len().saturating_sub(1) as f32);
            let mut x = (total_w - row_w) * 0.5;
            for &i in row {
                positions[i].x = x;
                positions[i].y = y;
                x += widths[i] + gap_cross;
            }
            y += node_h + gap_main;
        }
        total_h = y - gap_main + pad;
    } else {
        let max_col_h = layers
            .iter()
            .map(|col| col.len() as f32 * node_h + gap_cross * (col.len().saturating_sub(1) as f32))
            .fold(0.0_f32, f32::max);

        total_h = (max_col_h + pad * 2.0).max(120.0);
        let mut x = pad;
        for col in &layers {
            let col_w = col.iter().map(|&i| widths[i]).fold(96.0_f32, f32::max);
            let col_h = col.len() as f32 * node_h + gap_cross * (col.len().saturating_sub(1) as f32);
            let mut y = (total_h - col_h) * 0.5;
            for &i in col {
                positions[i].x = x + (col_w - widths[i]) * 0.5;
                positions[i].y = y;
                y += node_h + gap_cross;
            }
            x += col_w + gap_main;
        }
        total_w = x - gap_main + pad;
    }

    (positions, total_w, total_h)
}

fn render_flowchart(block_id: usize, graph: &Flowchart, mono_font: &'static str) -> AnyElement {
    let (layouts, total_w, total_h) = compute_flowchart_layout(graph);
    let horiz = graph.dir.is_horizontal();
    let reverse = matches!(graph.dir, FlowDir::BottomUp | FlowDir::RightLeft);

    // Precompute edge geometry so the canvas closure owns plain Copy structs.
    let mut edge_geoms: Vec<EdgeGeom> = Vec::with_capacity(graph.edges.len());
    let mut label_positions: Vec<(f32, f32, String)> = Vec::new();

    for e in &graph.edges {
        let from = &layouts[e.from];
        let to = &layouts[e.to];

        let (start, end) = if horiz {
            let going_right = (!reverse && to.x >= from.x) || (reverse && to.x > from.x);
            if going_right {
                (
                    (from.x + from.w, from.y + from.h * 0.5),
                    (to.x, to.y + to.h * 0.5),
                )
            } else {
                (
                    (from.x, from.y + from.h * 0.5),
                    (to.x + to.w, to.y + to.h * 0.5),
                )
            }
        } else {
            let going_down = (!reverse && to.y >= from.y) || (reverse && to.y > from.y);
            if going_down {
                (
                    (from.x + from.w * 0.5, from.y + from.h),
                    (to.x + to.w * 0.5, to.y),
                )
            } else {
                (
                    (from.x + from.w * 0.5, from.y),
                    (to.x + to.w * 0.5, to.y + to.h),
                )
            }
        };

        if let Some(lbl) = &e.label {
            label_positions.push(((start.0 + end.0) * 0.5, (start.1 + end.1) * 0.5, lbl.clone()));
        }

        edge_geoms.push(EdgeGeom {
            x1: start.0,
            y1: start.1,
            x2: end.0,
            y2: end.1,
            dashed: e.dashed,
            thick: e.thick,
            has_arrow: e.has_arrow,
        });
    }

    let edge_layer = canvas(
        |bounds, _window, _cx| bounds,
        move |bounds, _prepaint, window, _cx| {
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let stroke_color = rgb(ACCENT);

            for g in &edge_geoms {
                let p1 = point(ox + px(g.x1), oy + px(g.y1));
                let p2 = point(ox + px(g.x2), oy + px(g.y2));
                let width = if g.thick { 2.5 } else { 1.5 };

                if g.dashed {
                    paint_dashed_line(window, p1, p2, width, stroke_color.into());
                } else {
                    let mut b = PathBuilder::stroke(px(width));
                    b.move_to(p1);
                    b.line_to(p2);
                    if let Ok(path) = b.build() {
                        window.paint_path(path, stroke_color);
                    }
                }

                if g.has_arrow {
                    paint_arrowhead(window, p1, p2, 8.0, stroke_color.into());
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w(px(total_w))
    .h(px(total_h));

    let mut stage = div()
        .relative()
        .w(px(total_w))
        .h(px(total_h))
        .child(edge_layer);

    for (lx, ly, text) in label_positions {
        let est_w = (text.chars().count() as f32 * 6.5 + 14.0).max(32.0);
        stage = stage.child(
            div()
                .absolute()
                .left(px(lx - est_w * 0.5))
                .top(px(ly - 10.0))
                .px(px(6.0))
                .py(px(1.5))
                .rounded_sm()
                .bg(rgb(BG_CARD))
                .border_1()
                .border_color(rgb(BORDER))
                .text_size(px(10.0))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(text),
        );
    }

    for (i, node) in graph.nodes.iter().enumerate() {
        let l = &layouts[i];
        let border_col = match node.shape {
            NodeShape::Diamond => rgb(ACCENT2),
            _ => rgb(ACCENT),
        };
        let mut box_el = div()
            .absolute()
            .left(px(l.x))
            .top(px(l.y))
            .w(px(l.w))
            .h(px(l.h))
            .bg(rgb(SURFACE2))
            .border_1()
            .border_color(border_col)
            .flex()
            .items_center()
            .justify_center()
            .px(px(10.0))
            .text_size(px(12.0))
            .text_color(rgb(TEXT))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(node.label.clone());

        box_el = match node.shape {
            NodeShape::Rect => box_el.rounded_md(),
            NodeShape::Rounded => box_el.rounded_lg(),
            NodeShape::Stadium => box_el.rounded_full(),
            NodeShape::Diamond => box_el.rounded_sm().border_2(),
        };

        stage = stage.child(box_el);
    }

    div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgba(ACCENT_BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(16.0))
                .py(px(7.0))
                .bg(rgb(CODE_BG))
                .border_b_1()
                .border_color(rgb(BORDER))
                .font_family(mono_font)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(ACCENT))
                .child(format!("MERMAID · FLOWCHART ({})", graph.dir.label())),
        )
        .child(
            div()
                .id(("mermaid-flow", block_id))
                .w_full()
                .overflow_x_scroll()
                .flex()
                .justify_center()
                .p(px(12.0))
                .child(stage),
        )
        .into_any_element()
}

// ══════════════════════════════════════════════════════════════════════════════
// Sequence Diagram
// ══════════════════════════════════════════════════════════════════════════════

struct SeqParticipant {
    label: String,
}

struct SeqMessage {
    from: usize,
    to: usize,
    text: String,
    dashed: bool,
}

struct SequenceDiagram {
    participants: Vec<SeqParticipant>,
    messages: Vec<SeqMessage>,
}

fn parse_sequence(code: &str) -> Option<SequenceDiagram> {
    let mut participants: Vec<SeqParticipant> = Vec::new();
    let mut p_map: HashMap<String, usize> = HashMap::new();
    let mut messages: Vec<SeqMessage> = Vec::new();

    for raw_line in code.lines().skip(1) {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("%%") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("participant ") || lower.starts_with("actor ") {
            let rest = line.split_once(' ').map(|(_, r)| r.trim()).unwrap_or("");
            if let Some((id_part, label_part)) = rest.split_once(" as ") {
                upsert_participant(&mut participants, &mut p_map, id_part.trim(), Some(label_part.trim()));
            } else if !rest.is_empty() {
                upsert_participant(&mut participants, &mut p_map, rest, None);
            }
            continue;
        }

        if let Some((from_id, to_id, msg, dashed)) = parse_seq_message(line) {
            let from = upsert_participant(&mut participants, &mut p_map, &from_id, None);
            let to = upsert_participant(&mut participants, &mut p_map, &to_id, None);
            messages.push(SeqMessage {
                from,
                to,
                text: msg,
                dashed,
            });
        }
    }

    if participants.is_empty() || messages.is_empty() {
        return None;
    }

    Some(SequenceDiagram {
        participants,
        messages,
    })
}

fn upsert_participant(
    list: &mut Vec<SeqParticipant>,
    map: &mut HashMap<String, usize>,
    id: &str,
    label: Option<&str>,
) -> usize {
    if let Some(&idx) = map.get(id) {
        if let Some(lbl) = label {
            list[idx].label = lbl.to_string();
        }
        return idx;
    }
    let idx = list.len();
    list.push(SeqParticipant {
        label: label.unwrap_or(id).to_string(),
    });
    map.insert(id.to_string(), idx);
    idx
}

fn parse_seq_message(line: &str) -> Option<(String, String, String, bool)> {
    let (lhs, msg_part) = line.split_once(':')?;
    let arrows = [
        ("-->>", true),
        ("-->", true),
        ("--x", true),
        ("--)", true),
        ("->>", false),
        ("->", false),
        ("-x", false),
        ("-)", false),
    ];

    for (tok, dashed) in arrows {
        if let Some((from, to)) = lhs.split_once(tok) {
            let from = from.trim().trim_end_matches('+').trim_end_matches('-');
            let to = to.trim().trim_start_matches('+').trim_start_matches('-');
            if !from.is_empty() && !to.is_empty() {
                return Some((
                    from.to_string(),
                    to.to_string(),
                    msg_part.trim().to_string(),
                    dashed,
                ));
            }
        }
    }
    None
}

fn render_sequence(block_id: usize, seq: &SequenceDiagram, mono_font: &'static str) -> AnyElement {
    let pad = 28.0_f32;
    let col_gap = 156.0_f32;
    let box_w = 124.0_f32;
    let box_h = 34.0_f32;
    let row_h = 46.0_f32;
    let top_y = pad;
    let lifeline_start_y = top_y + box_h;
    let first_msg_y = lifeline_start_y + 34.0;
    let last_msg_y = first_msg_y + (seq.messages.len().saturating_sub(1) as f32) * row_h;
    let total_h = last_msg_y + 34.0;
    let total_w = pad * 2.0
        + box_w
        + (seq.participants.len().saturating_sub(1) as f32) * col_gap;

    let centers_x: Vec<f32> = (0..seq.participants.len())
        .map(|i| pad + box_w * 0.5 + i as f32 * col_gap)
        .collect();

    let mut arrow_geoms: Vec<EdgeGeom> = Vec::with_capacity(seq.messages.len());
    let mut msg_labels: Vec<(f32, f32, String)> = Vec::with_capacity(seq.messages.len());

    for (i, msg) in seq.messages.iter().enumerate() {
        let y = first_msg_y + i as f32 * row_h;
        let x1 = centers_x[msg.from];
        let x2 = centers_x[msg.to];

        arrow_geoms.push(EdgeGeom {
            x1,
            y1: y,
            x2,
            y2: y,
            dashed: msg.dashed,
            thick: false,
            has_arrow: true,
        });

        let lx = if msg.from == msg.to {
            x1 + 36.0
        } else {
            (x1 + x2) * 0.5
        };
        msg_labels.push((lx, y - 19.0, msg.text.clone()));
    }

    let lifeline_xs = centers_x.clone();
    let diagram_canvas = canvas(
        |bounds, _window, _cx| bounds,
        move |bounds, _prepaint, window, _cx| {
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;

            // Vertical lifelines
            for &lx in &lifeline_xs {
                let p1 = point(ox + px(lx), oy + px(lifeline_start_y));
                let p2 = point(ox + px(lx), oy + px(total_h - 14.0));
                paint_dashed_line(window, p1, p2, 1.0, rgb(MUTED).into());
            }

            // Messages
            let color = rgb(ACCENT);
            for g in &arrow_geoms {
                if (g.x1 - g.x2).abs() < 1.0 {
                    // Self-message loop
                    let x = g.x1;
                    let y = g.y1;
                    let mut b = PathBuilder::stroke(px(1.5));
                    b.move_to(point(ox + px(x), oy + px(y)));
                    b.line_to(point(ox + px(x + 34.0), oy + px(y)));
                    b.line_to(point(ox + px(x + 34.0), oy + px(y + 18.0)));
                    b.line_to(point(ox + px(x), oy + px(y + 18.0)));
                    if let Ok(path) = b.build() {
                        window.paint_path(path, color);
                    }
                    paint_arrowhead(
                        window,
                        point(ox + px(x + 34.0), oy + px(y + 18.0)),
                        point(ox + px(x), oy + px(y + 18.0)),
                        7.0,
                        color.into(),
                    );
                } else {
                    let p1 = point(ox + px(g.x1), oy + px(g.y1));
                    let p2 = point(ox + px(g.x2), oy + px(g.y2));
                    if g.dashed {
                        paint_dashed_line(window, p1, p2, 1.5, color.into());
                    } else {
                        let mut b = PathBuilder::stroke(px(1.5));
                        b.move_to(p1);
                        b.line_to(p2);
                        if let Ok(path) = b.build() {
                            window.paint_path(path, color);
                        }
                    }
                    paint_arrowhead(window, p1, p2, 7.5, color.into());
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w(px(total_w))
    .h(px(total_h));

    let mut stage = div()
        .relative()
        .w(px(total_w))
        .h(px(total_h))
        .child(diagram_canvas);

    for (i, p) in seq.participants.iter().enumerate() {
        let cx = centers_x[i];
        stage = stage.child(
            div()
                .absolute()
                .left(px(cx - box_w * 0.5))
                .top(px(top_y))
                .w(px(box_w))
                .h(px(box_h))
                .rounded_md()
                .bg(rgb(SURFACE2))
                .border_1()
                .border_color(rgb(ACCENT))
                .flex()
                .items_center()
                .justify_center()
                .px(px(8.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(p.label.clone()),
        );
    }

    for (lx, ly, text) in msg_labels {
        let est_w = (text.chars().count() as f32 * 6.5 + 12.0).clamp(40.0, 220.0);
        stage = stage.child(
            div()
                .absolute()
                .left(px(lx - est_w * 0.5))
                .top(px(ly))
                .px(px(5.0))
                .py(px(1.0))
                .rounded_sm()
                .bg(rgb(BG_CARD))
                .text_size(px(10.5))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .child(text),
        );
    }

    div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .bg(rgb(BG_CARD))
        .border_1()
        .border_color(rgba(ACCENT_BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(16.0))
                .py(px(7.0))
                .bg(rgb(CODE_BG))
                .border_b_1()
                .border_color(rgb(BORDER))
                .font_family(mono_font)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(ACCENT))
                .child("MERMAID · SEQUENCE"),
        )
        .child(
            div()
                .id(("mermaid-seq", block_id))
                .w_full()
                .overflow_x_scroll()
                .flex()
                .justify_center()
                .p(px(12.0))
                .child(stage),
        )
        .into_any_element()
}

// ══════════════════════════════════════════════════════════════════════════════
// Vector painting helpers
// ══════════════════════════════════════════════════════════════════════════════

#[derive(Clone, Copy)]
struct EdgeGeom {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    dashed: bool,
    thick: bool,
    has_arrow: bool,
}

fn paint_dashed_line(
    window: &mut gpui::Window,
    p1: Point<Pixels>,
    p2: Point<Pixels>,
    width: f32,
    color: gpui::Hsla,
) {
    let dx = f32::from(p2.x - p1.x);
    let dy = f32::from(p2.y - p1.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return;
    }

    let dash = 5.0_f32;
    let gap = 4.0_f32;
    let step = dash + gap;
    let ux = dx / len;
    let uy = dy / len;

    let mut d = 0.0_f32;
    while d < len {
        let seg_end = (d + dash).min(len);
        let a = point(p1.x + px(ux * d), p1.y + px(uy * d));
        let b = point(p1.x + px(ux * seg_end), p1.y + px(uy * seg_end));
        let mut pb = PathBuilder::stroke(px(width));
        pb.move_to(a);
        pb.line_to(b);
        if let Ok(path) = pb.build() {
            window.paint_path(path, color);
        }
        d += step;
    }
}

fn paint_arrowhead(
    window: &mut gpui::Window,
    from: Point<Pixels>,
    to: Point<Pixels>,
    arrow_len: f32,
    color: gpui::Hsla,
) {
    let dx = f32::from(to.x - from.x);
    let dy = f32::from(to.y - from.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return;
    }

    let ux = dx / len;
    let uy = dy / len;
    let half_w = arrow_len * 0.45;

    let base_x = -ux * arrow_len;
    let base_y = -uy * arrow_len;
    let perp_x = -uy * half_w;
    let perp_y = ux * half_w;

    let left = point(to.x + px(base_x + perp_x), to.y + px(base_y + perp_y));
    let right = point(to.x + px(base_x - perp_x), to.y + px(base_y - perp_y));

    let mut pb = PathBuilder::fill();
    pb.move_to(to);
    pb.line_to(left);
    pb.line_to(right);
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

/// Draw a crisp vector app logo icon (folded document) for the top-left UI.
pub fn app_logo_icon(size_px: f32) -> AnyElement {
    let icon = canvas(
        |bounds, _window, _cx| bounds,
        move |bounds, _prepaint, window, _cx| {
            let s = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let k = s / 24.0;
            let color = rgb(ACCENT);

            // Outer folded document outline
            let mut outline = PathBuilder::stroke(px((1.8 * k).max(1.2)));
            outline.move_to(point(ox + px(14.0 * k), oy + px(2.5 * k)));
            outline.line_to(point(ox + px(6.0 * k), oy + px(2.5 * k)));
            outline.line_to(point(ox + px(6.0 * k), oy + px(21.5 * k)));
            outline.line_to(point(ox + px(18.0 * k), oy + px(21.5 * k)));
            outline.line_to(point(ox + px(18.0 * k), oy + px(7.5 * k)));
            outline.line_to(point(ox + px(14.0 * k), oy + px(2.5 * k)));
            if let Ok(path) = outline.build() {
                window.paint_path(path, color);
            }

            // Corner fold
            let mut fold = PathBuilder::stroke(px((1.6 * k).max(1.1)));
            fold.move_to(point(ox + px(13.5 * k), oy + px(2.5 * k)));
            fold.line_to(point(ox + px(13.5 * k), oy + px(7.5 * k)));
            fold.line_to(point(ox + px(18.0 * k), oy + px(7.5 * k)));
            if let Ok(path) = fold.build() {
                window.paint_path(path, color);
            }

            // Two content lines
            for y in [12.5_f32, 16.5_f32] {
                let mut line = PathBuilder::stroke(px((1.5 * k).max(1.0)));
                line.move_to(point(ox + px(8.8 * k), oy + px(y * k)));
                line.line_to(point(ox + px(15.2 * k), oy + px(y * k)));
                if let Ok(path) = line.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink_0();

    div()
        .w(px(size_px + 6.0))
        .h(px(size_px + 6.0))
        .rounded_md()
        .bg(rgba(0x5eead41a))
        .border_1()
        .border_color(rgba(0x5eead433))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(icon)
        .into_any_element()
}
