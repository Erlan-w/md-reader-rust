#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod chart;
mod install;
mod markdown;
mod mermaid;

use std::{
    env, fs,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

use gpui::{
    canvas, div, fill, list, prelude::*, px, rgb, rgba, size, AnyElement, App, Application, Bounds,
    ClickEvent, Context, DispatchPhase, Entity, FocusHandle, FontStyle, FontWeight, HighlightStyle,
    HitboxBehavior, KeyDownEvent, ListAlignment, ListOffset, ListState, Pixels, Point, Render,
    ScrollHandle, ScrollWheelEvent, SharedString, StrikethroughStyle, StyledText, TitlebarOptions,
    UnderlineStyle, Window, WindowBounds, WindowOptions,
};

use markdown::{Block, Document, ListItem, SpanKind, StyledSpanText};
use mermaid::{chart_canvas, tool_button, ChartView};

// ── Theme palette (matches original dark theme) ───────────────────────────────
const BG: u32 = 0x0a0b0f;
const SURFACE: u32 = 0x12141a;
const SURFACE2: u32 = 0x1a1d26;
const BORDER: u32 = 0x252830;
const ACCENT: u32 = 0x5eead4;
const ACCENT2: u32 = 0xfbbf24;
const ACCENT_GLOW: u32 = 0x5eead41f;
const TEXT: u32 = 0xe4e6ed;
const TEXT_SECONDARY: u32 = 0x8b8fa3;
const MUTED: u32 = 0x5a5e72;
const CODE_BG: u32 = 0x0d0f14;
const HEADING: u32 = 0xf0f2f8;

#[cfg(target_os = "windows")]
const MONO_FONT: &str = "Cascadia Code";
#[cfg(target_os = "macos")]
const MONO_FONT: &str = "Menlo";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const MONO_FONT: &str = "monospace";

fn main() {
    // ── Subcommand dispatch ─────────────────────────────────────────────────
    match env::args().nth(1).as_deref() {
        Some("install") => return install::install(),
        Some("uninstall") => return install::uninstall(),
        _ => {}
    }

    // ── Parse CLI argument ──────────────────────────────────────────────────
    let md_path: PathBuf = match env::args().nth(1) {
        Some(p) => PathBuf::from(p),
        None => match open_file_dialog() {
            Some(p) => p,
            None => return,
        },
    };

    if !md_path.exists() {
        log_error(&format!("File not found: {}", md_path.display()));
        std::process::exit(1);
    }

    let (filename, doc) = match load_document(&md_path) {
        Ok(data) => data,
        Err(e) => {
            log_error(&format!("Failed to read markdown file: {e}"));
            return;
        }
    };

    let window_title = format!("MD Reader — {filename}");

    Application::new().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(800.0), px(500.0))),
            titlebar: Some(TitlebarOptions {
                title: Some(SharedString::from(window_title)),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            ..Default::default()
        };

        cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| MdReaderView::new(filename, doc, cx));
            view.read(cx).focus_handle.focus(window);
            view
        })
        .expect("Failed to open GPUI window");

        cx.activate(true);
    });
}

const SIDEBAR_W: f32 = 280.0;
const TOC_ROW_H: f32 = 28.0;

pub struct MdReaderView {
    filename: String,
    doc: Rc<Document>,
    sidebar_open: bool,
    fullscreen: bool,
    focus_handle: FocusHandle,
    list: ListState,
    toc_scroll: ScrollHandle,
    active_toc: Option<usize>,
    /// TOC yang diklik; tetap aktif sampai pengguna menggulir sendiri.
    pinned_toc: Option<usize>,

    // Animasi. Semua berhenti total saat diam, jadi tidak ada redraw tambahan.
    last_frame: Option<Instant>,
    scroll_pending: f32,
    sidebar_t: f32,
    intro_t: f32,
    indicator_y: f32,
    overlay_t: f32,
    measured_width: Pixels,

    charts: Vec<ChartView>,
    overlay: Option<usize>,
    overlay_open: bool,
    overlay_view: ChartView,
    pub drag: Option<(usize, bool, Point<Pixels>)>,
}

