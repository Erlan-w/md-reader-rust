//! chart.rs — parser + layout Mermaid menjadi daftar primitif gambar.
//! Tidak bergantung pada GPUI, sehingga bisa diuji dengan `cargo test`.
//! Dijalankan sekali saat dokumen dibuka, bukan setiap frame.

use std::collections::HashMap;

pub const SURFACE2: u32 = 0x1a1d26;
pub const BG_CARD: u32 = 0x12141a;
pub const BORDER: u32 = 0x252830;
pub const ACCENT: u32 = 0x5eead4;
pub const ACCENT2: u32 = 0xfbbf24;
pub const TEXT: u32 = 0xe4e6ed;
pub const TEXT2: u32 = 0x8b8fa3;
pub const MUTED: u32 = 0x5a5e72;
const SERIES: [u32; 7] = [ACCENT, ACCENT2, 0x818cf8, 0xf472b6, 0x34d399, 0x60a5fa, 0xfb923c];

pub type Pt = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub enum Prim {
    Rect { x: f32, y: f32, w: f32, h: f32, radius: f32, fill: u32, stroke: Option<u32> },
    Line { pts: Vec<Pt>, color: u32, width: f32, dashed: bool },
    Poly { pts: Vec<Pt>, color: u32 },
    /// `x` adalah titik jangkar sesuai `align`, `y` adalah tengah vertikal.
    Text { x: f32, y: f32, text: String, size: f32, color: u32, align: Align, max_w: f32 },
}

#[derive(Debug)]
pub struct Scene {
    pub kind: &'static str,
    pub w: f32,
    pub h: f32,
    pub prims: Vec<Prim>,
}

impl Scene {
    fn new(kind: &'static str) -> Self {
        Self { kind, w: 0.0, h: 0.0, prims: Vec::new() }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, fill: u32, stroke: Option<u32>) {
        self.prims.push(Prim::Rect { x, y, w, h, radius, fill, stroke });
    }
    fn line(&mut self, pts: Vec<Pt>, color: u32, width: f32, dashed: bool) {
        self.prims.push(Prim::Line { pts, color, width, dashed });
    }
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, color: u32, align: Align, max_w: f32) {
        self.prims.push(Prim::Text { x, y, text: text.into(), size, color, align, max_w });
    }
    fn arrow(&mut self, from: Pt, to: Pt, color: u32) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 0.5 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let base = (to.0 - ux * 8.0, to.1 - uy * 8.0);
        self.prims.push(Prim::Poly {
            pts: vec![to, (base.0 - uy * 3.8, base.1 + ux * 3.8), (base.0 + uy * 3.8, base.1 - ux * 3.8)],
            color,
        });
    }
}

fn text_w(s: &str, size: f32) -> f32 {
    s.chars().count() as f32 * size * 0.58
}

fn clean(s: &str) -> String {
    let s = s.trim().trim_matches('"').trim();
    s.replace("<br/>", " ").replace("<br />", " ").replace("<br>", " ")
}

/// `None` berarti jenis diagram belum didukung: tampilkan sumbernya.
pub fn build(code: &str) -> Option<Scene> {
    let lines: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    let head = lines.first()?.to_ascii_lowercase();
    let first = head.split_whitespace().next()?;
    match first {
        "flowchart" | "graph" => flowchart(&lines),
        "statediagram" | "statediagram-v2" => state_diagram(&lines),
        "sequencediagram" => sequence(&lines),
        "pie" => pie(&lines),
        "xychart" | "xychart-beta" => xychart(&lines),
        _ => None,
    }
}

// ── Flowchart & state diagram ────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Rect,
    Rounded,
    Stadium,
    Diamond,
    Dot,
}

struct Node {
    label: String,
    shape: Shape,
}

struct Edge {
    from: usize,
    to: usize,
    label: Option<String>,
    dashed: bool,
    thick: bool,
    arrow: bool,
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Node>,
    ids: HashMap<String, usize>,
    edges: Vec<Edge>,
}

impl Graph {
    fn node(&mut self, id: &str, label: Option<String>, shape: Shape) -> usize {
        if let Some(&i) = self.ids.get(id) {
            if let Some(l) = label {
                self.nodes[i].label = l;
                self.nodes[i].shape = shape;
            }
            return i;
        }
        let i = self.nodes.len();
        self.nodes.push(Node { label: label.unwrap_or_else(|| id.to_string()), shape });
        self.ids.insert(id.to_string(), i);
        i
    }

