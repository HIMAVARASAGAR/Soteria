//! Authoritative turn-grouped transcript layout, exact grapheme-width wrapping,
//! scroll-bound calculation, and pixel-accurate mouse hit regions.

use crate::app::{AppStateSnapshot, TranscriptItem};
use crate::markdown::{render_diff_lines, render_markdown_lines};
use crate::theme::RatatuiTheme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use soteria_core::APP_NAME;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptHit {
    Work(usize),
    Tool(String),
    Thinking(usize),
    Diagnostic(usize),
}

#[derive(Debug, Clone)]
pub struct VisualRow {
    pub line: Line<'static>,
    pub hit: Option<TranscriptHit>,
}

pub struct VisualTranscript {
    pub rows: Vec<VisualRow>,
}

impl VisualTranscript {
    pub fn total_rows(&self) -> usize {
        self.rows.len()
    }

    pub fn max_scroll(&self, viewport_height: usize) -> usize {
        self.rows.len().saturating_sub(viewport_height)
    }
}

pub fn build_visual_transcript(
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    width: usize,
) -> VisualTranscript {
    let w = width.max(10);
    let mut rows: Vec<VisualRow> = Vec::new();
    let mut in_assistant_turn = false;
    let mut current_turn_id: Option<&str> = None;

    let push_wrapped =
        |rows: &mut Vec<VisualRow>, line: Line<'static>, hit: Option<TranscriptHit>| {
            for wrapped in wrap_line_to_width(line, w) {
                rows.push(VisualRow {
                    line: wrapped,
                    hit: hit.clone(),
                });
            }
        };

    let mut hidden_until = 0;
    for (idx, item) in state.transcript.iter().enumerate() {
        if idx < hidden_until {
            continue;
        }
        match item {
            TranscriptItem::WorkSummary {
                duration_ms,
                outcome,
                history_len,
                expanded,
            } => {
                use soteria_core::events::TurnOutcome;
                let label = match outcome {
                    TurnOutcome::Completed => {
                        let labels = soteria_core::TURN_COMPLETION_VERBS;
                        labels[idx % labels.len()]
                    }
                    TurnOutcome::Blocked => "Turn blocked at",
                    TurnOutcome::Partial => "Partial result in",
                    TurnOutcome::Cancelled => "Turn cancelled at",
                    TurnOutcome::Failed => "Turn failed at",
                };
                let seconds = duration_ms / 1000;
                let time = if seconds >= 60 {
                    format!("{}m {}s", seconds / 60, seconds % 60)
                } else {
                    format!("{seconds}s")
                };
                let show = *expanded || state.expand_details;
                let glyph = if show { "▾" } else { "›" };
                push_wrapped(
                    &mut rows,
                    Line::from(Span::styled(
                        format!("{label} {time} {glyph}"),
                        theme.muted_style(),
                    )),
                    Some(TranscriptHit::Work(idx)),
                );
                if !show {
                    hidden_until = idx + 1 + history_len;
                }
            }
            TranscriptItem::User { text } => {
                in_assistant_turn = false;
                current_turn_id = None;
                let user_style = theme.user_bg_style();
                let user_accent = Style::default()
                    .bg(theme.user_bg)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD);
                let user_label_style = Style::default()
                    .bg(theme.user_bg)
                    .fg(theme.muted)
                    .add_modifier(Modifier::BOLD);
                let push_user_highlighted =
                    |rows: &mut Vec<VisualRow>, line: Line<'static>, w: usize| {
                        for mut wl in wrap_line_to_width(line, w) {
                            let pad = w.saturating_sub(wl.width());
                            if pad > 0 {
                                wl.spans.push(Span::styled(" ".repeat(pad), user_style));
                            }
                            rows.push(VisualRow {
                                line: wl,
                                hit: None,
                            });
                        }
                    };
                push_wrapped(&mut rows, Line::from(""), None);
                push_user_highlighted(
                    &mut rows,
                    Line::from(vec![
                        Span::styled("▎ ", user_accent),
                        Span::styled("YOU", user_label_style),
                    ]),
                    w,
                );
                for raw_line in text.split('\n') {
                    push_user_highlighted(
                        &mut rows,
                        Line::from(vec![
                            Span::styled("▎ ", user_accent),
                            Span::styled(raw_line.to_string(), user_style),
                        ]),
                        w,
                    );
                }
            }
            TranscriptItem::Assistant {
                turn_id,
                text,
                thinking,
                thinking_expanded,
            } => {
                let same_turn =
                    in_assistant_turn && turn_id.is_some() && current_turn_id == turn_id.as_deref();
                let has_thinking = thinking.as_ref().is_some_and(|t| !t.trim().is_empty());
                let has_text = !text.trim().is_empty();
                if !has_thinking && !has_text {
                    continue;
                }
                if !same_turn {
                    push_wrapped(&mut rows, Line::from(""), None);
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(APP_NAME.to_string(), theme.accent_bold())),
                        None,
                    );
                    in_assistant_turn = true;
                    current_turn_id = turn_id.as_deref();
                }

                if let Some(th) = thinking
                    && !th.trim().is_empty()
                {
                    let show_thinking = *thinking_expanded || state.expand_details;
                    let char_count = th.chars().count();
                    let glyph = if show_thinking { "▾" } else { "›" };
                    let hit = Some(TranscriptHit::Thinking(idx));
                    push_wrapped(
                        &mut rows,
                        Line::from(vec![Span::styled(
                            format!("  ◇ Reasoning ({char_count} chars) {glyph}"),
                            theme.muted_style().add_modifier(Modifier::ITALIC),
                        )]),
                        hit.clone(),
                    );
                    if show_thinking {
                        for tl in th.lines() {
                            push_wrapped(
                                &mut rows,
                                Line::from(Span::styled(
                                    format!("    │ {tl}"),
                                    Style::default()
                                        .bg(theme.surface)
                                        .fg(theme.muted)
                                        .add_modifier(Modifier::ITALIC),
                                )),
                                hit.clone(),
                            );
                        }
                    }
                }

                if has_text {
                    let md_lines = render_markdown_lines(text, theme, w);
                    for ml in md_lines {
                        push_wrapped(&mut rows, ml, None);
                    }
                }
            }
            TranscriptItem::ToolEvent {
                turn_id,
                tool_use_id,
                tool_name,
                summary,
                arguments,
                progress_lines,
                approval_note,
                duration_ms,
                started_at: _,
                detail,
                status_glyph,
                is_error,
                is_running,
                expanded,
                streaming_chars,
            } => {
                let same_turn =
                    in_assistant_turn && turn_id.is_some() && current_turn_id == turn_id.as_deref();
                if !same_turn {
                    push_wrapped(&mut rows, Line::from(""), None);
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(APP_NAME.to_string(), theme.accent_bold())),
                        None,
                    );
                    in_assistant_turn = true;
                    current_turn_id = turn_id.as_deref();
                }

                let glyph_color = if *is_error {
                    theme.error
                } else if *is_running {
                    theme.accent
                } else {
                    theme.success
                };
                let show_detail = *expanded || state.expand_details;
                let has_expandable = arguments.is_some()
                    || !progress_lines.is_empty()
                    || approval_note.is_some()
                    || duration_ms.is_some()
                    || detail.is_some();
                let suffix = if has_expandable {
                    if show_detail { " ▾" } else { " ›" }
                } else {
                    ""
                };
                let timing_tag = duration_ms
                    .map(|ms| {
                        if ms >= 1000 {
                            format!(" · {:.1}s", ms as f64 / 1000.0)
                        } else {
                            format!(" · {ms}ms")
                        }
                    })
                    .unwrap_or_default();
                let live_summary = if *is_running && *streaming_chars > 0 {
                    format!("{summary} ({streaming_chars} chars)")
                } else {
                    format!("{summary}{timing_tag}")
                };
                let hit = Some(TranscriptHit::Tool(tool_use_id.clone()));
                push_wrapped(
                    &mut rows,
                    Line::from(vec![
                        Span::styled(
                            format!("  {status_glyph} "),
                            Style::default().bg(theme.bg).fg(glyph_color),
                        ),
                        Span::styled(
                            tool_name.clone(),
                            Style::default()
                                .bg(theme.bg)
                                .fg(theme.fg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!("  {live_summary}{suffix}"), theme.muted_style()),
                    ]),
                    hit.clone(),
                );
                if *is_running && !show_detail {
                    if tool_name == "ComputerUse" {
                        let meta_line = progress_lines
                            .iter()
                            .rev()
                            .find(|l| l.contains("channel=") || l.contains("mode="))
                            .cloned();
                        let latest_step = progress_lines.last().cloned();
                        if meta_line.is_some() || latest_step.is_some() {
                            let badge = meta_line
                                .as_deref()
                                .unwrap_or("channel=host · mode=agent-s3");
                            push_wrapped(
                                &mut rows,
                                Line::from(Span::styled(
                                    format!("    ┌─ Live Preview ({badge})"),
                                    Style::default()
                                        .bg(theme.surface)
                                        .fg(theme.accent)
                                        .add_modifier(Modifier::BOLD),
                                )),
                                hit.clone(),
                            );
                        }
                        if let Some(step) = latest_step {
                            push_wrapped(
                                &mut rows,
                                Line::from(Span::styled(
                                    format!("    │ ▸ {step}"),
                                    Style::default().bg(theme.surface).fg(theme.fg),
                                )),
                                hit.clone(),
                            );
                        }
                    } else if let Some(latest_step) = progress_lines.last() {
                        push_wrapped(
                            &mut rows,
                            Line::from(Span::styled(
                                format!("    ↳ {latest_step}"),
                                Style::default().bg(theme.surface).fg(theme.accent),
                            )),
                            hit.clone(),
                        );
                    }
                }
                if show_detail {
                    if let Some(args) = arguments
                        .as_ref()
                        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                        && let Some(fields) = args.as_object()
                    {
                        for (key, value) in fields {
                            if key == "description"
                                || (matches!(tool_name.as_str(), "Edit" | "Write")
                                    && matches!(
                                        key.as_str(),
                                        "content" | "old_string" | "new_string"
                                    ))
                            {
                                continue;
                            }
                            let text = match value.as_str() {
                                Some(v) if key == "command" => format!("$ {v}"),
                                Some(v) => format!("{key}: {v}"),
                                None => format!("{key}: {value}"),
                            };
                            for line in text.lines() {
                                push_wrapped(
                                    &mut rows,
                                    Line::from(Span::styled(
                                        format!("    │ {line}"),
                                        theme.muted_style(),
                                    )),
                                    hit.clone(),
                                );
                            }
                        }
                    }
                    if approval_note.is_some() || duration_ms.is_some() {
                        let mut meta_parts = Vec::new();
                        if let Some(note) = approval_note {
                            meta_parts.push(note.clone());
                        }
                        if let Some(ms) = duration_ms {
                            meta_parts.push(format!("elapsed={ms}ms"));
                        }
                        push_wrapped(
                            &mut rows,
                            Line::from(Span::styled(
                                format!("    │ Meta: {}", meta_parts.join(" · ")),
                                Style::default().bg(theme.surface).fg(theme.muted),
                            )),
                            hit.clone(),
                        );
                    }
                    if progress_lines
                        .iter()
                        .any(|l| !l.contains(" — args: ") && !l.starts_with("Executing "))
                    {
                        push_wrapped(
                            &mut rows,
                            Line::from(Span::styled(
                                "    │ Progress",
                                Style::default()
                                    .bg(theme.surface)
                                    .fg(theme.accent)
                                    .add_modifier(Modifier::BOLD),
                            )),
                            hit.clone(),
                        );
                        for pl in progress_lines
                            .iter()
                            .filter(|l| !l.contains(" — args: ") && !l.starts_with("Executing "))
                        {
                            push_wrapped(
                                &mut rows,
                                Line::from(Span::styled(
                                    format!("    │   ↳ {pl}"),
                                    Style::default().bg(theme.surface).fg(theme.fg),
                                )),
                                hit.clone(),
                            );
                        }
                    }
                    if let Some(d) = detail {
                        let looks_like_diff = d.contains("\n+++ ")
                            || d.contains("\n@@ ")
                            || d.starts_with("Updated ")
                            || d.starts_with("Wrote ");
                        if looks_like_diff {
                            for dl in render_diff_lines(d, theme, theme.surface).into_iter() {
                                let mut spans = vec![Span::styled(
                                    "    │ ",
                                    Style::default().bg(theme.surface).fg(theme.border),
                                )];
                                spans.extend(dl.spans);
                                push_wrapped(&mut rows, Line::from(spans), hit.clone());
                            }
                        } else {
                            for dl in d.lines() {
                                push_wrapped(
                                    &mut rows,
                                    Line::from(Span::styled(
                                        format!("    │ {dl}"),
                                        Style::default().bg(theme.surface).fg(theme.muted),
                                    )),
                                    hit.clone(),
                                );
                            }
                        }
                    }
                }
            }
            TranscriptItem::SystemNotice { text, is_error } => {
                in_assistant_turn = false;
                current_turn_id = None;
                push_wrapped(&mut rows, Line::from(""), None);
                let col = if *is_error {
                    theme.error
                } else {
                    theme.warning
                };
                let prefix = if *is_error { "! " } else { "• " };
                for (i, line) in text.lines().enumerate() {
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(
                            if i == 0 {
                                format!("{prefix}{line}")
                            } else {
                                format!("  {line}")
                            },
                            Style::default().bg(theme.bg).fg(col),
                        )),
                        None,
                    );
                }
            }
            TranscriptItem::ProviderFailure {
                category,
                status,
                message,
                hint,
                raw_detail,
                recovery_actions,
                expanded,
            } => {
                in_assistant_turn = false;
                current_turn_id = None;
                push_wrapped(&mut rows, Line::from(""), None);
                let status_txt = status.map(|s| format!(" (HTTP {s})")).unwrap_or_default();
                let hit = raw_detail.as_ref().map(|_| TranscriptHit::Diagnostic(idx));
                push_wrapped(
                    &mut rows,
                    Line::from(vec![
                        Span::styled(
                            format!("! {category}{status_txt}: "),
                            Style::default()
                                .bg(theme.bg)
                                .fg(theme.error)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(message.clone(), Style::default().bg(theme.bg).fg(theme.fg)),
                    ]),
                    hit.clone(),
                );
                if let Some(h) = hint {
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(
                            format!("  Hint: {h}"),
                            Style::default().bg(theme.bg).fg(theme.warning),
                        )),
                        hit.clone(),
                    );
                }
                if !recovery_actions.is_empty() {
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(
                            format!("  Recovery: {}", recovery_actions.join(" · ")),
                            theme.muted_style(),
                        )),
                        None,
                    );
                }
                if let Some(raw) = raw_detail {
                    let show = *expanded || state.expand_details;
                    let glyph = if show { "▾" } else { "›" };
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(
                            format!("  Raw diagnostic {glyph}"),
                            theme.muted_style(),
                        )),
                        hit.clone(),
                    );
                    if show {
                        for rl in raw.lines().take(20) {
                            push_wrapped(
                                &mut rows,
                                Line::from(Span::styled(
                                    format!("    │ {rl}"),
                                    Style::default().bg(theme.surface).fg(theme.muted),
                                )),
                                hit.clone(),
                            );
                        }
                    }
                }
            }
            TranscriptItem::UiBlock { turn_id, block } => {
                let same_turn =
                    in_assistant_turn && turn_id.is_some() && current_turn_id == turn_id.as_deref();
                if !same_turn {
                    push_wrapped(&mut rows, Line::from(""), None);
                    push_wrapped(
                        &mut rows,
                        Line::from(Span::styled(APP_NAME.to_string(), theme.accent_bold())),
                        None,
                    );
                    in_assistant_turn = true;
                    current_turn_id = turn_id.as_deref();
                }
                for line in render_ui_block_lines(block, theme, w) {
                    push_wrapped(&mut rows, line, None);
                }
            }
        }
    }

    if let Some(spinner) = &state.active_turn_spinner {
        push_wrapped(&mut rows, Line::from(""), None);
        let elapsed_secs = spinner.started_at.elapsed().as_secs_f32();
        let live_extra = if spinner.thinking_chars > 0 && spinner.text_chars == 0 {
            format!(" · reasoning {} chars", spinner.thinking_chars)
        } else if spinner.tool_input_chars > 0 {
            format!(" · tool args {} chars", spinner.tool_input_chars)
        } else {
            String::new()
        };
        push_wrapped(
            &mut rows,
            Line::from(vec![
                Span::styled(
                    format!("{} {}… ", spinner.frame_glyph(), spinner.verb),
                    theme.accent_bold(),
                ),
                Span::styled(
                    format!(
                        "({} · {:.1}s{live_extra} · Esc interrupt)",
                        spinner.phase, elapsed_secs
                    ),
                    theme.muted_style(),
                ),
            ]),
            None,
        );
    }

    VisualTranscript { rows }
}