/// Dekati `goal` secara eksponensial; `true` selama belum sampai.
fn approach(value: &mut f32, goal: f32, k: f32, epsilon: f32) -> bool {
    if (goal - *value).abs() <= epsilon {
        *value = goal;
        false
    } else {
        *value += (goal - *value) * k;
        true
    }
}

fn new_list(doc: &Document) -> ListState {
    // +1 untuk footer. `measure_all` membuat tinggi (dan posisi TOC) akurat.
    ListState::new(doc.blocks.len() + 1, ListAlignment::Top, px(400.0)).measure_all()
}

impl MdReaderView {
    fn new(filename: String, doc: Document, cx: &mut Context<Self>) -> Self {
        let list = new_list(&doc);
        let charts = vec![ChartView::default(); doc.charts.len()];
        Self {
            filename,
            list,
            charts,
            doc: Rc::new(doc),
            sidebar_open: true,
            fullscreen: false,
            focus_handle: cx.focus_handle(),
            toc_scroll: ScrollHandle::new(),
            active_toc: None,
            pinned_toc: None,
            last_frame: None,
            scroll_pending: 0.0,
            sidebar_t: 1.0,
            intro_t: 0.0,
            indicator_y: 0.0,
            overlay_t: 0.0,
            measured_width: px(0.0),
            overlay: None,
            overlay_open: false,
            overlay_view: ChartView::default(),
            drag: None,
        }
    }

    pub fn chart_view(&mut self, ix: usize, overlay: bool) -> &mut ChartView {
        if overlay {
            &mut self.overlay_view
        } else {
            &mut self.charts[ix]
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fullscreen = !self.fullscreen;
        window.toggle_fullscreen();
        cx.notify();
    }

    fn open_overlay(&mut self, ix: usize) {
        self.overlay = Some(ix);
        self.overlay_open = true;
        self.overlay_view = ChartView::default();
    }

    fn open_another_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dialog asinkron: tidak memblokir event loop GPUI.
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Markdown", &["md", "markdown"])
            .add_filter("All files", &["*"])
            .set_title("Open Markdown File")
            .pick_file();
        cx.spawn_in(window, async move |this, cx| {
            let Some(file) = dialog.await else { return };
            let path = file.path().to_path_buf();
            let _ = this.update_in(cx, |this, window, cx| match load_document(&path) {
                Ok((filename, doc)) => {
                    window.set_window_title(&format!("MD Reader — {filename}"));
                    this.list = new_list(&doc);
                    this.charts = vec![ChartView::default(); doc.charts.len()];
                    this.doc = Rc::new(doc);
                    this.filename = filename;
                    this.toc_scroll = ScrollHandle::new();
                    this.active_toc = None;
                    this.pinned_toc = None;
                    this.scroll_pending = 0.0;
                    this.intro_t = 0.0;
                    this.indicator_y = 0.0;
                    this.measured_width = px(0.0);
                    this.overlay = None;
                    this.overlay_open = false;
                    this.drag = None;
                    cx.notify();
                }
                Err(e) => log_error(&format!("Failed to open {}: {e}", path.display())),
            });
        })
        .detach();
    }

    fn scroll_position(&self) -> (f32, f32) {
        (
            -f32::from(self.list.scroll_px_offset_for_scrollbar().y),
            f32::from(self.list.max_offset_for_scrollbar().height),
        )
    }

    /// Antrikan gulir halus sejauh `distance` px (positif = ke bawah).
    fn smooth_scroll(&mut self, distance: f32, cx: &mut Context<Self>) {
        let (position, max) = self.scroll_position();
        // Arah berbalik: buang sisa gerak lama agar responsif.
        if distance * self.scroll_pending < 0.0 {
            self.scroll_pending = 0.0;
        }
        self.scroll_pending = (self.scroll_pending + distance).clamp(-position, (max - position).max(0.0));
        self.pinned_toc = None;
        cx.notify();
    }

    fn jump_to_toc(&mut self, toc_idx: usize, block_index: usize, cx: &mut Context<Self>) {
        // Hitung posisi piksel target, kembalikan, lalu animasikan ke sana.
        let current = self.list.logical_scroll_top();
        let (position, max) = self.scroll_position();
        self.list.scroll_to(ListOffset { item_ix: block_index, offset_in_item: px(0.0) });
        let (target, _) = self.scroll_position();
        self.list.scroll_to(current);
        self.scroll_pending = target.min(max) - position;
        self.pinned_toc = Some(toc_idx);
        cx.notify();
    }

