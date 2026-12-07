//! Markdown, language-aware syntax highlighting (`syntect`), GFM tables, and real diff rendering.

use crate::theme::RatatuiTheme;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use similar::{ChangeTag, TextDiff};
use std::sync::LazyLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Style as SynStyle, Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use unicode_width::UnicodeWidthStr;

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

fn choose_syntect_theme(theme: &RatatuiTheme) -> &'static Theme {
    let name = match theme.bg {
        Color::Rgb(r, g, b) if (r as u16 + g as u16 + b as u16) > 450 => "InspiredGitHub",
        _ => "base16-ocean.dark",
    };
    THEME_SET
        .themes
        .get(name)
        .or_else(|| THEME_SET.themes.values().next())
        .expect("default syntect themes")
}

fn syntect_to_ratatui_fg(syn: SynStyle, theme: &RatatuiTheme) -> Color {
    if theme.no_color {
        return Color::Reset;
    }
    let c = syn.foreground;
    Color::Rgb(c.r, c.g, c.b)
}

pub fn render_diff_lines(diff_text: &str, theme: &RatatuiTheme, bg: Color) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for raw in diff_text.lines() {
        let style = if raw.starts_with("+++") || raw.starts_with("---") {
            Style::default()
                .bg(bg)
                .fg(theme.muted)
                .add_modifier(Modifier::BOLD)
        } else if raw.starts_with("@@") {
            Style::default().bg(bg).fg(theme.accent)
        } else if raw.starts_with('+') {
            Style::default().bg(bg).fg(theme.success)
        } else if raw.starts_with('-') {
            Style::default().bg(bg).fg(theme.error)
        } else {
            Style::default().bg(bg).fg(theme.muted)
        };
        lines.push(Line::from(Span::styled(raw.to_string(), style)));
    }
    lines
}

pub fn render_unified_diff_from_pair(
    path: &str,
    before: &str,
    after: &str,
    theme: &RatatuiTheme,
    bg: Color,
) -> (usize, usize, Vec<Line<'static>>) {
    let diff = TextDiff::from_lines(before, after);
    let mut ins = 0usize;
    let mut del = 0usize;
    for ch in diff.iter_all_changes() {
        match ch.tag() {
            ChangeTag::Insert => ins += 1,
            ChangeTag::Delete => del += 1,
            ChangeTag::Equal => {}
        }
    }
    let unified = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string();
    (ins, del, render_diff_lines(&unified, theme, bg))
}

fn highlight_code_block(
    lang: &str,
    code: &str,
    theme: &RatatuiTheme,
    surface_bg: Color,
) -> Vec<Line<'static>> {
    if matches!(lang.to_ascii_lowercase().as_str(), "diff" | "patch") {
        let mut out = vec![Line::from(Span::styled(
            format!("  ── {lang} ──"),
            Style::default().bg(surface_bg).fg(theme.accent),
        ))];
        for l in render_diff_lines(code, theme, surface_bg) {
            let mut spans = vec![Span::styled("  ", Style::default().bg(surface_bg))];
            spans.extend(l.spans);
            out.push(Line::from(spans));
        }
        return out;
    }

    let mut out = Vec::new();
    let header_label = if lang.trim().is_empty() {
        "  ── code ──".to_string()
    } else {
        format!("  ── {} ──", lang.trim())
    };
    out.push(Line::from(Span::styled(
        header_label,
        Style::default().bg(surface_bg).fg(theme.muted),
    )));

    let syn_opt = (!lang.trim().is_empty())
        .then(|| {
            SYNTAX_SET
                .find_syntax_by_token(lang.trim())
                .or_else(|| SYNTAX_SET.find_syntax_by_extension(lang.trim()))
        })
        .flatten();

    if !theme.no_color
        && let Some(syntax) = syn_opt
    {
        let mut hl = HighlightLines::new(syntax, choose_syntect_theme(theme));
        for line in syntect::util::LinesWithEndings::from(code) {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if let Ok(ranges) = hl.highlight_line(line, &SYNTAX_SET) {
                let mut spans = vec![Span::styled(
                    "  ",
                    Style::default().bg(surface_bg).fg(theme.fg),
                )];
                let mut acc_len = 0usize;
                for (syn_style, piece) in ranges {
                    let clean = piece.trim_end_matches(['\r', '\n']);
                    if clean.is_empty() {
                        continue;
                    }
                    acc_len += clean.len();
                    spans.push(Span::styled(
                        clean.to_string(),
                        Style::default()
                            .bg(surface_bg)
                            .fg(syntect_to_ratatui_fg(syn_style, theme)),
                    ));
                }
                if acc_len == 0 && !trimmed.is_empty() {
                    spans.push(Span::styled(
                        trimmed.to_string(),
                        Style::default().bg(surface_bg).fg(theme.fg),
                    ));
                }
                out.push(Line::from(spans));
                continue;
            }
            out.push(Line::from(Span::styled(
                format!("  {trimmed}"),
                Style::default().bg(surface_bg).fg(theme.fg),
            )));
        }
        return out;
    }

    for raw in code.lines() {
        out.push(Line::from(Span::styled(
            format!("  {raw}"),
            Style::default().bg(surface_bg).fg(theme.fg),
        )));
    }
    if code.is_empty() {
        out.push(Line::from(Span::styled(
            "  ",
            Style::default().bg(surface_bg).fg(theme.fg),
        )));
    }
    out
}