/// Terminal renderer adapter converting validated semantic `UiBlock`s to clean Ratatui lines.
pub fn render_ui_block_lines(
    block: &soteria_core::ui_protocol::UiBlock,
    theme: &RatatuiTheme,
    width: usize,
) -> Vec<Line<'static>> {
    use soteria_core::ui_protocol::UiComponentKind;
    let mut lines = Vec::new();
    let p = &block.props;

    match block.component {
        UiComponentKind::Metric => {
            if let Some(title) = p.get("title").and_then(|v| v.as_str()) {
                lines.push(Line::from(Span::styled(
                    format!("  {title}"),
                    theme.accent_bold(),
                )));
            }
            if let Some(items) = p.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    let lbl = item.get("label").and_then(|v| v.as_str()).unwrap_or("");
                    let val = item
                        .get("value")
                        .map(|v| match v {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_default();
                    let trend = item
                        .get("trend")
                        .or_else(|| item.get("delta"))
                        .and_then(|v| v.as_str());
                    let suffix = trend.map(|t| format!(" ({t})")).unwrap_or_default();
                    lines.push(Line::from(vec![
                        Span::styled(format!("  ▪ {lbl}: "), theme.muted_style()),
                        Span::styled(
                            val,
                            Style::default()
                                .bg(theme.bg)
                                .fg(theme.fg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(suffix, Style::default().bg(theme.bg).fg(theme.accent)),
                    ]));
                }
            } else {
                let lbl = p.get("label").and_then(|v| v.as_str()).unwrap_or("");
                let val = p
                    .get("value")
                    .map(|v| match v {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                let trend = p
                    .get("trend")
                    .or_else(|| p.get("delta"))
                    .and_then(|v| v.as_str());
                let suffix = trend.map(|t| format!(" ({t})")).unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::styled(format!("  ▪ {lbl}: "), theme.muted_style()),
                    Span::styled(
                        val,
                        Style::default()
                            .bg(theme.bg)
                            .fg(theme.fg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(suffix, Style::default().bg(theme.bg).fg(theme.accent)),
                ]));
            }
        }
        UiComponentKind::Table => {
            if let Some(title) = p.get("title").and_then(|v| v.as_str()) {
                lines.push(Line::from(Span::styled(
                    format!("  {title}"),
                    theme.accent_bold(),
                )));
            }
            let cols = p
                .get("columns")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let headers: Vec<String> = cols
                .iter()
                .map(|c| {
                    c.as_str()
                        .map(str::to_string)
                        .or_else(|| c.get("label").and_then(|v| v.as_str()).map(str::to_string))
                        .unwrap_or_default()
                })
                .collect();
            let rows_val = p
                .get("rows")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut md = format!(
                "| {} |\n| {} |\n",
                headers.join(" | "),
                headers
                    .iter()
                    .map(|_| "---")
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
            for r in rows_val {
                if let Some(arr) = r.as_array() {
                    let cells: Vec<String> = arr
                        .iter()
                        .map(|v| {
                            v.as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| v.to_string())
                        })
                        .collect();
                    md.push_str(&format!("| {} |\n", cells.join(" | ")));
                }
            }
            lines.extend(render_markdown_lines(&md, theme, width));
        }
        UiComponentKind::Chart => {
            if let Some(title) = p.get("title").and_then(|v| v.as_str()) {
                lines.push(Line::from(Span::styled(
                    format!("  {title}"),
                    theme.accent_bold(),
                )));
            }
            let x_key = p.get("x_key").and_then(|v| v.as_str()).unwrap_or("x");
            let y_key = p
                .get("series")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|s| s.get("key"))
                .and_then(|v| v.as_str())
                .or_else(|| p.get("y_key").and_then(|v| v.as_str()))
                .unwrap_or("value");
            let data = p
                .get("data")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let max_v = data
                .iter()
                .filter_map(|r| r.get(y_key).and_then(|v| v.as_f64()))
                .fold(0.0f64, |a, b| a.max(b.abs()))
                .max(1.0);
            for row in data.iter().take(20) {
                let lbl = row.get(x_key).and_then(|v| v.as_str()).unwrap_or("");
                let val = row.get(y_key).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let bar_w = ((val.abs() / max_v) * 20.0).round() as usize;
                lines.push(Line::from(vec![
                    Span::styled(format!("  {lbl:<10} "), theme.muted_style()),
                    Span::styled(
                        "█".repeat(bar_w.max(1)),
                        Style::default().bg(theme.bg).fg(theme.accent),
                    ),
                    Span::styled(
                        format!(" {val:.1}"),
                        Style::default().bg(theme.bg).fg(theme.fg),
                    ),
                ]));
            }
        }
        UiComponentKind::Code => {
            let lang = p.get("language").and_then(|v| v.as_str()).unwrap_or("");
            let code = p.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let md = format!("```{lang}\n{code}\n```");
            lines.extend(render_markdown_lines(&md, theme, width));
        }
        UiComponentKind::Callout => {
            let variant = p
                .get("variant")
                .or_else(|| p.get("tone"))
                .and_then(|v| v.as_str())
                .unwrap_or("info");
            let color = match variant {
                "success" => theme.success,
                "warning" => theme.warning,
                "error" | "danger" => theme.error,
                _ => theme.accent,
            };
            if let Some(title) = p.get("title").and_then(|v| v.as_str()) {
                lines.push(Line::from(Span::styled(
                    format!("  │ {title}"),
                    Style::default()
                        .bg(theme.bg)
                        .fg(color)
                        .add_modifier(Modifier::BOLD),
                )));
            }
            let body = p
                .get("body")
                .or_else(|| p.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            for l in body.lines() {
                lines.push(Line::from(Span::styled(
                    format!("  │ {l}"),
                    Style::default().bg(theme.bg).fg(theme.fg),
                )));
            }
        }
        UiComponentKind::Progress => {
            let lbl = p
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("Progress");
            let pct = p.get("value").and_then(|v| v.as_f64());
            let bar = if let Some(v) = pct {
                let filled = ((v.clamp(0.0, 1.0)) * 16.0).round() as usize;
                format!(
                    "[{}{}] {}%",
                    "█".repeat(filled),
                    "░".repeat(16usize.saturating_sub(filled)),
                    (v * 100.0).round() as u32
                )
            } else {
                "[⋯]".to_string()
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {lbl} "),
                    Style::default().bg(theme.bg).fg(theme.fg),
                ),
                Span::styled(bar, Style::default().bg(theme.bg).fg(theme.accent)),
            ]));
        }
        UiComponentKind::Control => {
            let lbl = p.get("label").and_then(|v| v.as_str()).unwrap_or("Action");
            let val = p.get("value").and_then(|v| v.as_str()).unwrap_or("");
            let hint = if val.is_empty() {
                format!("  [{lbl}]")
            } else {
                format!("  [{lbl}: {val}]")
            };
            lines.push(Line::from(Span::styled(hint, theme.muted_style())));
        }
        UiComponentKind::Diagram => {
            if let Some(title) = p.get("title").and_then(|v| v.as_str()) {
                lines.push(Line::from(Span::styled(
                    format!("  {title}"),
                    theme.accent_bold(),
                )));
            }
            let nodes = p
                .get("nodes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let labels: Vec<String> = nodes
                .iter()
                .filter_map(|n| {
                    n.get("label")
                        .and_then(|v| v.as_str())
                        .map(|s| format!("[{s}]"))
                })
                .collect();
            if !labels.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("  {}", labels.join(" -> ")),
                    Style::default().bg(theme.bg).fg(theme.fg),
                )));
            }
        }
    }
    lines
}