    /// Majukan semua animasi satu frame; `true` jika masih ada yang bergerak.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f32().min(1.0 / 20.0));
        let k = |speed: f32| 1.0 - (-speed * dt).exp();

        let mut active = false;
        if self.scroll_pending != 0.0 {
            let mut step = self.scroll_pending * k(16.0);
            if (self.scroll_pending - step).abs() < 1.0 {
                step = self.scroll_pending;
            }
            self.list.scroll_by(px(step));
            self.scroll_pending -= step;
            active |= self.scroll_pending != 0.0;
        }
        let sidebar_goal = if self.sidebar_open && !self.fullscreen { 1.0 } else { 0.0 };
        active |= approach(&mut self.sidebar_t, sidebar_goal, k(16.0), 0.004);
        active |= approach(&mut self.intro_t, 1.0, k(10.0), 0.005);
        let overlay_goal = if self.overlay_open { 1.0 } else { 0.0 };
        active |= approach(&mut self.overlay_t, overlay_goal, k(18.0), 0.01);
        if !self.overlay_open && self.overlay_t == 0.0 {
            self.overlay = None;
        }
        for view in &mut self.charts {
            active |= view.step(k(18.0));
        }
        active |= self.overlay_view.step(k(18.0));

        // Bagian aktif di TOC mengikuti posisi baca.
        let top = self.list.logical_scroll_top().item_ix;
        let current = self
            .pinned_toc
            .or_else(|| self.doc.toc.iter().rposition(|t| t.block_index <= top));
        if current != self.active_toc {
            self.active_toc = current;
            if let Some(i) = current {
                self.toc_scroll.scroll_to_item(i + 1);
            }
        }
        if let Some(i) = self.active_toc {
            active |= approach(&mut self.indicator_y, i as f32 * TOC_ROW_H, k(18.0), 0.5);
        }

        self.last_frame = active.then_some(now);
        active
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let has_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if has_cmd && key.eq_ignore_ascii_case("o") {
            self.open_another_file(window, cx);
            return;
        }
        if has_cmd || event.keystroke.modifiers.alt {
            return;
        }

        if self.overlay_open {
            match key {
                "escape" => self.overlay_open = false,
                "+" | "=" => self.overlay_view.zoom_by(1.25, (0.0, 0.0)),
                "-" => self.overlay_view.zoom_by(0.8, (0.0, 0.0)),
                "0" => self.overlay_view.reset(),
                _ => return,
            }
            cx.notify();
            return;
        }

        let page = f32::from(self.list.viewport_bounds().size.height) * 0.9;
        match key {
            "[" => self.toggle_sidebar(cx),
            "f" => self.toggle_fullscreen(window, cx),
            "escape" if self.fullscreen => self.toggle_fullscreen(window, cx),
            "down" => self.smooth_scroll(60.0, cx),
            "up" => self.smooth_scroll(-60.0, cx),
            "pagedown" | "space" => self.smooth_scroll(page, cx),
            "pageup" => self.smooth_scroll(-page, cx),
            "home" => self.smooth_scroll(-self.scroll_position().0, cx),
            "end" => self.smooth_scroll(f32::MAX, cx),
            _ => {}
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut toc_container = div()
            .id("toc-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.toc_scroll)
            .flex()
            .flex_col()
            .relative();
        // Sorotan yang meluncur ke bagian aktif.
        let mut indicator = div().absolute().left_0().w_full().h(px(TOC_ROW_H));
        if self.active_toc.is_some() {
            indicator = indicator
                .top(px(self.indicator_y))
                .bg(rgba(ACCENT_GLOW))
                .border_l_2()
                .border_color(rgb(ACCENT));
        }
        toc_container = toc_container.child(indicator);

        for (toc_idx, item) in self.doc.toc.iter().enumerate() {
            let block_index = item.block_index;
            let is_active = self.active_toc == Some(toc_idx);
            let indent = match item.level {
                1 => px(20.0),
                2 => px(32.0),
                3 => px(46.0),
                _ => px(58.0),
            };
            let text_size = match item.level {
                1 | 2 => px(12.5),
                3 => px(11.8),
                _ => px(11.2),
            };
            let text_color = if is_active {
                rgb(ACCENT)
            } else if item.level >= 4 {
                rgb(MUTED)
            } else {
                rgb(TEXT_SECONDARY)
            };

            let mut row = div()
                .id(("toc-item", toc_idx))
                .w_full()
                .h(px(TOC_ROW_H))
                .flex_shrink_0()
                .line_height(px(TOC_ROW_H))
                .pr(px(16.0))
                .pl(indent)
                .text_color(text_color)
                .text_size(text_size)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(TEXT)).bg(rgba(ACCENT_GLOW)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.jump_to_toc(toc_idx, block_index, cx);
                }))
                .child(item.title.clone());

