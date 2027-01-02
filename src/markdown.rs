/// markdown.rs — Fast Markdown → AST block parser for native GPUI rendering.
use std::ops::Range;
use std::rc::Rc;

use crate::chart::{self, Scene};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Parsed Markdown document ready for native rendering in GPUI.
#[derive(Clone, Debug)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub toc: Vec<TocItem>,
    /// Diagram yang sudah di-parse dan di-layout sekali saja.
    pub charts: Vec<Rc<Scene>>,
    pub word_count: usize,
    pub read_time: usize,
}

#[derive(Clone, Debug)]
pub struct TocItem {
    pub level: u8,
    pub title: String,
    pub block_index: usize,
}

#[derive(Clone, Debug)]
pub enum Block {
    Heading {
        level: u8,
        text: StyledSpanText,
    },
    Paragraph(StyledSpanText),
    CodeBlock {
        lang: String,
        code: String,
        is_mermaid: bool,
    },
    /// Indeks ke `Document::charts`.
    Chart(usize),
    BlockQuote(Vec<Block>),
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Table {
        headers: Vec<StyledSpanText>,
        rows: Vec<Vec<StyledSpanText>>,
    },
    Rule,
}

#[derive(Clone, Debug)]
pub struct ListItem {
    pub checked: Option<bool>,
    pub content: StyledSpanText,
    pub children: Vec<Block>,
}

#[derive(Clone, Debug, Default)]
pub struct StyledSpanText {
    pub text: String,
    pub spans: Vec<InlineSpan>,
}

#[derive(Clone, Debug)]
pub struct InlineSpan {
    pub range: Range<usize>,
    pub kind: SpanKind,
}

#[derive(Clone, Debug)]
pub enum SpanKind {
    Bold,
    Italic,
    Code,
    Strikethrough,
    Link,
}

/// Parse raw Markdown text into a structured `Document`.
pub fn parse(input: &str) -> Document {
    let word_count = input
        .split_whitespace()
        .filter(|w| !w.is_empty())
        .count();
    let read_time = if word_count == 0 {
        0
    } else {
        (word_count as f64 / 200.0).ceil() as usize
    };

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    let events: Vec<Event<'_>> = Parser::new_ext(input, options).collect();
    let mut pos = 0;
    let mut toc = Vec::new();
    let mut blocks = parse_blocks(&events, &mut pos, &mut Some(&mut toc), None);
    let mut charts = Vec::new();
    build_charts(&mut blocks, &mut charts);

    Document {
        blocks,
        toc,
        charts,
        word_count,
        read_time,
    }
}

/// Ganti blok mermaid yang didukung dengan `Block::Chart`.
fn build_charts(blocks: &mut [Block], charts: &mut Vec<Rc<Scene>>) {
    for block in blocks {
        match block {
            Block::CodeBlock { code, is_mermaid: true, .. } => {
                if let Some(scene) = chart::build(code) {
                    charts.push(Rc::new(scene));
                    *block = Block::Chart(charts.len() - 1);
                }
            }
            Block::BlockQuote(inner) => build_charts(inner, charts),
            Block::List { items, .. } => {
                for item in items {
                    build_charts(&mut item.children, charts);
                }
            }
            _ => {}
        }
    }
}

