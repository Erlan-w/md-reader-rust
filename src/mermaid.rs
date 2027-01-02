//! mermaid.rs — melukis `chart::Scene` ke satu canvas GPUI (zoom + geser).

use gpui::{
    canvas, div, fill, point, prelude::*, px, quad, rgb, rgba, size, AnyElement, BorderStyle,
    Bounds, ContentMask, DispatchPhase, Entity, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point, ScrollWheelEvent, SharedString,
    TextRun, Window,
};

use crate::chart::{Align, Prim, Scene};
use crate::MdReaderView;

const ACCENT: u32 = 0x5eead4;
const MIN_ZOOM: f32 = 0.4;
const MAX_ZOOM: f32 = 8.0;

/// Status tampilan satu diagram; nilai `goal_*` dikejar secara halus.
#[derive(Clone, Copy, Debug)]
pub struct ChartView {
    pub zoom: f32,
    pub pan: (f32, f32),
    goal_zoom: f32,
    goal_pan: (f32, f32),
}

impl Default for ChartView {
    fn default() -> Self {
        Self { zoom: 1.0, pan: (0.0, 0.0), goal_zoom: 1.0, goal_pan: (0.0, 0.0) }
    }
}

impl ChartView {
    /// `anchor` relatif terhadap pusat canvas; titik di bawahnya tidak bergeser.
    pub fn zoom_by(&mut self, factor: f32, anchor: (f32, f32)) {
        let zoom = (self.goal_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let r = zoom / self.goal_zoom;
        self.goal_pan = (
            anchor.0 - (anchor.0 - self.goal_pan.0) * r,
            anchor.1 - (anchor.1 - self.goal_pan.1) * r,
        );
        self.goal_zoom = zoom;
    }

    pub fn reset(&mut self) {
        self.goal_zoom = 1.0;
        self.goal_pan = (0.0, 0.0);
    }

    pub fn drag(&mut self, dx: f32, dy: f32) {
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.goal_pan = (self.goal_pan.0 + dx, self.goal_pan.1 + dy);
    }

    /// Satu langkah animasi; `true` selama masih bergerak.
    pub fn step(&mut self, k: f32) -> bool {
        let dz = self.goal_zoom - self.zoom;
        let dx = self.goal_pan.0 - self.pan.0;
        let dy = self.goal_pan.1 - self.pan.1;
        if dz.abs() < 0.002 && dx.abs() < 0.3 && dy.abs() < 0.3 {
            self.zoom = self.goal_zoom;
            self.pan = self.goal_pan;
            return false;
        }
        self.zoom += dz * k;
        self.pan = (self.pan.0 + dx * k, self.pan.1 + dy * k);
        true
    }
}

/// Canvas diagram interaktif. `overlay` = tampilan layar penuh (scroll langsung zoom).
pub fn chart_canvas(
    view: Entity<MdReaderView>,
    ix: usize,
    scene: std::rc::Rc<Scene>,
    state: ChartView,
    overlay: bool,
) -> impl IntoElement {
    canvas(
        |bounds, window, _cx| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let bw = f32::from(bounds.size.width);
            let bh = f32::from(bounds.size.height);
            let fit = (bw / scene.w).min(bh / scene.h).min(if overlay { 2.0 } else { 1.0 });
            let scale = fit * state.zoom;
            let origin = point(
                bounds.origin.x + px((bw - scene.w * scale) * 0.5 + state.pan.0),
                bounds.origin.y + px((bh - scene.h * scale) * 0.5 + state.pan.1),
            );
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint_scene(&scene, origin, scale, window, cx);
            });

            let center = bounds.center();
            let hb = hitbox.clone();
            let v = view.clone();
            window.on_mouse_event(move |e: &ScrollWheelEvent, phase, window, cx| {
                let wants_zoom = overlay || e.modifiers.control || e.modifiers.platform;
                if phase != DispatchPhase::Capture || !wants_zoom || !hb.should_handle_scroll(window) {
                    return;
                }
                let dy = f32::from(e.delta.pixel_delta(px(20.0)).y);
                let factor = (dy * 0.004).clamp(-0.4, 0.4).exp();
                let anchor = (f32::from(e.position.x - center.x), f32::from(e.position.y - center.y));
                v.update(cx, |this, cx| {
                    this.chart_view(ix, overlay).zoom_by(factor, anchor);
                    cx.notify();
                });
                cx.stop_propagation();
            });