            if is_active {
                row = row.font_weight(FontWeight::MEDIUM);
            }

            toc_container = toc_container.child(row);
        }

        if self.doc.toc.is_empty() {
            toc_container = toc_container.child(
                div()
                    .px(px(20.0))
                    .py(px(8.0))
                    .text_size(px(11.5))
                    .text_color(rgb(MUTED))
                    .child("No headings found"),
            );
        }

        let panel = div()
            .absolute()
            .top_0()
            // Saat animasi panel meluncur keluar ke kiri.
            .left(px(-SIDEBAR_W * (1.0 - self.sidebar_t)))
            .w(px(SIDEBAR_W))
            .h_full()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .px(px(20.0))
                    .pt(px(16.0))
                    .pb(px(14.0))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(mermaid::app_logo_icon(14.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(ACCENT))
                            .child("MD READER"),
                    ),
            )
            .child(
                div()
                    .px(px(20.0))
                    .py(px(14.0))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(MUTED))
                            .child("FILE"),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.5))
                            .text_color(rgb(ACCENT2))
                            .child(self.filename.clone()),
                    ),
            )
            .child(
                div()
                    .px(px(20.0))
                    .pt(px(14.0))
                    .pb(px(6.0))
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(MUTED))
                    .child("CONTENTS"),
            )
            .child(toc_container)
            .child(
                div()
                    .px(px(20.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .font_family(MONO_FONT)
                    .text_size(px(10.0))
                    .text_color(rgb(MUTED))
                    .child(format!("v{} · GPUI", env!("CARGO_PKG_VERSION"))),
            );

        div()
            .relative()
            .flex_shrink_0()
            .h_full()
            .w(px(SIDEBAR_W * self.sidebar_t))
            .overflow_hidden()
            .child(panel)
            .into_any_element()
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let stats = format!(
            "{} words · {} min read",
            self.doc.word_count, self.doc.read_time
        );

        let mut bar = div()
            .h(px(52.0))
            .flex_shrink_0()
            .w_full()
            .bg(rgb(SURFACE))
            .border_b_1()
            .border_color(rgb(BORDER))
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(16.0));

        if !self.fullscreen {
            bar = bar.child(
                div()
                    .id("btn-sidebar")
                    .px(px(9.0))
                    .py(px(5.0))
                    .rounded_md()
                    .text_size(px(14.0))
                    .text_color(rgb(TEXT_SECONDARY))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(TEXT)).bg(rgb(SURFACE2)))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.toggle_sidebar(cx);
                    }))
                    .child("≡"),
            );
        }

        if !self.sidebar_open || self.fullscreen {
            bar = bar.child(mermaid::app_logo_icon(14.0));
        }

        bar = bar
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .child(self.filename.clone()),
            )
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(10.5))
                    .px(px(10.0))
                    .py(px(3.0))
                    .rounded_full()
                    .bg(rgba(ACCENT_GLOW))
                    .border_1()
                    .border_color(rgba(0x5eead42e))
                    .text_color(rgb(ACCENT))
                    .whitespace_nowrap()
                    .child(stats),
            )
            .child(
                div()
                    .id("btn-open")
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT_SECONDARY))
                    .cursor_pointer()
                    .hover(|s| {
                        s.text_color(rgb(TEXT))
                            .border_color(rgb(MUTED))
                            .bg(rgb(SURFACE2))
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_another_file(window, cx);
                    }))
                    .child("Open"),
            )
            .child(
                div()
                    .id("btn-fullscreen")
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT_SECONDARY))
                    .cursor_pointer()
                    .hover(|s| {
                        s.text_color(rgb(TEXT))
                            .border_color(rgb(MUTED))
                            .bg(rgb(SURFACE2))
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.toggle_fullscreen(window, cx);
                    }))
                    .child(if self.fullscreen { "Exit" } else { "Full" }),
            );

        bar.into_any_element()
    }
    fn render_progress_bar(&self) -> AnyElement {
        let list = self.list.clone();
        let measured = self.measured_width;
        canvas(
            |bounds, _window, _cx| bounds,
            move |bounds, _prepaint, window, _cx| {
                window.paint_quad(fill(bounds, rgb(BORDER)));
                let max = f32::from(list.max_offset_for_scrollbar().height);
                let pos = -f32::from(list.scroll_px_offset_for_scrollbar().y);
                if max > 0.5 && pos > 0.0 {
                    let w = f32::from(bounds.size.width) * (pos / max).min(1.0);
                    let bar = Bounds::new(bounds.origin, size(px(w), bounds.size.height));
                    window.paint_quad(fill(bar, rgb(ACCENT)));
                }
                // Lebar baru (frame pertama / resize): satu frame lagi untuk ukur ulang.
                let width = list.viewport_bounds().size.width;
                if width != measured {
                    window.request_animation_frame();
                }
            },
        )
        .h(px(3.0))
        .flex_shrink_0()
        .w_full()
        .into_any_element()
    }

    fn render_item(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let column = |child: AnyElement| div().w_full().max_w(px(820.0)).flex().flex_col().child(child);
        let wrapper = div().w_full().flex().justify_center().px(px(28.0));
        let doc = self.doc.clone();
        let Some(block) = doc.blocks.get(ix) else {
            return wrapper
                .pt(px(40.0))
                .pb(px(64.0))
                .child(column(
                    div()
                        .pt(px(20.0))
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .flex()
                        .justify_between()
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(rgb(MUTED))
                        .child(self.filename.clone())
                        .child(format!("{} words", doc.word_count))
                        .into_any_element(),
                ))
                .into_any_element();
        };
        let ctx = BlockCtx { view: cx.entity(), doc: &doc, charts: &self.charts, width: self.measured_width };
        wrapper
            .pt(px(if ix == 0 { 44.0 } else { 0.0 }))
            .child(column(render_block(block, &ctx)))
            .into_any_element()
    }

    fn render_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ix = self.overlay?;
        let scene = self.doc.charts.get(ix)?.clone();
        let view = cx.entity();
        let inset = px(24.0 + (1.0 - self.overlay_t) * 40.0);
        let bar = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(rgb(BORDER))
            .text_size(px(13.0))
            .child(div().flex_1().text_color(rgb(MUTED)).child(format!("{} · scroll = zoom, seret = geser, Esc = tutup", scene.kind)))
            .child(tool_button(("o-out", ix), "−", |this, _| this.overlay_view.zoom_by(0.8, (0.0, 0.0)), view.clone()))
            .child(format!("{:.0}%", self.overlay_view.zoom * 100.0))
            .child(tool_button(("o-in", ix), "+", |this, _| this.overlay_view.zoom_by(1.25, (0.0, 0.0)), view.clone()))
            .child(tool_button(("o-reset", ix), "Reset", |this, _| this.overlay_view.reset(), view.clone()))
            .child(tool_button(("o-close", ix), "Tutup", |this, _| this.overlay_open = false, view.clone()));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x000000c0))
                .opacity(self.overlay_t)
                .child(
                    div()
                        .absolute()
                        .top(inset)
                        .bottom(inset)
                        .left(inset)
                        .right(inset)
                        .flex()
                        .flex_col()
                        .rounded_lg()
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .overflow_hidden()
                        .child(bar)
                        .child(div().flex_1().min_h_0().cursor_pointer().child(chart_canvas(
                            view,
                            ix,
                            scene,
                            self.overlay_view,
                            true,
                        ))),
                )
                .into_any_element(),
        )
    }
}