    fn node_spec(&mut self, spec: &str) -> usize {
        let spec = spec.split(":::").next().unwrap_or(spec).trim();
        // Urutan penting: pembuka terpanjang lebih dulu.
        const SHAPES: [(&str, &str, Shape); 8] = [
            ("([", "])", Shape::Stadium),
            ("((", "))", Shape::Stadium),
            ("[(", ")]", Shape::Rounded),
            ("[[", "]]", Shape::Rect),
            ("{{", "}}", Shape::Diamond),
            ("{", "}", Shape::Diamond),
            ("(", ")", Shape::Rounded),
            ("[", "]", Shape::Rect),
        ];
        // Pembuka yang muncul paling awal menentukan bentuk node.
        let found = SHAPES
            .iter()
            .enumerate()
            .filter_map(|(k, (o, c, s))| {
                let p = spec.find(o)?;
                let inner = spec[p + o.len()..].strip_suffix(c)?;
                (p > 0).then_some((p, k, inner, *s))
            })
            .min_by_key(|&(p, k, ..)| (p, k));
        match found {
            Some((p, _, inner, shape)) => self.node(spec[..p].trim(), Some(clean(inner)), shape),
            None => self.node(spec, None, Shape::Rect),
        }
    }
}

struct Link {
    label: Option<String>,
    dashed: bool,
    thick: bool,
    arrow: bool,
}

