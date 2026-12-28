//! Full GitHub-Flavored Markdown renderer for release notes and changelogs.
//!
//! Splits parsing/Pango-markup generation ([`parse_gfm_blocks`]) from widget
//! construction ([`render_gfm`]) so all GFM constructs can be unit-tested
//! without a live GTK display.

use gtk4::gio;
use gtk4::pango;
use gtk4::prelude::*;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// A single top-level or nested block produced from GitHub-Flavored Markdown.
#[derive(Debug, Clone, PartialEq)]
pub enum GfmBlock {
    Heading {
        level: u8,
        markup: String,
    },
    Paragraph {
        markup: String,
    },
    CodeBlock {
        lang: Option<String>,
        code: String,
    },
    List {
        ordered: Option<u64>,
        items: Vec<GfmListItem>,
    },
    BlockQuote {
        blocks: Vec<GfmBlock>,
    },
    Table {
        alignments: Vec<Alignment>,
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

/// One item in a bulleted, ordered, or task list.
#[derive(Debug, Clone, PartialEq)]
pub struct GfmListItem {
    pub checked: Option<bool>,
    pub blocks: Vec<GfmBlock>,
}

/// Parses full GFM (headings, formatting, links, lists, tasklists, tables,
/// strikethrough, code blocks, blockquotes, horizontal rules) into blocks
/// whose inline text is escaped Pango markup.
#[must_use]
pub fn parse_gfm_blocks(markdown: &str) -> Vec<GfmBlock> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let parser = Parser::new_ext(markdown, options);

    let mut builder = BlockBuilder::new();
    for event in parser {
        builder.push(event);
    }
    builder.finish()
}

/// Renders GitHub-Flavored Markdown into a vertical GTK4 widget tree.
#[must_use]
pub fn render_gfm(markdown: &str) -> gtk4::Box {
    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    if markdown.trim().is_empty() {
        let empty = gtk4::Label::new(Some("No release notes provided."));
        empty.set_xalign(0.0);
        empty.add_css_class("dim-label");
        empty.add_css_class("italic");
        root.append(&empty);
        return root;
    }

    let blocks = parse_gfm_blocks(markdown);
    if blocks.is_empty() {
        let empty = gtk4::Label::new(Some("No release notes provided."));
        empty.set_xalign(0.0);
        empty.add_css_class("dim-label");
        root.append(&empty);
        return root;
    }

    append_blocks(&root, &blocks);
    root
}

fn append_blocks(container: &gtk4::Box, blocks: &[GfmBlock]) {
    for block in blocks {
        match block {
            GfmBlock::Heading { level, markup } => {
                let label = markup_label(markup);
                label.set_selectable(true);
                let css = match level {
                    1 => "title-1",
                    2 => "title-2",
                    3 => "title-3",
                    _ => "title-4",
                };
                label.add_css_class(css);
                if *level >= 5 {
                    label.set_markup(&format!("<span size=\"small\"><b>{markup}</b></span>"));
                }
                container.append(&label);
            }
            GfmBlock::Paragraph { markup } => {
                let label = markup_label(markup);
                label.set_selectable(true);
                container.append(&label);
            }
            GfmBlock::CodeBlock { lang, code } => {
                let frame = gtk4::Frame::new(None);
                frame.add_css_class("kk-surface");

                let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                inner.set_margin_top(8);
                inner.set_margin_bottom(8);
                inner.set_margin_start(10);
                inner.set_margin_end(10);

                if let Some(lang) = lang.as_deref().filter(|l| !l.trim().is_empty()) {
                    let badge = gtk4::Label::new(Some(lang.trim()));
                    badge.set_xalign(0.0);
                    badge.add_css_class("dim-label");
                    badge.add_css_class("caption");
                    inner.append(&badge);
                }

                let code_label = gtk4::Label::new(Some(code.trim_end_matches('\n')));
                code_label.set_xalign(0.0);
                code_label.set_selectable(true);
                code_label.add_css_class("monospace");
                inner.append(&code_label);

                let scroller = gtk4::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk4::PolicyType::Automatic)
                    .vscrollbar_policy(gtk4::PolicyType::Never)
                    .propagate_natural_height(true)
                    .child(&inner)
                    .build();
                frame.set_child(Some(&scroller));
                container.append(&frame);
            }
            GfmBlock::List { ordered, items } => {
                let list_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                list_box.set_margin_start(6);
                for (idx, item) in items.iter().enumerate() {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    let marker_text = match (item.checked, ordered) {
                        (Some(true), _) => "☑".to_owned(),
                        (Some(false), _) => "☐".to_owned(),
                        (None, Some(start)) => format!("{}.", start + idx as u64),
                        (None, None) => "•".to_owned(),
                    };
                    let marker = gtk4::Label::new(Some(&marker_text));
                    marker.set_xalign(1.0);
                    marker.set_valign(gtk4::Align::Start);
                    marker.add_css_class("dim-label");
                    if ordered.is_some() && item.checked.is_none() {
                        marker.set_width_chars(3);
                    }
                    row.append(&marker);

                    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                    body.set_hexpand(true);
                    append_blocks(&body, &item.blocks);
                    row.append(&body);

                    list_box.append(&row);
                }
                container.append(&list_box);
            }
            GfmBlock::BlockQuote { blocks: inner } => {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                let bar = gtk4::Separator::new(gtk4::Orientation::Vertical);
                bar.set_size_request(3, -1);
                bar.add_css_class("accent");
                row.append(&bar);

                let content = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                content.set_hexpand(true);
                content.add_css_class("dim-label");
                append_blocks(&content, inner);
                row.append(&content);

                container.append(&row);
            }
            GfmBlock::Table {
                alignments,
                headers,
                rows,
            } => {
                let grid = gtk4::Grid::new();
                grid.set_column_spacing(14);
                grid.set_row_spacing(6);

                let col_align = |col: usize| -> f32 {
                    match alignments.get(col).copied().unwrap_or(Alignment::None) {
                        Alignment::Center => 0.5,
                        Alignment::Right => 1.0,
                        Alignment::Left | Alignment::None => 0.0,
                    }
                };

                let mut col_count = headers.len();
                for (col, cell) in headers.iter().enumerate() {
                    let lbl = markup_label(&format!("<b>{cell}</b>"));
                    lbl.set_xalign(col_align(col));
                    lbl.set_wrap(false);
                    grid.attach(&lbl, col as i32, 0, 1, 1);
                }

                for row in rows {
                    col_count = col_count.max(row.len());
                }
                let sep = gtk4::Separator::new(gtk4::Orientation::Horizontal);
                grid.attach(&sep, 0, 1, col_count.max(1) as i32, 1);

                for (r_idx, row) in rows.iter().enumerate() {
                    let grid_row = (r_idx + 2) as i32;
                    for (col, cell) in row.iter().enumerate() {
                        let lbl = markup_label(cell);
                        lbl.set_xalign(col_align(col));
                        lbl.set_wrap(false);
                        lbl.set_selectable(true);
                        grid.attach(&lbl, col as i32, grid_row, 1, 1);
                    }
                }

                let scroller = gtk4::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk4::PolicyType::Automatic)
                    .vscrollbar_policy(gtk4::PolicyType::Never)
                    .propagate_natural_height(true)
                    .child(&grid)
                    .build();
                container.append(&scroller);
            }
            GfmBlock::Rule => {
                container.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
            }
        }
    }
}