impl Render for MdReaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Lebar konten berubah: ukur ulang semua tinggi, setelah animasi panel selesai.
        let width = self.list.viewport_bounds().size.width;
        let sidebar_still = self.sidebar_t == 0.0 || self.sidebar_t == 1.0;
        let goal_reached = (self.sidebar_t == 1.0) == (self.sidebar_open && !self.fullscreen);
        if width != self.measured_width && sidebar_still && goal_reached {
            let top = self.list.logical_scroll_top();
            self.list.reset(self.doc.blocks.len() + 1);
            self.list.scroll_to(top);
            self.measured_width = width;
        }
        if self.tick() {
            window.request_animation_frame();
        }

        let mut root = div()
            .id("md-reader-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .overflow_hidden();

        if self.sidebar_t > 0.0 {
            root = root.child(self.render_sidebar(cx));
        }

        let view = cx.entity();
        let items = view.clone();
        let content = list(self.list.clone(), move |ix, _window, cx| {
            items.update(cx, |this, cx| this.render_item(ix, cx))
        })
        .size_full();

        // Dipasang setelah list, sehingga diagram (Ctrl+scroll) ditangani lebih dulu,
        // lalu roda mouse diubah menjadi gulir halus sebelum list memprosesnya.
        let wheel = canvas(
            |bounds, window, _cx| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_bounds, hitbox, window, _cx| {
                window.on_mouse_event(move |e: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    if !(e.modifiers.control || e.modifiers.platform) {
                        let dy = f32::from(e.delta.pixel_delta(px(22.0)).y);
                        view.update(cx, |this, cx| this.smooth_scroll(-dy, cx));
                    }
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_topbar(cx))
            .child(self.render_progress_bar())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .top(px((1.0 - self.intro_t) * 16.0))
                    .opacity(self.intro_t)
                    .child(content)
                    .child(wheel),
            );

        root.child(main_col).children(self.render_overlay(cx))
    }
}