/// Coba baca token panah di awal `s`; hasil: (link, jumlah byte terpakai).
fn parse_link(s: &str) -> Option<(Link, usize)> {
    for (open, close, dashed, thick) in
        [("-- ", " -->", false, false), ("-. ", " .->", true, false), ("== ", " ==>", false, true)]
    {
        if let Some(rest) = s.strip_prefix(open) {
            if let Some(end) = rest.find(close) {
                let label = Some(clean(&rest[..end])).filter(|l| !l.is_empty());
                return Some((Link { label, dashed, thick, arrow: true }, open.len() + end + close.len()));
            }
        }
    }
    const TOKENS: [(&str, bool, bool, bool); 9] = [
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
    for (tok, dashed, thick, arrow) in TOKENS {
        if let Some(after) = s.strip_prefix(tok) {
            let mut used = tok.len();
            let mut label = None;
            if let Some(rest) = after.trim_start().strip_prefix('|') {
                if let Some(end) = rest.find('|') {
                    label = Some(clean(&rest[..end])).filter(|l| !l.is_empty());
                    used += (after.len() - rest.len()) + end + 1;
                }
            }
            return Some((Link { label, dashed, thick, arrow }, used));
        }
    }
    None
}

fn split_statement(line: &str) -> Vec<(&str, Option<Link>)> {
    let mut out = Vec::new();
    let (mut start, mut i, mut depth, mut quoted) = (0usize, 0usize, 0i32, false);
    let mut incoming = None;
    while i < line.len() {
        let c = line[i..].chars().next().unwrap_or(' ');
        match c {
            '"' => quoted = !quoted,
            '[' | '(' | '{' if !quoted => depth += 1,
            ']' | ')' | '}' if !quoted => depth = (depth - 1).max(0),
            '-' | '=' if !quoted && depth == 0 => {
                if let Some((link, used)) = parse_link(&line[i..]) {
                    let node = line[start..i].trim();
                    if !node.is_empty() {
                        out.push((node, incoming.take()));
                    }
                    incoming = Some(link);
                    i += used;
                    start = i;
                    continue;
                }
            }
            _ => {}
        }
        i += c.len_utf8();
    }
    let tail = line[start..].trim();
    if !tail.is_empty() {
        out.push((tail, incoming));
    }
    out
}

#[derive(Clone, Copy)]
enum Dir {
    Down,
    Up,
    Right,
    Left,
}

fn dir_of(s: &str) -> Dir {
    match s.to_ascii_uppercase().as_str() {
        "LR" => Dir::Right,
        "RL" => Dir::Left,
        "BT" => Dir::Up,
        _ => Dir::Down,
    }
}

fn flowchart(lines: &[&str]) -> Option<Scene> {
    let dir = dir_of(lines[0].split_whitespace().nth(1).unwrap_or("TD").trim_end_matches(';'));
    let mut g = Graph::default();
    for raw in &lines[1..] {
        let lower = raw.to_ascii_lowercase();
        let skip = ["subgraph", "style ", "classdef ", "class ", "linkstyle ", "direction ", "click "];
        if lower == "end" || skip.iter().any(|p| lower.starts_with(p)) {
            continue;
        }
        let mut prev = None;
        for (spec, link) in split_statement(raw.trim_end_matches(';').trim()) {
            let cur = g.node_spec(spec);
            if let (Some(from), Some(l)) = (prev, link) {
                g.edges.push(Edge { from, to: cur, label: l.label, dashed: l.dashed, thick: l.thick, arrow: l.arrow });
            }
            prev = Some(cur);
        }
    }
    layout_graph("FLOWCHART", g, dir)
}

fn state_diagram(lines: &[&str]) -> Option<Scene> {
    let mut g = Graph::default();
    let mut dir = Dir::Down;
    for line in &lines[1..] {
        if let Some(d) = line.strip_prefix("direction ") {
            dir = dir_of(d.trim());
        } else if let Some((a, rest)) = line.split_once("-->") {
            let (b, label) = match rest.split_once(':') {
                Some((b, l)) => (b, Some(clean(l))),
                None => (rest, None),
            };
            let from = state_node(&mut g, a.trim(), true);
            let to = state_node(&mut g, b.trim(), false);
            g.edges.push(Edge { from, to, label, dashed: false, thick: false, arrow: true });
        } else if let Some(rest) = line.strip_prefix("state ") {
            if let Some((label, id)) = rest.split_once(" as ") {
                g.node(id.trim(), Some(clean(label)), Shape::Rounded);
            }
        } else if let Some((id, label)) = line.split_once(':') {
            g.node(id.trim(), Some(clean(label)), Shape::Rounded);
        }
    }
    layout_graph("STATE", g, dir)
}

fn state_node(g: &mut Graph, id: &str, is_source: bool) -> usize {
    match (id, is_source) {
        ("[*]", true) => g.node("__start", Some(String::new()), Shape::Dot),
        ("[*]", false) => g.node("__end", Some(String::new()), Shape::Dot),
        _ if g.ids.contains_key(id) => g.ids[id],
        _ => g.node(id, Some(id.to_string()), Shape::Rounded),
    }
}

/// Lapisan = jalur terpanjang setelah sisi balik (penyebab siklus) diabaikan.
fn layers(n: usize, edges: &[Edge]) -> Vec<usize> {
    let mut adj = vec![Vec::new(); n];
    for e in edges {
        adj[e.from].push(e.to);
    }
    // DFS iteratif: hasil post-order, sisi ke node yang masih aktif = sisi balik.
    let mut state = vec![0u8; n];
    let mut order = Vec::with_capacity(n);
    let mut forward = vec![Vec::new(); n];
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        let mut stack = vec![(root, 0usize)];
        while let Some(top) = stack.last_mut() {
            let (u, k) = *top;
            if let Some(&v) = adj[u].get(k) {
                top.1 += 1;
                if state[v] != 1 {
                    forward[u].push(v);
                }
                if state[v] == 0 {
                    state[v] = 1;
                    stack.push((v, 0));
                }
            } else {
                state[u] = 2;
                order.push(u);
                stack.pop();
            }
        }
    }
    let mut layer = vec![0; n];
    for &u in order.iter().rev() {
        for &v in &forward[u] {
            layer[v] = layer[v].max(layer[u] + 1);
        }
    }
    layer
}

