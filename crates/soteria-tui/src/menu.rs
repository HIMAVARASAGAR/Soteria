//! Shared terminal menu geometry. Rows are measured in display cells and
//! return the same rectangles used for mouse input.
use crate::{
    RatatuiTheme,
    render::{centered_rect, truncate_chars},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub type Keys<'a> = &'a [(&'a str, &'a str)];

pub fn dim(t: &RatatuiTheme) -> Style {
    Style::default().fg(t.muted)
}
pub fn accent(t: &RatatuiTheme) -> Style {
    Style::default().fg(t.accent).add_modifier(Modifier::BOLD)
}

pub fn at(area: Rect, y: usize) -> Rect {
    if y >= area.height as usize {
        return Rect::default();
    }
    Rect::new(area.x, area.y + y as u16, area.width, 1)
}

pub fn fit(text: &str, width: usize) -> String {
    let mut s = truncate_chars(text, width);
    s.push_str(&" ".repeat(width.saturating_sub(s.width())));
    s
}

// Keep the editing point or filename visible when the left side overflows.
pub fn tail(s: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if s.width() <= width {
        return s.to_owned();
    }
    let mut n = 1;
    let mut start = s.len();
    for (index, part) in s.grapheme_indices(true).rev() {
        n += part.width();
        if n > width {
            break;
        }
        start = index;
    }
    format!("…{}", &s[start..])
}

pub fn window(total: usize, selected: usize, rows: u16) -> std::ops::Range<usize> {
    let slots = usize::from(rows);
    let start = selected
        .saturating_sub(slots / 2)
        .min(total.saturating_sub(slots));
    start..(start + slots).min(total)
}

pub fn scroll(index: usize, total: usize, down: bool) -> usize {
    if down {
        index.saturating_add(3).min(total.saturating_sub(1))
    } else {
        index.saturating_sub(3)
    }
}

pub fn position(selected: usize, total: usize) -> String {
    if total == 0 {
        "0 results".into()
    } else {
        format!("{} / {total}", selected.saturating_add(1).min(total))
    }
}

pub fn rule(frame: &mut Frame<'_>, area: Rect, t: &RatatuiTheme) {
    frame.render_widget(
        Line::from("─".repeat(area.width as usize)).style(Style::default().fg(t.border)),
        area,
    )
}

pub fn hints(frame: &mut Frame<'_>, area: Rect, keys: Keys<'_>, t: &RatatuiTheme) {
    let width = area.width as usize;
    let needed = |k: &(&str, &str)| k.0.width() + 1 + k.1.width();
    let gap = if keys.iter().map(needed).sum::<usize>() + keys.len() * 3 <= width {
        3
    } else {
        2
    };
    let mut spans = Vec::new();
    let mut remaining = width;
    // Keep the last shortcut (usually Esc) even in a narrow terminal.
    for (i, k) in keys.iter().enumerate() {
        let reserve = if i + 1 < keys.len() {
            needed(keys.last().unwrap()) + gap
        } else {
            0
        };
        let pad = if spans.is_empty() { 0 } else { gap };
        if needed(k) + pad + reserve > remaining {
            continue;
        }
        remaining -= needed(k) + pad;
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(k.0, accent(t)));
        spans.push(Span::styled(format!(" {}", k.1), dim(t)));
    }
    frame.render_widget(Line::from(spans), area);
}

/// A bounded surface with a titled border and an optional pinned shortcut bar.
pub fn panel(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    info: &str,
    size: (u16, u16),
    keys: Keys<'_>,
    t: &RatatuiTheme,
) -> Rect {
    let width = size.0.min(
        area.width
            .saturating_sub(if area.width >= 54 { 4 } else { 0 }),
    );
    let height = size.1.min(
        area.height
            .saturating_sub(if area.height >= 18 { 4 } else { 0 }),
    );
    let popup = centered_rect(width, height, area);
    let title = truncate_chars(title, width.saturating_sub(6) as usize);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(t.border))
        .style(t.surface_style())
        .padding(Padding::horizontal(u16::from(width >= 38)))
        .title(Span::styled(format!(" {title} "), accent(t)));
    if !info.is_empty() && title.width() + info.width() + 10 <= width as usize {
        block = block.title(Line::from(Span::styled(format!(" {info} "), dim(t))).right_aligned());
    }
    let mut body = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    if !keys.is_empty() && body.height >= 5 {
        body.height -= 2;
        let footer = Rect::new(body.x, body.bottom(), body.width, 2);
        rule(frame, at(footer, 0), t);
        hints(frame, at(footer, 1), keys, t);
    }
    body
}