// ── Markdown block renderers ──────────────────────────────────────────────────

struct BlockCtx<'a> {
    view: Entity<MdReaderView>,
    doc: &'a Document,
    charts: &'a [ChartView],
    width: Pixels,
}

fn render_block(block: &Block, ctx: &BlockCtx) -> AnyElement {
    match block {
        Block::Heading { level, text } => render_heading(*level, text),
        Block::Paragraph(text) => div()
            .mb(px(16.0))
            .text_size(px(15.5))
            .line_height(px(26.5))
            .text_color(rgb(TEXT))
            .child(render_styled_text(text))
            .into_any_element(),
        Block::CodeBlock { lang, code, .. } => render_code_block(lang, code),
        Block::Chart(ix) => render_chart(*ix, ctx),
        Block::BlockQuote(inner) => {
            let mut quote = div()
                .my(px(18.0))
                .px(px(18.0))
                .py(px(12.0))
                .border_l_4()
                .border_color(rgb(ACCENT))
                .bg(rgba(ACCENT_GLOW))
                .rounded_r_md()
                .text_color(rgb(TEXT_SECONDARY))
                .flex()
                .flex_col();
            for b in inner {
                quote = quote.child(render_block(b, ctx));
            }
            quote.into_any_element()
        }
        Block::List { ordered, start, items } => render_list(*ordered, *start, items, ctx),
        Block::Table { headers, rows } => render_table(headers, rows),
        Block::Rule => div()
            .my(px(32.0))
            .w_full()
            .h(px(1.0))
            .bg(rgb(BORDER))
            .into_any_element(),
    }
}

fn render_chart(ix: usize, ctx: &BlockCtx) -> AnyElement {
    let scene = ctx.doc.charts[ix].clone();
    let state = ctx.charts[ix];
    let column = (f32::from(ctx.width) - 56.0).clamp(200.0, 820.0);
    let column = if ctx.width == px(0.0) { 820.0 } else { column };
    let height = (scene.h * (column / scene.w).min(1.0)).clamp(140.0, 560.0);
    let view = ctx.view.clone();

    div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(rgba(0x5eead440))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(16.0))
                .py(px(5.0))
                .bg(rgb(CODE_BG))
                .border_b_1()
                .border_color(rgb(BORDER))
                .font_family(MONO_FONT)
                .text_size(px(11.0))
                .text_color(rgb(MUTED))
                .child(div().flex_1().child(format!("MERMAID · {} · Ctrl+scroll = zoom", scene.kind)))
                .child(tool_button(("c-out", ix), "−", move |this, _| this.charts[ix].zoom_by(0.8, (0.0, 0.0)), view.clone()))
                .child(format!("{:.0}%", state.zoom * 100.0))
                .child(tool_button(("c-in", ix), "+", move |this, _| this.charts[ix].zoom_by(1.25, (0.0, 0.0)), view.clone()))
                .child(tool_button(("c-reset", ix), "Reset", move |this, _| this.charts[ix].reset(), view.clone()))
                .child(tool_button(("c-full", ix), "Perbesar", move |this, _| this.open_overlay(ix), view.clone())),
        )
        .child(
            div()
                .w_full()
                .h(px(height))
                .child(chart_canvas(view, ix, scene, state, false)),
        )
        .into_any_element()
}