fn layout_graph(kind: &'static str, g: Graph, dir: Dir) -> Option<Scene> {
    let n = g.nodes.len();
    if n == 0 {
        return None;
    }
    let horiz = matches!(dir, Dir::Right | Dir::Left);
    let flip = matches!(dir, Dir::Up | Dir::Left);
    let layer = layers(n, &g.edges);
    let mut rows = vec![Vec::new(); layer.iter().max().copied().unwrap_or(0) + 1];
    for i in 0..n {
        rows[layer[i]].push(i);
    }

    let size: Vec<Pt> = g
        .nodes
        .iter()
        .map(|nd| match nd.shape {
            Shape::Dot => (18.0, 18.0),
            Shape::Diamond => ((text_w(&nd.label, 12.0) * 1.35 + 44.0).clamp(96.0, 260.0), 56.0),
            _ => ((text_w(&nd.label, 12.0) + 32.0).clamp(88.0, 260.0), 40.0),
        })
        .collect();
    // (panjang sepanjang arah alir, panjang melintang)
    let ms: Vec<Pt> = size.iter().map(|&(w, h)| if horiz { (w, h) } else { (h, w) }).collect();

    let (pad, gap_main, gap_cross) = (28.0, 60.0, 30.0);
    let row_cross: Vec<f32> = rows
        .iter()
        .map(|r| r.iter().map(|&i| ms[i].1).sum::<f32>() + gap_cross * r.len().saturating_sub(1) as f32)
        .collect();
    let max_cross = row_cross.iter().copied().fold(0.0, f32::max);

    // Posisi pusat dalam koordinat (utama, silang).
    let mut pos = vec![(0.0, 0.0); n];
    let mut main = pad;
    for (r, row) in rows.iter().enumerate() {
        let thick = row.iter().map(|&i| ms[i].0).fold(0.0, f32::max);
        let mut cross = pad + (max_cross - row_cross[r]) * 0.5;
        for &i in row {
            pos[i] = (main + thick * 0.5, cross + ms[i].1 * 0.5);
            cross += ms[i].1 + gap_cross;
        }
        main += thick + gap_main;
    }
    let total_main = main - gap_main + pad;
    let mut total_cross = max_cross + pad * 2.0;

    let map = |(m, c): Pt, total: f32| {
        let m = if flip { total - m } else { m };
        if horiz {
            (m, c)
        } else {
            (c, m)
        }
    };

    let mut s = Scene::new(kind);
    let mut lane = max_cross + pad;
    let mut labels = Vec::new();
    for e in &g.edges {
        let (a, b) = (pos[e.from], pos[e.to]);
        let width = if e.thick { 2.6 } else { 1.5 };
        let pts: Vec<Pt> = if layer[e.to] > layer[e.from] {
            let p0 = (a.0 + ms[e.from].0 * 0.5, a.1);
            let p3 = (b.0 - ms[e.to].0 * 0.5, b.1);
            let mid = (p0.0 + p3.0) * 0.5;
            // Kurva Bezier kubik halus.
            (0..=16)
                .map(|k| {
                    let t = k as f32 / 16.0;
                    let u = 1.0 - t;
                    let c = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    let m = c[0] * p0.0 + (c[1] + c[2]) * mid + c[3] * p3.0;
                    let x = (c[0] + c[1]) * p0.1 + (c[2] + c[3]) * p3.1;
                    map((m, x), total_main)
                })
                .collect()
        } else {
            // Sisi balik / sejajar: lewat jalur samping agar tidak menembus node.
            lane += 20.0;
            let shift = if e.from == e.to { 9.0 } else { 0.0 };
            [
                (a.0 - shift, a.1 + ms[e.from].1 * 0.5),
                (a.0 - shift, lane),
                (b.0 + shift, lane),
                (b.0 + shift, b.1 + ms[e.to].1 * 0.5),
            ]
            .iter()
            .map(|&p| map(p, total_main))
            .collect()
        };
        total_cross = total_cross.max(lane + pad);
        if let Some(l) = &e.label {
            let mid = if pts.len() == 4 {
                ((pts[1].0 + pts[2].0) * 0.5, (pts[1].1 + pts[2].1) * 0.5)
            } else {
                pts[pts.len() / 2]
            };
            labels.push((mid, l.clone()));
        }
        if e.arrow {
            s.arrow(pts[pts.len() - 2], pts[pts.len() - 1], ACCENT);
        }
        s.line(pts, ACCENT, width, e.dashed);
    }

    for (i, nd) in g.nodes.iter().enumerate() {
        let (cx, cy) = map(pos[i], total_main);
        let (w, h) = size[i];
        let (x, y) = (cx - w * 0.5, cy - h * 0.5);
        match nd.shape {
            Shape::Diamond => {
                let pts = vec![(cx, y), (x + w, cy), (cx, y + h), (x, cy)];
                s.prims.push(Prim::Poly { pts: pts.clone(), color: SURFACE2 });
                let mut outline = pts;
                outline.push((cx, y));
                s.line(outline, ACCENT2, 1.5, false);
            }
            Shape::Dot => s.rect(x, y, w, h, 9.0, ACCENT, None),
            Shape::Rect => s.rect(x, y, w, h, 5.0, SURFACE2, Some(ACCENT)),
            Shape::Rounded => s.rect(x, y, w, h, 12.0, SURFACE2, Some(ACCENT)),
            Shape::Stadium => s.rect(x, y, w, h, h * 0.5, SURFACE2, Some(ACCENT)),
        }
        s.text(cx, cy, nd.label.clone(), 12.0, TEXT, Align::Center, w - 16.0);
    }

    for ((x, y), l) in labels {
        let w = text_w(&l, 10.5) + 12.0;
        s.rect(x - w * 0.5, y - 9.0, w, 18.0, 4.0, BG_CARD, Some(BORDER));
        s.text(x, y, l, 10.5, TEXT2, Align::Center, w);
    }

    let (w, h) = if horiz { (total_main, total_cross) } else { (total_cross, total_main) };
    s.w = w;
    s.h = h;
    Some(s)
}