pub fn search(
    frame: &mut Frame<'_>,
    area: Rect,
    value: &str,
    placeholder: &str,
    tag: &str,
    t: &RatatuiTheme,
) {
    let badge = if tag.width() + 24 <= area.width as usize && !tag.is_empty() {
        format!(" {tag} ")
    } else {
        String::new()
    };
    let available = (area.width as usize).saturating_sub(badge.width() + 4);
    let mut spans = vec![Span::styled(" / ", accent(t))];
    if value.is_empty() {
        spans.push(Span::styled("▏", accent(t)));
        spans.push(Span::styled(fit(placeholder, available), dim(t)));
    } else {
        let shown = tail(value, available);
        let pad = available.saturating_sub(shown.width());
        spans.push(Span::raw(shown));
        spans.push(Span::styled("▏", accent(t)));
        spans.push(Span::raw(" ".repeat(pad)));
    }
    spans.push(Span::styled(badge, dim(t)));
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(t.canvas_style()),
        area,
    );
}

pub fn entry(
    frame: &mut Frame<'_>,
    area: Rect,
    selected: bool,
    parts: Vec<Span<'_>>,
    t: &RatatuiTheme,
) {
    let mut spans = Vec::with_capacity(parts.len() + 1);
    spans.push(Span::styled(
        if selected { " › " } else { "   " },
        accent(t),
    ));
    spans.extend(parts);
    let style = if selected {
        t.selection_style()
    } else {
        t.surface_style()
    };
    frame.render_widget(Paragraph::new(Line::from(spans)).style(style), area);
}

pub fn document(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: Vec<Line<'_>>,
    scroll: usize,
    t: &RatatuiTheme,
    hits: &mut crate::HitRegions,
) {
    let paragraph = Paragraph::new(lines)
        .style(t.surface_style())
        .wrap(ratatui::widgets::Wrap { trim: false });
    let limit = paragraph
        .line_count(area.width.max(1))
        .saturating_sub(area.height as usize)
        .min(u16::MAX as usize);
    hits.modal_max_scroll = Some(limit);
    frame.render_widget(paragraph.scroll((scroll.min(limit) as u16, 0)), area);
}

pub fn empty(frame: &mut Frame<'_>, area: Rect, title: &str, tip: &str, t: &RatatuiTheme) {
    let y = usize::from(area.height.saturating_sub(2) / 2);
    frame.render_widget(
        Line::from(Span::styled(title, accent(t))).centered(),
        at(area, y),
    );
    frame.render_widget(
        Line::from(Span::styled(tip, dim(t))).centered(),
        at(area, y + 1),
    );
}

/// A list field which highlights the matching text without changing its width.
pub fn matched(text: &str, query: &str, width: usize, t: &RatatuiTheme) -> Vec<Span<'static>> {
    let text = fit(text, width);
    let query = query.trim();
    if !query.is_empty()
        && let Some(start) = text.to_ascii_lowercase().find(&query.to_ascii_lowercase())
    {
        let end = start + query.len();
        return vec![
            Span::raw(text[..start].to_owned()),
            Span::styled(
                text[start..end].to_owned(),
                accent(t).add_modifier(Modifier::UNDERLINED),
            ),
            Span::raw(text[end..].to_owned()),
        ];
    }
    vec![Span::raw(text)]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipped_fields_preserve_whole_graphemes_and_column_widths() {
        assert_eq!(fit("東京講演", 4), "東… ");
        assert_eq!(tail("notes/東京", 5), "…東京");
        assert_eq!(tail("model", 0), "");
        let mixed = "e\u{301}🚀東京";
        for width in 0..12 {
            assert_eq!(fit(mixed, width).width(), width);
            assert!(tail(mixed, width).width() <= width);
        }
    }
}