fn render_heading(level: u8, text: &StyledSpanText) -> AnyElement {
    let styled = render_styled_text(text);
    match level {
        1 => div()
            .mt(px(8.0))
            .mb(px(18.0))
            .text_size(px(34.0))
            .font_weight(FontWeight::EXTRA_BOLD)
            .line_height(px(42.0))
            .text_color(rgb(HEADING))
            .child(styled)
            .into_any_element(),
        2 => div()
            .mt(px(36.0))
            .mb(px(14.0))
            .pb(px(10.0))
            .border_b_1()
            .border_color(rgb(BORDER))
            .text_size(px(24.0))
            .font_weight(FontWeight::BOLD)
            .line_height(px(32.0))
            .text_color(rgb(HEADING))
            .child(styled)
            .into_any_element(),
        3 => div()
            .mt(px(26.0))
            .mb(px(10.0))
            .text_size(px(19.5))
            .font_weight(FontWeight::BOLD)
            .line_height(px(27.0))
            .text_color(rgb(HEADING))
            .child(styled)
            .into_any_element(),
        4 => div()
            .mt(px(20.0))
            .mb(px(8.0))
            .text_size(px(16.5))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(24.0))
            .text_color(rgb(ACCENT2))
            .child(styled)
            .into_any_element(),
        5 => div()
            .mt(px(16.0))
            .mb(px(6.0))
            .text_size(px(14.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(TEXT_SECONDARY))
            .child(styled)
            .into_any_element(),
        _ => div()
            .mt(px(14.0))
            .mb(px(6.0))
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(MUTED))
            .child(styled)
            .into_any_element(),
    }
}

fn render_code_block(lang: &str, code: &str) -> AnyElement {
    let label = if lang.is_empty() {
        "CODE".to_string()
    } else {
        lang.to_uppercase()
    };

    div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .bg(rgb(CODE_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(16.0))
                .py(px(7.0))
                .bg(rgb(SURFACE))
                .border_b_1()
                .border_color(rgb(BORDER))
                .font_family(MONO_FONT)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(MUTED))
                .child(label),
        )
        .child(
            div()
                .px(px(18.0))
                .py(px(14.0))
                .font_family(MONO_FONT)
                .text_size(px(13.0))
                .line_height(px(21.5))
                .text_color(rgb(TEXT))
                .child(code.to_string()),
        )
        .into_any_element()
}

fn render_list(ordered: bool, start: u64, items: &[ListItem], ctx: &BlockCtx) -> AnyElement {
    let mut list = div().mb(px(16.0)).pl(px(8.0)).flex().flex_col().gap(px(6.0));

    for (i, item) in items.iter().enumerate() {
        let marker = if let Some(checked) = item.checked {
            if checked {
                "☑".to_string()
            } else {
                "☐".to_string()
            }
        } else if ordered {
            format!("{}.", start + i as u64)
        } else {
            "•".to_string()
        };

        let mut body = div().flex_1().min_w_0().flex().flex_col().gap(px(4.0));
        if !item.content.text.is_empty() {
            body = body.child(
                div()
                    .text_size(px(15.0))
                    .line_height(px(24.5))
                    .text_color(rgb(TEXT))
                    .child(render_styled_text(&item.content)),
            );
        }
        for child in &item.children {
            body = body.child(render_block(child, ctx));
        }

        list = list.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .min_w(px(18.0))
                        .text_size(px(14.5))
                        .line_height(px(24.5))
                        .text_color(rgb(ACCENT))
                        .child(marker),
                )
                .child(body),
        );
    }

    list.into_any_element()
}