            let hb = hitbox.clone();
            let v = view.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hb.is_hovered(window) {
                    v.update(cx, |this, _| this.drag = Some((ix, overlay, e.position)));
                }
            });

            let v = view.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture || e.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let Some((i, o, last)) = v.read(cx).drag else { return };
                if i == ix && o == overlay {
                    v.update(cx, |this, cx| {
                        this.chart_view(ix, overlay)
                            .drag(f32::from(e.position.x - last.x), f32::from(e.position.y - last.y));
                        this.drag = Some((ix, overlay, e.position));
                        cx.notify();
                    });
                }
            });

            let v = view.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _window, cx| {
                if phase == DispatchPhase::Capture && v.read(cx).drag.is_some() {
                    v.update(cx, |this, _| this.drag = None);
                }
            });
        },
    )
    .size_full()
}

fn paint_scene(scene: &Scene, origin: Point<Pixels>, scale: f32, window: &mut Window, cx: &mut gpui::App) {
    let at = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
    let font = window.text_style().font();
    for prim in &scene.prims {
        match prim {
            Prim::Rect { x, y, w, h, radius, fill: color, stroke } => {
                let bounds = Bounds::new(at(*x, *y), size(px(w * scale), px(h * scale)));
                let radius = px((radius * scale).min(w.min(*h) * scale * 0.5));
                match stroke {
                    Some(s) => window.paint_quad(quad(
                        bounds,
                        radius,
                        rgb(*color),
                        px((1.2 * scale).max(1.0)),
                        rgb(*s),
                        BorderStyle::Solid,
                    )),
                    None => window.paint_quad(fill(bounds, rgb(*color)).corner_radii(radius)),
                }
            }
            Prim::Line { pts, color, width, dashed } => {
                let mut path = PathBuilder::stroke(px((width * scale).max(0.8)));
                if *dashed {
                    path = path.dash_array(&[px(5.0 * scale), px(4.0 * scale)]);
                }
                if let Some((first, rest)) = pts.split_first() {
                    path.move_to(at(first.0, first.1));
                    for p in rest {
                        path.line_to(at(p.0, p.1));
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(*color));
                }
            }
            Prim::Poly { pts, color } => {
                let points: Vec<_> = pts.iter().map(|p| at(p.0, p.1)).collect();
                let mut path = PathBuilder::fill();
                path.add_polygon(&points, true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(*color));
                }
            }
            Prim::Text { x, y, text, size: font_size, color, align, max_w } => {
                // Dibulatkan 0,5 px agar cache glyph tidak membengkak saat zoom.
                let mut fs = (font_size * scale * 2.0).round() / 2.0;
                if fs < 4.0 || text.is_empty() {
                    continue;
                }
                let shared = SharedString::from(text.clone());
                let shape = |fs: f32, window: &mut Window| {
                    let run = TextRun {
                        len: shared.len(),
                        font: font.clone(),
                        color: rgb(*color).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    window.text_system().shape_line(shared.clone(), px(fs), &[run], None)
                };
                let mut line = shape(fs, window);
                let limit = max_w * scale;
                if f32::from(line.width) > limit && limit > 8.0 {
                    fs = (fs * limit / f32::from(line.width) * 2.0).floor() / 2.0;
                    line = shape(fs.max(4.0), window);
                }
                let width = f32::from(line.width);
                let dx = match align {
                    Align::Left => 0.0,
                    Align::Center => width * 0.5,
                    Align::Right => width,
                };
                let line_height = px(fs * 1.3);
                let anchor = at(*x, *y);
                let _ = line.paint(point(anchor.x - px(dx), anchor.y - line_height * 0.5), line_height, window, cx);
            }
        }
    }
}

/// Tombol kecil pada header kartu diagram.
pub fn tool_button(
    id: (&'static str, usize),
    label: impl Into<SharedString>,
    on_click: impl Fn(&mut MdReaderView, &mut gpui::Context<MdReaderView>) + 'static,
    view: Entity<MdReaderView>,
) -> AnyElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(1.0))
        .rounded_sm()
        .cursor_pointer()
        .text_color(rgb(ACCENT))
        .hover(|s| s.bg(rgba(0x5eead42e)))
        .on_click(move |_, _, cx| {
            view.update(cx, |this, cx| {
                on_click(this, cx);
                cx.notify();
            })
        })
        .child(label.into())
        .into_any_element()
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
