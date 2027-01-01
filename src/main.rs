#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod install;
mod markdown;
mod mermaid;

use std::{
    env, fs,
    ops::Range,
    path::{Path, PathBuf},
};

use gpui::{
    canvas, div, fill, prelude::*, px, rgb, rgba, size, AnyElement, App, Application, Bounds,
    ClickEvent, Context, FocusHandle, FontStyle, FontWeight, HighlightStyle, KeyDownEvent, Render,
    ScrollHandle, ScrollWheelEvent, SharedString, StrikethroughStyle, StyledText, TitlebarOptions,
    UnderlineStyle, Window, WindowBounds, WindowOptions,
};

use markdown::{Block, Document, ListItem, SpanKind, StyledSpanText};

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

struct MdReaderView {
    filename: String,
    doc: Document,
    sidebar_open: bool,
    fullscreen: bool,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
    active_toc: Option<usize>,
}

impl MdReaderView {
    fn new(filename: String, doc: Document, cx: &mut Context<Self>) -> Self {
        Self {
            filename,
            doc,
            sidebar_open: true,
            fullscreen: false,
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            active_toc: None,
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    fn toggle_fullscreen(&mut self, cx: &mut Context<Self>) {
        self.fullscreen = !self.fullscreen;
        cx.notify();
    }

    fn open_another_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = open_file_dialog() {
            match load_document(&path) {
                Ok((filename, doc)) => {
                    window.set_window_title(&format!("MD Reader — {filename}"));
                    self.filename = filename;
                    self.doc = doc;
                    self.active_toc = None;
                    self.scroll_handle = ScrollHandle::new();
                    cx.notify();
                }
                Err(e) => {
                    log_error(&format!("Failed to open {}: {e}", path.display()));
                }
            }
        }
    }

    fn jump_to_toc(&mut self, toc_idx: usize, block_index: usize, cx: &mut Context<Self>) {
        self.active_toc = Some(toc_idx);
        self.scroll_handle.scroll_to_top_of_item(block_index);
        cx.notify();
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

        match key {
            "[" => self.toggle_sidebar(cx),
            "f" => self.toggle_fullscreen(cx),
            "escape" => {
                if self.fullscreen {
                    self.fullscreen = false;
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut toc_container = div()
            .id("toc-scroll")
            .flex_1()
            .overflow_y_scroll()
            .py_1();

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
                .py(px(5.0))
                .pr(px(16.0))
                .pl(indent)
                .border_l_2()
                .border_color(if is_active {
                    rgb(ACCENT)
                } else {
                    rgba(0x00000000)
                })
                .bg(if is_active {
                    rgba(ACCENT_GLOW)
                } else {
                    rgba(0x00000000)
                })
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

        div()
            .w(px(280.0))
            .flex_shrink_0()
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
            )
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
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.toggle_fullscreen(cx);
                    }))
                    .child(if self.fullscreen { "Exit" } else { "Full" }),
            );

        bar.into_any_element()
    }
    fn render_progress_bar(&self) -> AnyElement {
        let scroll_handle = self.scroll_handle.clone();
        canvas(
            |bounds, _window, _cx| bounds,
            move |bounds, _prepaint, window, _cx| {
                // Full track
                window.paint_quad(fill(bounds, rgb(BORDER)));

                let max_y = f32::from(scroll_handle.max_offset().height).abs();
                let offset_y = f32::from(scroll_handle.offset().y).abs();
                let progress = if max_y > 0.5 {
                    (offset_y / max_y).clamp(0.0, 1.0)
                } else {
                    0.0
                };

                if progress > 0.0 {
                    let fill_w = f32::from(bounds.size.width) * progress;
                    let fill_bounds = Bounds::new(bounds.origin, size(px(fill_w), bounds.size.height));
                    window.paint_quad(fill(fill_bounds, rgb(ACCENT)));
                }
            },
        )
        .h(px(3.0))
        .flex_shrink_0()
        .w_full()
        .into_any_element()
    }
}