#[allow(dead_code)]
fn markup_label(markup: &str) -> gtk4::Label {
    let label = gtk4::Label::new(None);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label.set_use_markup(true);
    label.set_markup(markup);
    label.connect_activate_link(|_, uri| {
        if is_safe_link_uri(uri) {
            if let Err(err) =
                gio::AppInfo::launch_default_for_uri(uri, None::<&gio::AppLaunchContext>)
            {
                tracing::warn!("failed to open markdown link {uri}: {err}");
            }
            gtk4::glib::Propagation::Stop
        } else {
            gtk4::glib::Propagation::Stop
        }
    });
    label
}

/// Only allows http(s) and mailto links to be clickable.
fn is_safe_link_uri(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

/// Escapes plain text for Pango/XML markup.
fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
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

enum Container {
    Root(Vec<GfmBlock>),
    BlockQuote(Vec<GfmBlock>),
    List {
        ordered: Option<u64>,
        items: Vec<GfmListItem>,
    },
    ListItem {
        checked: Option<bool>,
        blocks: Vec<GfmBlock>,
    },
    Table {
        alignments: Vec<Alignment>,
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    TableHead(Vec<String>),
    TableRow(Vec<String>),
}

impl Container {
    fn push_block(&mut self, block: GfmBlock) {
        match self {
            Self::Root(v) | Self::BlockQuote(v) | Self::ListItem { blocks: v, .. } => v.push(block),
            _ => {}
        }
    }
}

enum TextTarget {
    Heading,
    Paragraph,
    TableCell,
}

struct BlockBuilder {
    stack: Vec<Container>,
    inline_buf: String,
    inline_target: Option<TextTarget>,
    code_lang: Option<String>,
    code_buf: Option<String>,
    link_stack: Vec<bool>,
}

impl BlockBuilder {
    fn new() -> Self {
        Self {
            stack: vec![Container::Root(Vec::new())],
            inline_buf: String::new(),
            inline_target: None,
            code_lang: None,
            code_buf: None,
            link_stack: Vec::new(),
        }
    }

    fn flush_implicit_paragraph(&mut self) {
        if let Some(TextTarget::Paragraph) = self.inline_target {
            let markup = std::mem::take(&mut self.inline_buf);
            self.inline_target = None;
            if !markup.trim().is_empty() {
                self.push_block(GfmBlock::Paragraph { markup });
            }
        }
    }

    fn push_block(&mut self, block: GfmBlock) {
        if let Some(top) = self.stack.last_mut() {
            top.push_block(block);
        }
    }

    fn push(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start_tag(tag),
            Event::End(tag) => self.end_tag(tag),
            Event::Text(text) => {
                if let Some(buf) = self.code_buf.as_mut() {
                    buf.push_str(&text);
                } else {
                    self.inline_buf.push_str(&escape_xml(&text));
                }
            }
            Event::Code(code) => {
                if let Some(buf) = self.code_buf.as_mut() {
                    buf.push_str(&code);
                } else {
                    self.inline_buf.push_str("<tt>");
                    self.inline_buf.push_str(&escape_xml(&code));
                    self.inline_buf.push_str("</tt>");
                }
            }
            Event::SoftBreak => {
                if let Some(buf) = self.code_buf.as_mut() {
                    buf.push('\n');
                } else {
                    self.inline_buf.push(' ');
                }
            }
            Event::HardBreak => {
                self.inline_buf.push('\n');
            }
            Event::Rule => {
                self.flush_implicit_paragraph();
                self.push_block(GfmBlock::Rule);
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                if let Some(buf) = self.code_buf.as_mut() {
                    buf.push_str(&html);
                } else {
                    self.inline_buf.push_str(&escape_xml(&html));
                }
            }
            Event::TaskListMarker(checked) => {
                if let Some(Container::ListItem { checked: slot, .. }) = self.stack.last_mut() {
                    *slot = Some(checked);
                }
            }
            Event::FootnoteReference(label) => {
                self.inline_buf.push('[');
                self.inline_buf.push_str(&escape_xml(&label));
                self.inline_buf.push(']');
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => {
                self.inline_buf.push_str("<tt>");
                self.inline_buf.push_str(&escape_xml(&math));
                self.inline_buf.push_str("</tt>");
            }
        }
    }

    fn start_tag(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { .. } => {
                self.inline_buf.clear();
                self.inline_target = Some(TextTarget::Heading);
            }
            Tag::Paragraph => {
                self.inline_buf.clear();
                self.inline_target = Some(TextTarget::Paragraph);
            }
            Tag::CodeBlock(kind) => {
                self.flush_implicit_paragraph();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let first = info.split_whitespace().next().unwrap_or("");
                        (!first.is_empty()).then(|| first.to_owned())
                    }
                    CodeBlockKind::Indented => None,
                };
                self.code_lang = lang;
                self.code_buf = Some(String::new());
            }
            Tag::BlockQuote(_) => {
                self.flush_implicit_paragraph();
                self.stack.push(Container::BlockQuote(Vec::new()));
            }
            Tag::List(ordered) => {
                // Tight lists may contain inline text followed immediately by a nested list.
                self.flush_implicit_paragraph();
                self.stack.push(Container::List {
                    ordered,
                    items: Vec::new(),
                });
            }
            Tag::Item => {
                self.inline_buf.clear();
                self.inline_target = Some(TextTarget::Paragraph);
                self.stack.push(Container::ListItem {
                    checked: None,
                    blocks: Vec::new(),
                });
            }
            Tag::Table(alignments) => {
                self.flush_implicit_paragraph();
                self.stack.push(Container::Table {
                    alignments,
                    headers: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Tag::TableHead => {
                self.stack.push(Container::TableHead(Vec::new()));
            }
            Tag::TableRow => {
                self.stack.push(Container::TableRow(Vec::new()));
            }
            Tag::TableCell => {
                self.inline_buf.clear();
                self.inline_target = Some(TextTarget::TableCell);
            }
            Tag::Strong => self.inline_buf.push_str("<b>"),
            Tag::Emphasis => self.inline_buf.push_str("<i>"),
            Tag::Strikethrough => self.inline_buf.push_str("<s>"),
            Tag::Link { dest_url, .. } => {
                if is_safe_link_uri(&dest_url) {
                    self.inline_buf.push_str("<a href=\"");
                    self.inline_buf.push_str(&escape_xml(&dest_url));
                    self.inline_buf.push_str("\">");
                    self.link_stack.push(true);
                } else {
                    self.link_stack.push(false);
                }
            }
            Tag::Image { .. }
            | Tag::FootnoteDefinition(_)
            | Tag::MetadataBlock(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::HtmlBlock => {}
        }
    }

    fn end_tag(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(level) => {
                let markup = std::mem::take(&mut self.inline_buf);
                self.inline_target = None;
                self.push_block(GfmBlock::Heading {
                    level: heading_level_num(level),
                    markup,
                });
            }
            TagEnd::Paragraph => {
                let markup = std::mem::take(&mut self.inline_buf);
                self.inline_target = None;
                self.push_block(GfmBlock::Paragraph { markup });
            }
            TagEnd::CodeBlock => {
                let code = self.code_buf.take().unwrap_or_default();
                let lang = self.code_lang.take();
                self.push_block(GfmBlock::CodeBlock { lang, code });
            }
            TagEnd::BlockQuote(_) => {
                if let Some(Container::BlockQuote(blocks)) = self.stack.pop() {
                    self.push_block(GfmBlock::BlockQuote { blocks });
                }
            }
            TagEnd::List(_) => {
                if let Some(Container::List { ordered, items }) = self.stack.pop() {
                    self.push_block(GfmBlock::List { ordered, items });
                }
            }
            TagEnd::Item => {
                self.flush_implicit_paragraph();
                if let Some(Container::ListItem { checked, blocks }) = self.stack.pop()
                    && let Some(Container::List { items, .. }) = self.stack.last_mut()
                {
                    items.push(GfmListItem { checked, blocks });
                }
            }
            TagEnd::Table => {
                if let Some(Container::Table {
                    alignments,
                    headers,
                    rows,
                }) = self.stack.pop()
                {
                    self.push_block(GfmBlock::Table {
                        alignments,
                        headers,
                        rows,
                    });
                }
            }
            TagEnd::TableHead => {
                if let Some(Container::TableHead(cells)) = self.stack.pop()
                    && let Some(Container::Table { headers, .. }) = self.stack.last_mut()
                {
                    *headers = cells;
                }
            }
            TagEnd::TableRow => {
                if let Some(Container::TableRow(cells)) = self.stack.pop()
                    && let Some(Container::Table { rows, .. }) = self.stack.last_mut()
                {
                    rows.push(cells);
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.inline_buf);
                self.inline_target = None;
                if let Some(Container::TableHead(cells) | Container::TableRow(cells)) =
                    self.stack.last_mut()
                {
                    cells.push(cell);
                }
            }
            TagEnd::Strong => self.inline_buf.push_str("</b>"),
            TagEnd::Emphasis => self.inline_buf.push_str("</i>"),
            TagEnd::Strikethrough => self.inline_buf.push_str("</s>"),
            TagEnd::Link => {
                if self.link_stack.pop().unwrap_or(false) {
                    self.inline_buf.push_str("</a>");
                }
            }
            TagEnd::Image
            | TagEnd::FootnoteDefinition
            | TagEnd::MetadataBlock(_)
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::HtmlBlock => {}
        }
    }

    fn finish(mut self) -> Vec<GfmBlock> {
        self.flush_implicit_paragraph();
        match self.stack.pop() {
            Some(Container::Root(blocks)) => blocks,
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_h1_to_h6() {
        let md = "# H1\n## H2\n### H3\n#### H4\n##### H5\n###### H6";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(blocks.len(), 6);
        for level in 1u8..=6 {
            assert_eq!(
                blocks[(level - 1) as usize],
                GfmBlock::Heading {
                    level,
                    markup: format!("H{level}"),
                }
            );
        }
    }

    #[test]
    fn parses_inline_formatting_and_escaping() {
        let md = "**bold** *italic* ~~gone~~ `a < b & c`";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(
            blocks,
            vec![GfmBlock::Paragraph {
                markup: "<b>bold</b> <i>italic</i> <s>gone</s> <tt>a &lt; b &amp; c</tt>".into(),
            }]
        );
    }

    #[test]
    fn filters_unsafe_link_schemes_and_escapes_safe_urls() {
        let md = "[ok](https://example.com?a=1&b=2) [bad](javascript:alert(1)) [mail](mailto:hi@example.com)";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(
            blocks,
            vec![GfmBlock::Paragraph {
                markup: "<a href=\"https://example.com?a=1&amp;b=2\">ok</a> bad <a href=\"mailto:hi@example.com\">mail</a>".into(),
            }]
        );
    }

    #[test]
    fn parses_fenced_code_block() {
        let md = "```rust\nfn main() {}\n```";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(
            blocks,
            vec![GfmBlock::CodeBlock {
                lang: Some("rust".into()),
                code: "fn main() {}\n".into(),
            }]
        );
    }

    #[test]
    fn parses_nested_lists_and_tasklists() {
        let md = "- [x] done\n- [ ] todo\n  1. first\n  2. second";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(blocks.len(), 1);
        let GfmBlock::List { ordered, items } = &blocks[0] else {
            panic!("expected list, got {blocks:?}");
        };
        assert_eq!(*ordered, None);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].checked, Some(true));
        assert_eq!(items[1].checked, Some(false));
        assert_eq!(items[1].blocks.len(), 2);
        let GfmBlock::List {
            ordered: inner_ord,
            items: inner_items,
        } = &items[1].blocks[1]
        else {
            panic!("expected nested list, got {:?}", items[1].blocks);
        };
        assert_eq!(*inner_ord, Some(1));
        assert_eq!(inner_items.len(), 2);
    }

    #[test]
    fn parses_gfm_table_with_alignments() {
        let md = "| Left | Center | Right |\n| :--- | :---: | ---: |\n| a | **b** | `c` |";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(
            blocks,
            vec![GfmBlock::Table {
                alignments: vec![Alignment::Left, Alignment::Center, Alignment::Right],
                headers: vec!["Left".into(), "Center".into(), "Right".into()],
                rows: vec![vec!["a".into(), "<b>b</b>".into(), "<tt>c</tt>".into()]],
            }]
        );
    }

    #[test]
    fn parses_blockquote_and_rule() {
        let md = "> quoted **text**\n\n---";
        let blocks = parse_gfm_blocks(md);
        assert_eq!(
            blocks,
            vec![
                GfmBlock::BlockQuote {
                    blocks: vec![GfmBlock::Paragraph {
                        markup: "quoted <b>text</b>".into(),
                    }],
                },
                GfmBlock::Rule,
            ]
        );
    }

    #[test]
    fn empty_markdown_returns_no_blocks() {
        assert!(parse_gfm_blocks("").is_empty());
        assert!(parse_gfm_blocks("   \n\t  ").is_empty());
    }
}