// ── Sequence diagram ─────────────────────────────────────────────────────────

fn participant(list: &mut Vec<(String, String)>, id: &str, label: Option<&str>) -> usize {
    let i = match list.iter().position(|p| p.0 == id) {
        Some(i) => i,
        None => {
            list.push((id.to_string(), id.to_string()));
            list.len() - 1
        }
    };
    if let Some(l) = label {
        list[i].1 = clean(l);
    }
    i
}

enum Event {
    Message(usize, usize, String, bool),
    Note(usize, usize, String),
}

fn sequence(lines: &[&str]) -> Option<Scene> {
    let mut people = Vec::new();
    let mut events = Vec::new();
    for line in &lines[1..] {
        if let Some(rest) = line.strip_prefix("participant ").or_else(|| line.strip_prefix("actor ")) {
            match rest.split_once(" as ") {
                Some((id, l)) => participant(&mut people, id.trim(), Some(l)),
                None => participant(&mut people, rest.trim(), None),
            };
            continue;
        }
        let Some((lhs, msg)) = line.split_once(':') else { continue };
        if lhs.to_ascii_lowercase().starts_with("note ") {
            // "Note over A,B" | "Note left of A" | "Note right of A"
            let names = lhs[5..]
                .trim()
                .trim_start_matches("over ")
                .trim_start_matches("left of ")
                .trim_start_matches("right of ");
            let mut ids = names.split(',').map(str::trim).map(|n| participant(&mut people, n, None));
            if let Some(a) = ids.next() {
                let b = ids.next().unwrap_or(a);
                events.push(Event::Note(a.min(b), a.max(b), clean(msg)));
            }
            continue;
        }
        let arrows = ["-->>", "->>", "--x", "--)", "-->", "-x", "-)", "->"];
        if let Some((from, to, tok)) =
            arrows.iter().find_map(|t| lhs.split_once(t).map(|(a, b)| (a, b, *t)))
        {
            let from = from.trim().trim_end_matches(['+', '-']);
            let to = to.trim().trim_start_matches(['+', '-']);
            if from.is_empty() || to.is_empty() {
                continue;
            }
            let a = participant(&mut people, from, None);
            let b = participant(&mut people, to, None);
            events.push(Event::Message(a, b, clean(msg), tok.starts_with("--")));
        }
    }
    if people.is_empty() || events.is_empty() {
        return None;
    }

    let longest = events
        .iter()
        .map(|e| match e {
            Event::Message(_, _, t, _) | Event::Note(_, _, t) => text_w(t, 11.0),
        })
        .fold(0.0, f32::max);
    let gap = (longest + 30.0).clamp(160.0, 300.0);
    let (pad, box_w, box_h, row) = (28.0, 128.0, 34.0, 46.0);
    let x = |i: usize| pad + box_w * 0.5 + i as f32 * gap;
    let first_y = pad + box_h + 36.0;
    let bottom = first_y + (events.len() - 1) as f32 * row + 34.0;

    let mut s = Scene::new("SEQUENCE");
    for i in 0..people.len() {
        s.line(vec![(x(i), pad + box_h), (x(i), bottom)], MUTED, 1.0, true);
    }
    let mut right = x(people.len() - 1) + box_w * 0.5;
    for (k, event) in events.iter().enumerate() {
        let y = first_y + k as f32 * row;
        match event {
            Event::Message(a, b, text, dashed) if a == b => {
                let x0 = x(*a);
                s.line(
                    vec![(x0, y - 8.0), (x0 + 34.0, y - 8.0), (x0 + 34.0, y + 10.0), (x0, y + 10.0)],
                    ACCENT,
                    1.5,
                    *dashed,
                );
                s.arrow((x0 + 34.0, y + 10.0), (x0, y + 10.0), ACCENT);
                s.text(x0 + 42.0, y + 1.0, text.clone(), 11.0, TEXT2, Align::Left, gap - 50.0);
                right = right.max(x0 + 42.0 + text_w(text, 11.0).min(gap - 50.0));
            }
            Event::Message(a, b, text, dashed) => {
                let (x1, x2) = (x(*a), x(*b));
                s.line(vec![(x1, y), (x2, y)], ACCENT, 1.5, *dashed);
                s.arrow((x1, y), (x2, y), ACCENT);
                s.text((x1 + x2) * 0.5, y - 11.0, text.clone(), 11.0, TEXT2, Align::Center, (x2 - x1).abs() - 12.0);
            }
            Event::Note(a, b, text) => {
                let w = (x(*b) - x(*a) + box_w).max((text_w(text, 11.0) + 20.0).min(gap - 12.0));
                let cx = (x(*a) + x(*b)) * 0.5;
                s.rect(cx - w * 0.5, y - 15.0, w, 30.0, 4.0, BG_CARD, Some(ACCENT2));
                s.text(cx, y, text.clone(), 11.0, TEXT, Align::Center, w - 12.0);
            }
        }
    }
    for (i, p) in people.iter().enumerate() {
        s.rect(x(i) - box_w * 0.5, pad, box_w, box_h, 6.0, SURFACE2, Some(ACCENT));
        s.text(x(i), pad + box_h * 0.5, p.1.clone(), 12.0, TEXT, Align::Center, box_w - 14.0);
    }
    s.w = right + pad;
    s.h = bottom + pad * 0.5;
    Some(s)
}