fn parse_blocks(
    events: &[Event<'_>],
    pos: &mut usize,
    toc: &mut Option<&mut Vec<TocItem>>,
    stop_at: Option<&TagEnd>,
) -> Vec<Block> {
    let mut blocks = Vec::new();

    while *pos < events.len() {
        if let Some(end_tag) = stop_at {
            if let Event::End(tag) = &events[*pos] {
                if std::mem::discriminant(tag) == std::mem::discriminant(end_tag) {
                    *pos += 1;
                    break;
                }
            }
        }

        match &events[*pos] {
            Event::Start(Tag::Heading { level, .. }) => {
                let lvl = heading_level_num(*level);
                *pos += 1;
                let text = parse_inline(events, pos, &TagEnd::Heading(*level));
                let block_index = blocks.len();
                if lvl <= 4 {
                    if let Some(toc_vec) = toc.as_deref_mut() {
                        toc_vec.push(TocItem {
                            level: lvl,
                            title: text.text.clone(),
                            block_index,
                        });
                    }
                }
                blocks.push(Block::Heading { level: lvl, text });
            }

            Event::Start(Tag::Paragraph) => {
                *pos += 1;
                let text = parse_inline(events, pos, &TagEnd::Paragraph);
                if !text.text.is_empty() {
                    blocks.push(Block::Paragraph(text));
                }
            }

            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                *pos += 1;
                let mut code = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::End(TagEnd::CodeBlock) => {
                            *pos += 1;
                            break;
                        }
                        Event::Text(t) | Event::Code(t) => {
                            code.push_str(t);
                            *pos += 1;
                        }
                        _ => {
                            *pos += 1;
                        }
                    }
                }
                let trimmed = code.trim_end_matches('\n').to_string();
                let is_mermaid = lang.eq_ignore_ascii_case("mermaid");
                blocks.push(Block::CodeBlock {
                    lang,
                    code: trimmed,
                    is_mermaid,
                });
            }

            Event::Start(Tag::BlockQuote(_)) => {
                *pos += 1;
                let mut no_toc = None;
                let inner = parse_blocks(
                    events,
                    pos,
                    &mut no_toc,
                    Some(&TagEnd::BlockQuote(None)),
                );
                blocks.push(Block::BlockQuote(inner));
            }

            Event::Start(Tag::List(first_item)) => {
                let ordered = first_item.is_some();
                let start = first_item.unwrap_or(1);
                *pos += 1;
                let items = parse_list_items(events, pos);
                blocks.push(Block::List {
                    ordered,
                    start,
                    items,
                });
            }

            Event::Start(Tag::Table(_)) => {
                *pos += 1;
                let (headers, rows) = parse_table(events, pos);
                blocks.push(Block::Table { headers, rows });
            }

            Event::Rule => {
                blocks.push(Block::Rule);
                *pos += 1;
            }

            _ => {
                *pos += 1;
            }
        }
    }

    blocks
}