fn render_table(headers: &[StyledSpanText], rows: &[Vec<StyledSpanText>]) -> AnyElement {
    let mut table = div()
        .my(px(18.0))
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .overflow_hidden()
        .flex()
        .flex_col();

    if !headers.is_empty() {
        let mut header_row = div()
            .w_full()
            .flex()
            .flex_row()
            .bg(rgb(SURFACE2))
            .border_b_1()
            .border_color(rgb(BORDER));
        for cell in headers {
            header_row = header_row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(ACCENT))
                    .child(render_styled_text(cell)),
            );
        }
        table = table.child(header_row);
    }

    for (row_idx, row) in rows.iter().enumerate() {
        let mut row_el = div()
            .w_full()
            .flex()
            .flex_row()
            .bg(if row_idx % 2 == 0 {
                rgb(SURFACE)
            } else {
                rgb(BG)
            });
        if row_idx + 1 < rows.len() {
            row_el = row_el.border_b_1().border_color(rgb(BORDER));
        }
        for cell in row {
            row_el = row_el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(9.0))
                    .text_size(px(13.5))
                    .line_height(px(21.0))
                    .text_color(rgb(TEXT))
                    .child(render_styled_text(cell)),
            );
        }
        table = table.child(row_el);
    }

    table.into_any_element()
}

/// Ubah `StyledSpanText` menjadi `StyledText`. Rentang dipotong di setiap batas
/// span sehingga gaya bertumpuk digabung dan hasilnya tidak pernah overlap.
fn render_styled_text(input: &StyledSpanText) -> StyledText {
    let text = SharedString::from(input.text.clone());
    if input.spans.is_empty() {
        return StyledText::new(text);
    }
    let mut cuts: Vec<usize> = input.spans.iter().flat_map(|s| [s.range.start, s.range.end]).collect();
    cuts.retain(|&i| input.text.is_char_boundary(i));
    cuts.sort_unstable();
    cuts.dedup();

    let highlights: Vec<(Range<usize>, HighlightStyle)> = cuts
        .windows(2)
        .filter_map(|w| {
            input
                .spans
                .iter()
                .filter(|s| s.range.start <= w[0] && s.range.end >= w[1])
                .map(|s| style_for_span(&s.kind))
                .reduce(|a, b| a.highlight(b))
                .map(|style| (w[0]..w[1], style))
        })
        .collect();

    StyledText::new(text).with_highlights(highlights)
}

fn style_for_span(kind: &SpanKind) -> HighlightStyle {
    match kind {
        SpanKind::Bold => HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            color: Some(rgb(HEADING).into()),
            ..Default::default()
        },
        SpanKind::Italic => HighlightStyle {
            font_style: Some(FontStyle::Italic),
            ..Default::default()
        },
        SpanKind::Code => HighlightStyle {
            color: Some(rgb(ACCENT2).into()),
            background_color: Some(rgb(CODE_BG).into()),
            ..Default::default()
        },
        SpanKind::Strikethrough => HighlightStyle {
            color: Some(rgb(TEXT_SECONDARY).into()),
            strikethrough: Some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(rgb(TEXT_SECONDARY).into()),
            }),
            ..Default::default()
        },
        SpanKind::Link => HighlightStyle {
            color: Some(rgb(ACCENT).into()),
            underline: Some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(rgb(ACCENT).into()),
                wavy: false,
            }),
            ..Default::default()
        },
    }
}

// ── File I/O & logging ────────────────────────────────────────────────────────

fn load_document(md_path: &Path) -> Result<(String, Document), Box<dyn std::error::Error>> {
    let raw = fs::read_to_string(md_path)?;
    let filename = md_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let doc = markdown::parse(&raw);
    Ok((filename, doc))
}

fn open_file_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Markdown", &["md", "markdown"])
        .add_filter("All files", &["*"])
        .set_title("Open Markdown File")
        .pick_file()
}

fn log_error(msg: &str) {
    if let Some(data_dir) = dirs::data_local_dir() {
        let log_dir = data_dir.join("MDReader");
        let _ = fs::create_dir_all(&log_dir);
        let log_path = log_dir.join("error.log");
        let line = format!("{msg}\n");
        use std::io::Write;
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
    eprintln!("{msg}");
}