// ── Pie ──────────────────────────────────────────────────────────────────────

fn title_of(line: &str) -> Option<String> {
    line.split_once("title ").map(|(_, t)| clean(t))
}

fn pie(lines: &[&str]) -> Option<Scene> {
    let mut title = title_of(lines[0]);
    let mut data: Vec<(String, f32)> = Vec::new();
    for line in &lines[1..] {
        if line.starts_with("title ") {
            title = title_of(line);
        } else if let Some((l, v)) = line.rsplit_once(':') {
            if let Ok(v) = v.trim().parse::<f32>() {
                if v.is_finite() && v > 0.0 {
                    data.push((clean(l), v));
                }
            }
        }
    }
    let total: f32 = data.iter().map(|d| d.1).sum();
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let mut s = Scene::new("PIE");
    let (cx, cy, r) = (150.0, 170.0, 110.0);
    let legend_w = data.iter().map(|d| text_w(&d.0, 12.0)).fold(0.0, f32::max).min(260.0) + 110.0;
    s.w = 290.0 + legend_w;
    s.h = (320.0f32).max(80.0 + data.len() as f32 * 24.0);
    if let Some(t) = title {
        s.text(s.w * 0.5, 30.0, t, 15.0, TEXT, Align::Center, s.w - 20.0);
    }
    let tau = std::f32::consts::TAU;
    let mut angle = -tau / 4.0;
    for (i, (label, v)) in data.iter().enumerate() {
        let color = SERIES[i % SERIES.len()];
        let sweep = v / total * tau;
        let steps = (sweep / tau * 96.0).ceil().max(2.0) as usize;
        let mut pts = if data.len() > 1 { vec![(cx, cy)] } else { Vec::new() };
        pts.extend((0..=steps).map(|k| {
            let a = angle + sweep * k as f32 / steps as f32;
            (cx + r * a.cos(), cy + r * a.sin())
        }));
        s.prims.push(Prim::Poly { pts, color });
        angle += sweep;
        let y = 72.0 + i as f32 * 24.0;
        s.rect(290.0, y - 6.0, 12.0, 12.0, 3.0, color, None);
        let text = format!("{label} — {:.1}%", v / total * 100.0);
        s.text(310.0, y, text, 12.0, TEXT2, Align::Left, legend_w - 20.0);
    }
    Some(s)
}