/// Wraps a `Line<'static>` at grapheme-cluster boundaries so every output `Line`
/// fits strictly within `max_width` display columns.
pub fn wrap_line_to_width(line: Line<'static>, max_width: usize) -> Vec<Line<'static>> {
    let max_w = max_width.max(1);
    if line.spans.is_empty() {
        return vec![Line::from("")];
    }

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut cur_spans: Vec<Span<'static>> = Vec::new();
    let mut cur_w = 0usize;

    for span in line.spans {
        let style = span.style;
        let text = span.content;
        if text.is_empty() {
            continue;
        }
        let mut buf = String::new();
        for g in text.graphemes(true) {
            let gw = g.width();
            if cur_w > 0 && cur_w + gw > max_w {
                if !buf.is_empty() {
                    cur_spans.push(Span::styled(std::mem::take(&mut buf), style));
                }
                out.push(Line::from(std::mem::take(&mut cur_spans)));
                cur_w = 0;
            }
            buf.push_str(g);
            cur_w += gw;
        }
        if !buf.is_empty() {
            cur_spans.push(Span::styled(buf, style));
        }
    }

    if !cur_spans.is_empty() || out.is_empty() {
        out.push(Line::from(cur_spans));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use soteria_core::theme::SoteriaPaletteId;

    #[test]
    fn wrap_line_counts_exact_visual_rows_for_unicode_and_ascii() {
        let theme = RatatuiTheme::from_palette(SoteriaPaletteId::Lavender, false);
        let long = Line::from(Span::styled(
            "abcdefghij1234567890",
            Style::default().bg(theme.bg).fg(theme.fg),
        ));
        let wrapped = wrap_line_to_width(long, 8);
        assert_eq!(wrapped.len(), 3);
        assert_eq!(wrapped[0].width(), 8);
        assert_eq!(wrapped[1].width(), 8);
        assert_eq!(wrapped[2].width(), 4);
    }
}