#[derive(Default)]
struct TableAcc {
    alignments: Vec<Alignment>,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    current_row: Vec<String>,
    current_cell: String,
    in_head: bool,
    in_cell: bool,
}

impl TableAcc {
    fn render(&self, theme: &RatatuiTheme, max_width: usize) -> Vec<Line<'static>> {
        let cols = self
            .header
            .len()
            .max(self.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        if cols == 0 {
            return Vec::new();
        }
        let mut widths = vec![1usize; cols];
        for (i, h) in self.header.iter().enumerate() {
            widths[i] = widths[i].max(h.width());
        }
        for row in &self.rows {
            for (i, c) in row.iter().enumerate() {
                if i < cols {
                    widths[i] = widths[i].max(c.width());
                }
            }
        }
        let budget = max_width.saturating_sub(cols * 3 + 1).max(cols * 4);
        let total: usize = widths.iter().sum();
        if total > budget {
            for w in &mut widths {
                *w = ((*w * budget) / total.max(1)).max(4);
            }
        }

        let border_style = Style::default().bg(theme.bg).fg(theme.border);
        let head_style = Style::default()
            .bg(theme.surface)
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD);
        let cell_style = Style::default().bg(theme.bg).fg(theme.fg);

        let format_row = |cells: &[String], style: Style| -> Line<'static> {
            let mut spans = vec![Span::styled("│", border_style)];
            for (i, &w) in widths.iter().enumerate().take(cols) {
                let raw = cells.get(i).map(|s| s.as_str()).unwrap_or("");
                let padded = pad_or_truncate(
                    raw,
                    w,
                    self.alignments.get(i).copied().unwrap_or(Alignment::None),
                );
                spans.push(Span::styled(format!(" {padded} "), style));
                spans.push(Span::styled("│", border_style));
            }
            Line::from(spans)
        };

        let mut lines = Vec::new();
        if !self.header.is_empty() {
            lines.push(format_row(&self.header, head_style));
            let mut sep = String::from("├");
            for (i, w) in widths.iter().enumerate() {
                sep.push_str(&"─".repeat(w + 2));
                sep.push(if i + 1 == cols { '┤' } else { '┼' });
            }
            lines.push(Line::from(Span::styled(sep, border_style)));
        }
        for row in &self.rows {
            lines.push(format_row(row, cell_style));
        }
        lines
    }
}

fn pad_or_truncate(s: &str, width: usize, align: Alignment) -> String {
    let w = s.width();
    if w > width {
        let mut out = String::new();
        let mut acc = 0usize;
        for ch in s.chars() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if acc + cw + 1 > width {
                break;
            }
            out.push(ch);
            acc += cw;
        }
        out.push('…');
        let pad = width.saturating_sub(out.width());
        out.push_str(&" ".repeat(pad));
        return out;
    }
    let pad = width - w;
    match align {
        Alignment::Right => format!("{}{s}", " ".repeat(pad)),
        Alignment::Center => {
            let left = pad / 2;
            let right = pad - left;
            format!("{}{s}{}", " ".repeat(left), " ".repeat(right))
        }
        _ => format!("{s}{}", " ".repeat(pad)),
    }
}