fn parse_list_items(events: &[Event<'_>], pos: &mut usize) -> Vec<ListItem> {
    let mut items = Vec::new();

    while *pos < events.len() {
        match &events[*pos] {
            Event::End(TagEnd::List(_)) => {
                *pos += 1;
                break;
            }
            Event::Start(Tag::Item) => {
                *pos += 1;
                items.push(parse_single_list_item(events, pos));
            }
            _ => {
                *pos += 1;
            }
        }
    }

    items
}

fn parse_single_list_item(events: &[Event<'_>], pos: &mut usize) -> ListItem {
    let mut checked = None;
    let mut content = StyledSpanText::default();
    let mut children = Vec::new();
    let mut style_stack: Vec<(usize, SpanKind)> = Vec::new();

    while *pos < events.len() {
        match &events[*pos] {
            Event::End(TagEnd::Item) => {
                *pos += 1;
                break;
            }
            Event::TaskListMarker(is_checked) => {
                checked = Some(*is_checked);
                *pos += 1;
            }
            Event::Start(Tag::List(first)) => {
                let ordered = first.is_some();
                let start = first.unwrap_or(1);
                *pos += 1;
                let nested = parse_list_items(events, pos);
                children.push(Block::List {
                    ordered,
                    start,
                    items: nested,
                });
            }
            Event::Start(Tag::Paragraph) => {
                *pos += 1;
                let p = parse_inline(events, pos, &TagEnd::Paragraph);
                if content.text.is_empty() {
                    content = p;
                } else {
                    children.push(Block::Paragraph(p));
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                *pos += 1;
                let mut code = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::End(TagEnd::CodeBlock) => {
                            *pos += 1;
                            break;
                        }
                        Event::Text(t) | Event::Code(t) => {
                            code.push_str(t);
                            *pos += 1;
                        }
                        _ => {
                            *pos += 1;
                        }
                    }
                }
                let is_mermaid = lang.eq_ignore_ascii_case("mermaid");
                children.push(Block::CodeBlock {
                    lang,
                    code: code.trim_end_matches('\n').to_string(),
                    is_mermaid,
                });
            }
            ev => {
                consume_inline_event(ev, &mut content, &mut style_stack);
                *pos += 1;
            }
        }
    }

    close_remaining_spans(&mut content, &mut style_stack);
    ListItem {
        checked,
        content,
        children,
    }
}

fn parse_table(
    events: &[Event<'_>],
    pos: &mut usize,
) -> (Vec<StyledSpanText>, Vec<Vec<StyledSpanText>>) {
    let mut headers = Vec::new();
    let mut rows = Vec::new();
    let mut in_head = false;
    let mut current_row = Vec::new();

    while *pos < events.len() {
        match &events[*pos] {
            Event::End(TagEnd::Table) => {
                *pos += 1;
                break;
            }
            Event::Start(Tag::TableHead) => {
                in_head = true;
                current_row.clear();
                *pos += 1;
            }
            Event::End(TagEnd::TableHead) => {
                in_head = false;
                headers = std::mem::take(&mut current_row);
                *pos += 1;
            }
            Event::Start(Tag::TableRow) => {
                current_row.clear();
                *pos += 1;
            }
            Event::End(TagEnd::TableRow) => {
                let row = std::mem::take(&mut current_row);
                if in_head {
                    headers = row;
                } else {
                    rows.push(row);
                }
                *pos += 1;
            }
            Event::Start(Tag::TableCell) => {
                *pos += 1;
                let cell = parse_inline(events, pos, &TagEnd::TableCell);
                current_row.push(cell);
            }
            _ => {
                *pos += 1;
            }
        }
    }

    (headers, rows)
}

fn parse_inline(events: &[Event<'_>], pos: &mut usize, end_tag: &TagEnd) -> StyledSpanText {
    let mut out = StyledSpanText::default();
    let mut style_stack: Vec<(usize, SpanKind)> = Vec::new();

    while *pos < events.len() {
        if let Event::End(tag) = &events[*pos] {
            if std::mem::discriminant(tag) == std::mem::discriminant(end_tag) {
                *pos += 1;
                break;
            }
        }
        consume_inline_event(&events[*pos], &mut out, &mut style_stack);
        *pos += 1;
    }

    close_remaining_spans(&mut out, &mut style_stack);
    out
}

fn consume_inline_event(
    event: &Event<'_>,
    out: &mut StyledSpanText,
    style_stack: &mut Vec<(usize, SpanKind)>,
) {
    match event {
        Event::Text(t) => out.text.push_str(t),
        Event::Code(c) => {
            let start = out.text.len();
            out.text.push_str(c);
            let end = out.text.len();
            if start < end {
                out.spans.push(InlineSpan {
                    range: start..end,
                    kind: SpanKind::Code,
                });
            }
        }
        Event::SoftBreak => out.text.push(' '),
        Event::HardBreak => out.text.push('\n'),
        Event::Start(Tag::Strong) => style_stack.push((out.text.len(), SpanKind::Bold)),
        Event::End(TagEnd::Strong) => pop_span(out, style_stack, |k| matches!(k, SpanKind::Bold)),
        Event::Start(Tag::Emphasis) => style_stack.push((out.text.len(), SpanKind::Italic)),
        Event::End(TagEnd::Emphasis) => {
            pop_span(out, style_stack, |k| matches!(k, SpanKind::Italic))
        }
        Event::Start(Tag::Strikethrough) => {
            style_stack.push((out.text.len(), SpanKind::Strikethrough))
        }
        Event::End(TagEnd::Strikethrough) => {
            pop_span(out, style_stack, |k| matches!(k, SpanKind::Strikethrough))
        }
        Event::Start(Tag::Link { .. }) => style_stack.push((out.text.len(), SpanKind::Link)),
        Event::End(TagEnd::Link) => pop_span(out, style_stack, |k| matches!(k, SpanKind::Link)),
        Event::TaskListMarker(checked) => {
            out.text.push_str(if *checked { "[x] " } else { "[ ] " });
        }
        _ => {}
    }
}

fn pop_span(
    out: &mut StyledSpanText,
    style_stack: &mut Vec<(usize, SpanKind)>,
    pred: impl Fn(&SpanKind) -> bool,
) {
    if let Some(idx) = style_stack.iter().rposition(|(_, k)| pred(k)) {
        let (start, kind) = style_stack.remove(idx);
        let end = out.text.len();
        if start < end {
            out.spans.push(InlineSpan {
                range: start..end,
                kind,
            });
        }
    }
}

fn close_remaining_spans(out: &mut StyledSpanText, style_stack: &mut Vec<(usize, SpanKind)>) {
    let end = out.text.len();
    for (start, kind) in style_stack.drain(..) {
        if start < end {
            out.spans.push(InlineSpan {
                range: start..end,
                kind,
            });
        }
    }
}

fn heading_level_num(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toc_charts_and_nesting() {
        let md = "# A\n\n```mermaid\nflowchart LR\n a-->b\n```\n\n- x\n\n  ```mermaid\n  pie\n   \"a\" : 1\n  ```\n\n## B\n\n```mermaid\ngantt\n```\n";
        let d = parse(md);
        assert_eq!(d.charts.len(), 2);
        assert_eq!(d.toc.len(), 2);
        assert!(matches!(d.blocks[d.toc[1].block_index], Block::Heading { level: 2, .. }));
        assert!(matches!(d.blocks.last(), Some(Block::CodeBlock { is_mermaid: true, .. })));
    }
}