impl Render for MdReaderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("md-reader-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .overflow_hidden();

        if self.sidebar_open && !self.fullscreen {
            root = root.child(self.render_sidebar(cx));
        }

        // Scrollable content area — each block is a direct child so
        // `ScrollHandle::scroll_to_top_of_item(block_index)` maps 1:1 to TOC entries.
        let mut content_scroll = div()
            .id("content-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .on_scroll_wheel(cx.listener(|_, _: &ScrollWheelEvent, _window, cx| {
                cx.notify();
            }))
            .flex()
            .flex_col();

        for (idx, block) in self.doc.blocks.iter().enumerate() {
            let top_pad = if idx == 0 { px(44.0) } else { px(0.0) };
            let wrapper = div()
                .w_full()
                .flex()
                .justify_center()
                .px(px(28.0))
                .pt(top_pad)
                .child(div().w_full().max_w(px(820.0)).child(render_block(block, idx)));
            content_scroll = content_scroll.child(wrapper);
        }

        // Document footer
        content_scroll = content_scroll.child(
            div()
                .w_full()
                .flex()
                .justify_center()
                .px(px(28.0))
                .pt(px(40.0))
                .pb(px(64.0))
                .child(
                    div()
                        .w_full()
                        .max_w(px(820.0))
                        .pt(px(20.0))
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .flex()
                        .justify_between()
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(rgb(MUTED))
                        .child(self.filename.clone())
                        .child(format!("{} words", self.doc.word_count)),
                ),
        );

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_topbar(cx))
            .child(self.render_progress_bar())
            .child(content_scroll);

        root.child(main_col)
    }
}

// ── Markdown block renderers ──────────────────────────────────────────────────

fn render_block(block: &Block, block_id: usize) -> AnyElement {
    match block {
        Block::Heading { level, text } => render_heading(*level, text),
        Block::Paragraph(text) => div()
            .mb(px(16.0))
            .text_size(px(15.5))
            .line_height(px(26.5))
            .text_color(rgb(TEXT))
            .child(render_styled_text(text))
            .into_any_element(),
        Block::CodeBlock {
            lang,
            code,
            is_mermaid,
        } => {
            if *is_mermaid {
                mermaid::render(block_id, code, MONO_FONT)
            } else {
                render_code_block(lang, code)
            }
        }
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
            for (sub_idx, b) in inner.iter().enumerate() {
                quote = quote.child(render_block(b, block_id * 1000 + sub_idx + 1));
            }
            quote.into_any_element()
        }
        Block::List {
            ordered,
            start,
            items,
        } => render_list(*ordered, *start, items, block_id),
        Block::Table { headers, rows } => render_table(headers, rows),
        Block::Rule => div()
            .my(px(32.0))
            .w_full()
            .h(px(1.0))
            .bg(rgb(BORDER))
            .into_any_element(),
    }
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

fn render_list(ordered: bool, start: u64, items: &[ListItem], block_id: usize) -> AnyElement {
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
        for (c_idx, child) in item.children.iter().enumerate() {
            body = body.child(render_block(child, block_id * 10000 + i * 100 + c_idx + 1));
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

/// Convert `StyledSpanText` into a GPUI `StyledText`, safely sorting and
/// clamping span ranges so nested inline formatting renders cleanly.
fn render_styled_text(input: &StyledSpanText) -> StyledText {
    let text_len = input.text.len();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = input
        .spans
        .iter()
        .filter_map(|span| {
            let start = span.range.start.min(text_len);
            let end = span.range.end.min(text_len);
            if start >= end || !input.text.is_char_boundary(start) || !input.text.is_char_boundary(end)
            {
                return None;
            }
            Some((start..end, style_for_span(&span.kind)))
        })
        .collect();

    highlights.sort_by_key(|(range, _)| (range.start, range.end));

    // Flatten overlapping spans so GPUI always receives non-overlapping sorted ranges.
    let mut merged: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(highlights.len());
    for (range, style) in highlights {
        if let Some((prev_range, prev_style)) = merged.last_mut() {
            if range.start < prev_range.end {
                let prev_end = prev_range.end;
                let overlap_start = range.start;
                let overlap_end = prev_end.min(range.end);

                if overlap_start == prev_range.start {
                    let combined = prev_style.highlight(style);
                    if prev_end <= range.end {
                        prev_range.end = overlap_end;
                        *prev_style = combined;
                        if overlap_end < range.end {
                            merged.push((overlap_end..range.end, style));
                        }
                    } else {
                        let tail_style = *prev_style;
                        prev_range.end = overlap_end;
                        *prev_style = combined;
                        merged.push((overlap_end..prev_end, tail_style));
                    }
                } else {
                    let tail_style = *prev_style;
                    prev_range.end = overlap_start;
                    merged.push((overlap_start..overlap_end, tail_style.highlight(style)));
                    if overlap_end < prev_end {
                        merged.push((overlap_end..prev_end, tail_style));
                    } else if overlap_end < range.end {
                        merged.push((overlap_end..range.end, style));
                    }
                }
                continue;
            }
        }
        merged.push((range, style));
    }

    StyledText::new(SharedString::from(input.text.clone())).with_highlights(merged)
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