#[derive(Clone)]
enum ListKind {
    Unordered,
    Ordered(u64),
}

pub fn render_markdown_lines(
    input: &str,
    theme: &RatatuiTheme,
    max_width: usize,
) -> Vec<Line<'static>> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let parser = Parser::new_ext(input, opts);

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut cur_spans: Vec<Span<'static>> = Vec::new();
    let mut style_stack: Vec<Style> = vec![Style::default().bg(theme.bg).fg(theme.fg)];
    let mut list_stack: Vec<ListKind> = Vec::new();
    let mut blockquote_depth: usize = 0;
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut link_dest: Option<String> = None;
    let mut table: Option<TableAcc> = None;

    let current_style = |stack: &[Style]| -> Style {
        stack
            .last()
            .copied()
            .unwrap_or_else(|| Style::default().bg(theme.bg).fg(theme.fg))
    };

    let flush_line = |out: &mut Vec<Line<'static>>,
                      cur_spans: &mut Vec<Span<'static>>,
                      bq: usize,
                      theme: &RatatuiTheme| {
        if cur_spans.is_empty() && bq == 0 {
            return;
        }
        let mut prefix = Vec::new();
        for _ in 0..bq {
            prefix.push(Span::styled(
                "│ ",
                Style::default().bg(theme.bg).fg(theme.border),
            ));
        }
        prefix.append(cur_spans);
        out.push(Line::from(prefix));
    };

    let push_blank_if_needed = |out: &mut Vec<Line<'static>>| {
        if out.last().is_some_and(|l| !l.spans.is_empty()) {
            out.push(Line::from(""));
        }
    };

    for ev in parser {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    push_blank_if_needed(&mut out);
                    let fg = match level {
                        pulldown_cmark::HeadingLevel::H1 | pulldown_cmark::HeadingLevel::H2 => {
                            theme.accent
                        }
                        _ => theme.fg,
                    };
                    style_stack.push(
                        Style::default()
                            .bg(theme.bg)
                            .fg(fg)
                            .add_modifier(Modifier::BOLD),
                    );
                }
                Tag::Paragraph => {
                    if table.is_none() && list_stack.is_empty() && !out.is_empty() {
                        push_blank_if_needed(&mut out);
                    }
                }
                Tag::BlockQuote(_) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    blockquote_depth += 1;
                    style_stack.push(
                        Style::default()
                            .bg(theme.bg)
                            .fg(theme.muted)
                            .add_modifier(Modifier::ITALIC),
                    );
                }
                Tag::CodeBlock(kind) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    in_code_block = true;
                    code_buf.clear();
                    code_lang = match kind {
                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                }
                Tag::List(start) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    list_stack.push(match start {
                        Some(n) => ListKind::Ordered(n),
                        None => ListKind::Unordered,
                    });
                }
                Tag::Item => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                    let marker = match list_stack.last_mut() {
                        Some(ListKind::Ordered(n)) => {
                            let s = format!("{indent}{n}. ");
                            *n += 1;
                            s
                        }
                        _ => format!("{indent}• "),
                    };
                    cur_spans.push(Span::styled(
                        marker,
                        Style::default().bg(theme.bg).fg(theme.accent),
                    ));
                }
                Tag::Emphasis => {
                    let s = current_style(&style_stack).add_modifier(Modifier::ITALIC);
                    style_stack.push(s);
                }
                Tag::Strong => {
                    let s = current_style(&style_stack).add_modifier(Modifier::BOLD);
                    style_stack.push(s);
                }
                Tag::Strikethrough => {
                    let s = current_style(&style_stack).add_modifier(Modifier::CROSSED_OUT);
                    style_stack.push(s);
                }
                Tag::Link { dest_url, .. } => {
                    link_dest = Some(dest_url.to_string());
                    let s = Style::default()
                        .bg(theme.bg)
                        .fg(theme.accent)
                        .add_modifier(Modifier::UNDERLINED);
                    style_stack.push(s);
                }
                Tag::Table(aligns) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    push_blank_if_needed(&mut out);
                    table = Some(TableAcc {
                        alignments: aligns,
                        ..Default::default()
                    });
                }
                Tag::TableHead => {
                    if let Some(t) = &mut table {
                        t.in_head = true;
                        t.current_row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(t) = &mut table {
                        t.in_head = false;
                        t.current_row.clear();
                    }
                }
                Tag::TableCell => {
                    if let Some(t) = &mut table {
                        t.in_cell = true;
                        t.current_cell.clear();
                    }
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    style_stack.pop();
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                }
                TagEnd::Paragraph => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                }
                TagEnd::BlockQuote(_) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    blockquote_depth = blockquote_depth.saturating_sub(1);
                    style_stack.pop();
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    out.extend(highlight_code_block(
                        &code_lang,
                        &code_buf,
                        theme,
                        theme.surface,
                    ));
                    code_buf.clear();
                    code_lang.clear();
                }
                TagEnd::List(_) => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                    list_stack.pop();
                }
                TagEnd::Item => {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                    style_stack.pop();
                }
                TagEnd::Link => {
                    style_stack.pop();
                    if let Some(url) = link_dest.take()
                        && !url.is_empty()
                    {
                        let last_text = cur_spans
                            .last()
                            .map(|s| s.content.as_ref().trim())
                            .unwrap_or("");
                        if last_text != url.trim() {
                            cur_spans.push(Span::styled(format!(" ({url})"), theme.muted_style()));
                        }
                    }
                }
                TagEnd::TableCell => {
                    if let Some(t) = &mut table {
                        t.in_cell = false;
                        t.current_row.push(std::mem::take(&mut t.current_cell));
                    }
                }
                TagEnd::TableHead => {
                    if let Some(t) = &mut table {
                        t.header = std::mem::take(&mut t.current_row);
                        t.in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(t) = &mut table {
                        t.rows.push(std::mem::take(&mut t.current_row));
                    }
                }
                TagEnd::Table => {
                    if let Some(t) = table.take() {
                        out.extend(t.render(theme, max_width));
                    }
                }
                _ => {}
            },
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                } else if let Some(t) = &mut table
                    && t.in_cell
                {
                    t.current_cell.push_str(&text);
                } else {
                    cur_spans.push(Span::styled(text.to_string(), current_style(&style_stack)));
                }
            }
            Event::Code(code) => {
                if let Some(t) = &mut table
                    && t.in_cell
                {
                    t.current_cell.push_str(&code);
                } else {
                    cur_spans.push(Span::styled(
                        code.to_string(),
                        Style::default().bg(theme.surface).fg(theme.accent),
                    ));
                }
            }
            Event::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else if let Some(t) = &mut table
                    && t.in_cell
                {
                    t.current_cell.push(' ');
                } else {
                    cur_spans.push(Span::styled(" ", current_style(&style_stack)));
                }
            }
            Event::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                }
            }
            Event::Rule => {
                flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
                let rule_w = max_width.clamp(8, 48);
                out.push(Line::from(Span::styled(
                    "─".repeat(rule_w),
                    Style::default().bg(theme.bg).fg(theme.border),
                )));
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                if in_code_block {
                    code_buf.push_str(&h);
                } else {
                    cur_spans.push(Span::styled(h.to_string(), current_style(&style_stack)));
                }
            }
            _ => {}
        }
    }

    if in_code_block && !code_buf.is_empty() {
        out.extend(highlight_code_block(
            &code_lang,
            &code_buf,
            theme,
            theme.surface,
        ));
    }
    flush_line(&mut out, &mut cur_spans, blockquote_depth, theme);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use soteria_core::theme::SoteriaPaletteId;

    #[test]
    fn renders_headings_code_tables_and_diffs() {
        let theme = RatatuiTheme::from_palette(SoteriaPaletteId::Lavender, false);
        let md = "# Title\n\n**bold** *italic* `code` [link](https://example.com)\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```";
        let lines = render_markdown_lines(md, &theme, 80);
        let joined: String = lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("Title"));
        assert!(joined.contains("bold italic code link (https://example.com)"));
        assert!(joined.contains("│ A │ B │"));
        assert!(joined.contains("fn main() {}"));

        let diff = render_diff_lines(
            "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new",
            &theme,
            theme.bg,
        );
        assert_eq!(diff[3].spans[0].style.fg, Some(theme.error));
        assert_eq!(diff[4].spans[0].style.fg, Some(theme.success));
    }
}