// ── XY chart ─────────────────────────────────────────────────────────────────

fn list_of(s: &str) -> Option<Vec<String>> {
    let a = s.find('[')?;
    let b = s.rfind(']')?;
    (a < b).then(|| s[a + 1..b].split(',').map(clean).collect())
}

fn range_of(s: &str) -> Option<(f32, f32)> {
    let (lo, hi) = s.split_once("-->")?;
    let lo: f32 = lo.split_whitespace().last()?.parse().ok()?;
    let hi: f32 = hi.trim().parse().ok()?;
    (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi))
}

fn fmt_num(v: f32) -> String {
    let a = v.abs();
    if a >= 1e6 {
        format!("{:.1}M", v / 1e6)
    } else if a >= 1e4 {
        format!("{:.1}k", v / 1e3)
    } else if (v - v.round()).abs() < 0.005 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

fn nice_step(raw: f32) -> f32 {
    let mag = 10f32.powf(raw.log10().floor());
    let unit = [1.0, 2.0, 2.5, 5.0].into_iter().find(|u| u * mag >= raw).unwrap_or(10.0);
    unit * mag
}

fn xychart(lines: &[&str]) -> Option<Scene> {
    let mut title = None;
    let mut labels: Vec<String> = Vec::new();
    let mut range = None;
    let mut series: Vec<(bool, Vec<f32>)> = Vec::new();
    for line in &lines[1..] {
        if line.starts_with("title ") {
            title = title_of(line);
        } else if line.starts_with("x-axis") {
            labels = list_of(line).unwrap_or_default();
        } else if line.starts_with("y-axis") {
            range = range_of(line);
        } else if line.starts_with("bar") || line.starts_with("line") {
            let values: Option<Vec<f32>> = list_of(line)?
                .iter()
                .map(|v| v.parse::<f32>().ok().filter(|v| v.is_finite()))
                .collect();
            series.push((line.starts_with("bar"), values?));
        }
    }
    let n = series.iter().map(|s| s.1.len()).max().filter(|&n| n > 0)?;
    let bars = series.iter().filter(|s| s.0).count();
    let (lo, hi) = range.unwrap_or_else(|| {
        let all = series.iter().flat_map(|s| s.1.iter().copied());
        let lo = all.clone().fold(f32::INFINITY, f32::min);
        let hi = all.fold(f32::NEG_INFINITY, f32::max);
        // Bar harus berangkat dari nol; garis saja memakai rentang data.
        let (lo, hi) = if bars > 0 { (lo.min(0.0), hi.max(0.0)) } else { (lo, hi) };
        // Batas dibulatkan ke 5 interval "rapi" (1, 2, 2.5, 5 x 10^n).
        let hi = if hi > lo { hi } else { lo + 1.0 };
        let mut step = nice_step((hi - lo) / 5.0);
        while (lo / step).floor() * step + step * 5.0 < hi {
            step = nice_step(step * 1.01);
        }
        let base = (lo / step).floor() * step;
        (base, base + step * 5.0)
    });

    let mut s = Scene::new("XY CHART");
    let (left, top, ph) = (74.0, 52.0, 260.0);
    let slot = (560.0 / n as f32).max(18.0);
    let pw = slot * n as f32;
    s.w = left + pw + 28.0;
    s.h = top + ph + 44.0;
    if let Some(t) = title {
        s.text(s.w * 0.5, 24.0, t, 15.0, TEXT, Align::Center, s.w - 20.0);
    }
    let y = |v: f32| top + ph - (v.clamp(lo, hi) - lo) / (hi - lo) * ph;
    for k in 0..=5 {
        let v = lo + (hi - lo) * k as f32 / 5.0;
        s.line(vec![(left, y(v)), (left + pw, y(v))], BORDER, 1.0, false);
        s.text(left - 8.0, y(v), fmt_num(v), 10.5, TEXT2, Align::Right, left - 12.0);
    }
    let zero = y(0.0);
    let bar_w = slot * 0.72 / bars.max(1) as f32;
    let mut bar_ix = 0;
    for (si, (is_bar, values)) in series.iter().enumerate() {
        let color = SERIES[si % SERIES.len()];
        if *is_bar {
            for (i, &v) in values.iter().enumerate() {
                let x = left + slot * i as f32 + slot * 0.14 + bar_ix as f32 * bar_w;
                let (a, b) = (y(v).min(zero), y(v).max(zero));
                s.rect(x, a, bar_w, b - a, 2.0, color, None);
            }
            bar_ix += 1;
        } else {
            let pts: Vec<Pt> = values
                .iter()
                .enumerate()
                .map(|(i, &v)| (left + slot * (i as f32 + 0.5), y(v)))
                .collect();
            if n <= 60 {
                for &(px, py) in &pts {
                    s.rect(px - 3.0, py - 3.0, 6.0, 6.0, 3.0, color, None);
                }
            }
            s.line(pts, color, 2.0, false);
        }
    }
    // Label sumbu X dijarangkan agar tidak bertumpuk.
    let every = (64.0 / slot).ceil().max(1.0) as usize;
    for (i, l) in labels.iter().take(n).enumerate().step_by(every) {
        let x = left + slot * (i as f32 + 0.5);
        s.text(x, top + ph + 16.0, l.clone(), 10.5, TEXT2, Align::Center, slot * every as f32 - 4.0);
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finite_and_inside(s: &Scene) {
        assert!(s.w > 0.0 && s.h > 0.0);
        let ok = |&(x, y): &Pt| x.is_finite() && y.is_finite() && x >= -1.0 && y >= -1.0 && x <= s.w + 1.0 && y <= s.h + 1.0;
        for p in &s.prims {
            match p {
                Prim::Line { pts, .. } | Prim::Poly { pts, .. } => assert!(pts.iter().all(ok), "{p:?}"),
                Prim::Rect { x, y, w, h, .. } => assert!(ok(&(*x, *y)) && ok(&(x + w, y + h)), "{p:?}"),
                Prim::Text { x, y, .. } => assert!(ok(&(*x, *y)), "{p:?}"),
            }
        }
    }

    #[test]
    fn all_supported_types() {
        for code in [
            "flowchart TD\n A[Start] -->|Yes| B{Check}\n B -- No --> A\n B --> C([End])\n C --> C",
            "graph LR;\n A-->B-->C;\n C-.->A",
            "flowchart BT\n A((x)) ==> B[(DB)]",
            "flowchart RL\n A --- B",
            "stateDiagram-v2\n [*] --> Idle\n Idle --> Run : go\n Run --> [*]\n Run --> Idle",
            "sequenceDiagram\n participant A as Alice\n A->>B: hi\n B-->>A: yo\n A->>A: self\n Note over A,B: catatan",
            "pie title Aset\n \"Emas\" : 60\n \"Kas\" : 40",
            "pie\n \"Satu\" : 1",
            "xychart-beta\n title \"P/L\"\n x-axis [Jan, Feb, Mar]\n y-axis \"USD\" -10 --> 50\n bar [5, -3, 20]\n line [1, 2, 60]",
            "xychart-beta\n line [2400.5, 2410, 2395]",
        ] {
            finite_and_inside(&build(code).unwrap_or_else(|| panic!("gagal: {code}")));
        }
    }

    #[test]
    fn rejects_unsupported_or_empty() {
        for code in ["", "gantt\n title x", "erDiagram", "flowchart TD", "pie\n \"a\" : 0", "xychart-beta\n bar [a]"] {
            assert!(build(code).is_none(), "{code}");
        }
    }

    #[test]
    fn cycle_layers_follow_flow() {
        let e = |from, to| Edge { from, to, label: None, dashed: false, thick: false, arrow: true };
        assert_eq!(layers(3, &[e(0, 1), e(1, 2), e(2, 0)]), vec![0, 1, 2]);
    }

    #[test]
    fn nice_steps() {
        for (raw, want) in [(4.6, 5.0), (0.3, 0.5), (1.0, 1.0), (21.0, 25.0), (60.0, 100.0)] {
            assert!((nice_step(raw) - want).abs() < 1e-3, "{raw}");
        }
    }

    #[test]
    fn labels_and_shapes() {
        let mut g = Graph::default();
        let i = g.node_spec("id1[Hitung (v2)]");
        assert_eq!(g.nodes[i].label, "Hitung (v2)");
        assert_eq!(g.nodes[i].shape, Shape::Rect);
    }
}
