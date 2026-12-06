//! Pure Ratatui rendering functions aligned to `soteria-design` SVGs (01, 02, 10, 13, 34).

use crate::app::{AppStateSnapshot, FocusTarget, HitRegions, ModalState, TranscriptItem};
use crate::overlays::{render_active_overlay, render_autocomplete_strip};
use crate::theme::RatatuiTheme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
};
use soteria_core::{APP_NAME, APP_TAGLINE, APP_VERSION};
use soteria_security::trust::TrustMode;

pub fn render_app(frame: &mut Frame<'_>, state: &AppStateSnapshot, hits: &mut HitRegions) {
    hits.clear();
    let area = frame.area();
    let theme = &state.theme;

    // Critical invariant: paint full terminal area with canvas background so light
    // themes like Paper never show dark terminal background gaps.
    frame.render_widget(Block::default().style(theme.canvas_style()), area);

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Header + divider
            Constraint::Min(5),    // Welcome or scrollable conversation
            Constraint::Length(3), // Composer surface box
            Constraint::Length(2), // Divider + Footer bar
        ])
        .split(area);

    render_header(frame, root[0], state, theme);

    if state.transcript.is_empty() && state.active_turn_spinner.is_none() {
        render_welcome(frame, root[1], state, theme);
    } else {
        render_conversation(frame, root[1], state, theme, hits);
    }

    render_composer(frame, root[2], state, theme, hits);
    render_footer(frame, root[3], state, theme);

    if matches!(state.modal, ModalState::None) {
        render_autocomplete_strip(frame, root[2], state, hits, theme);
    }

    match &state.modal {
        ModalState::None => {}
        ModalState::TrustDialog { selected_idx } => {
            render_trust_modal(frame, area, state, *selected_idx, theme, hits);
        }
        ModalState::Approval {
            request,
            selected_idx,
        } => {
            render_approval_modal(frame, area, request, *selected_idx, theme, hits);
        }
        _ => render_active_overlay(frame, area, state, theme, hits),
    }
}

fn render_header(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
) {
    let breadcrumb = match &state.modal {
        ModalState::TrustDialog { .. } => "Workspace / Trust",
        ModalState::Approval { .. } => "Execution / Approval",
        ModalState::CommandPalette { .. } => "Commands",
        ModalState::ThemeStudio { .. } => "Theme Studio",
        ModalState::ContextInspector { .. } => "Context Inspector",
        ModalState::FindingsDrawer { .. } => "Security / Audit",
        ModalState::CapabilitiesView { .. } => "Capabilities",
        ModalState::SessionPicker { .. } => "Sessions",
        ModalState::ConfigDrawer { .. } => "Config",
        ModalState::DiffReview { .. } => "Diff Review",
        ModalState::HelpDrawer { .. } => "Help",
        ModalState::None => {
            if state.active_turn_spinner.is_some() {
                "Conversation"
            } else if state.transcript.is_empty() {
                "Welcome"
            } else {
                "Conversation"
            }
        }
    };

    let trust_badge = match state.trust_mode {
        TrustMode::UntrustedReadOnly => Some((" [untrusted]", theme.warning)),
        TrustMode::ReadOnly => Some((" [read-only]", theme.warning)),
        TrustMode::Trusted => None,
    };

    let right = match &state.branch {
        Some(b) if area.width >= 76 => format!("{} · {b}", state.workspace_name),
        _ => state.workspace_name.clone(),
    };

    let mut left_spans = vec![
        Span::styled(format!(" {APP_NAME}"), theme.accent_bold()),
        Span::styled(" / ", theme.muted_style()),
        Span::styled(breadcrumb, Style::default().bg(theme.bg).fg(theme.fg)),
    ];
    if let Some((badge, col)) = trust_badge {
        left_spans.push(Span::styled(badge, Style::default().bg(theme.bg).fg(col)));
    }

    let header_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(20),
            Constraint::Length(right.len() as u16 + 2),
        ])
        .split(Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        });

    frame.render_widget(
        Paragraph::new(Line::from(left_spans)).style(theme.canvas_style()),
        header_cols[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!("{right} "),
            theme.muted_style(),
        )))
        .alignment(ratatui::layout::Alignment::Right)
        .style(theme.canvas_style()),
        header_cols[1],
    );

    if area.height >= 2 {
        let div = "─".repeat(area.width as usize);
        frame.render_widget(
            Paragraph::new(div).style(Style::default().bg(theme.bg).fg(theme.border)),
            Rect {
                x: area.x,
                y: area.y + 1,
                width: area.width,
                height: 1,
            },
        );
    }
}

fn render_welcome(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
) {
    let inner = Rect {
        x: area.x + 2.min(area.width),
        y: area.y + 1.min(area.height),
        width: area.width.saturating_sub(4),
        height: area.height.saturating_sub(1),
    };
    if inner.width < 10 || inner.height < 4 {
        return;
    }

    let trust_desc = match state.trust_mode {
        TrustMode::Trusted => "trusted workspace",
        TrustMode::ReadOnly => "read-only inspection",
        TrustMode::UntrustedReadOnly => "untrusted workspace",
    };
    let branch_line = match &state.branch {
        Some(b) => format!("{b} · {trust_desc}"),
        None => trust_desc.to_string(),
    };
    let model_line = match (&state.provider_label, &state.model_label) {
        (Some(p), Some(m)) => format!("{m} · {p}"),
        _ => "Deterministic only · No model configured".into(),
    };
    let model_color = if state.model_label.is_some() {
        theme.accent
    } else {
        theme.muted
    };

    let platform_line = format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH);

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(vec![
            Span::styled(APP_NAME.to_string(), theme.accent_bold()),
            Span::styled(format!(" v{APP_VERSION}"), theme.muted_style()),
        ]),
        Line::from(Span::styled(APP_TAGLINE.to_string(), theme.muted_style())),
        Line::from(""),
    ];

    if inner.width >= 82 {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<44}", "WORKSPACE"),
                theme.muted_style().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "ENVIRONMENT",
                theme.muted_style().add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<44}", truncate_chars(&state.cwd_display, 42)),
                Style::default().bg(theme.bg).fg(theme.fg),
            ),
            Span::styled(platform_line, Style::default().bg(theme.bg).fg(theme.fg)),
        ]));
        lines.push(Line::from(vec![
            Span::styled(format!("{:<44}", branch_line), theme.muted_style()),
            Span::styled(
                "• Local capabilities available",
                Style::default().bg(theme.bg).fg(theme.success),
            ),
        ]));
        lines.push(Line::from(Span::styled(
            model_line,
            Style::default().bg(theme.bg).fg(model_color),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(
                "/theme <name>",
                Style::default().bg(theme.bg).fg(theme.accent),
            ),
            Span::styled(
                "  Switch palette (lavender, paper…)   ",
                theme.muted_style(),
            ),
            Span::styled("/read-only", Style::default().bg(theme.bg).fg(theme.accent)),
            Span::styled("  Toggle read-only", theme.muted_style()),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                "/clear       ",
                Style::default().bg(theme.bg).fg(theme.accent),
            ),
            Span::styled(
                "  Reset transcript                     ",
                theme.muted_style(),
            ),
            Span::styled("/exit     ", Style::default().bg(theme.bg).fg(theme.accent)),
            Span::styled("  Restore terminal & quit", theme.muted_style()),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "WORKSPACE",
            theme.muted_style().add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            truncate_chars(&state.cwd_display, inner.width as usize),
            Style::default().bg(theme.bg).fg(theme.fg),
        )));
        lines.push(Line::from(Span::styled(branch_line, theme.muted_style())));
        lines.push(Line::from(Span::styled(
            model_line,
            Style::default().bg(theme.bg).fg(model_color),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "ENVIRONMENT",
            theme.muted_style().add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            platform_line,
            Style::default().bg(theme.bg).fg(theme.fg),
        )));
        lines.push(Line::from(Span::styled(
            "• Local capabilities available",
            Style::default().bg(theme.bg).fg(theme.success),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("/theme", Style::default().bg(theme.bg).fg(theme.accent)),
            Span::styled(" switch palette  ", theme.muted_style()),
            Span::styled("/exit", Style::default().bg(theme.bg).fg(theme.accent)),
            Span::styled(" quit", theme.muted_style()),
        ]));
    }

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.canvas_style())
            .wrap(Wrap { trim: false }),
        inner,
    );
}

fn render_conversation(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = Rect {
        x: area.x + 2.min(area.width),
        y: area.y,
        width: area.width.saturating_sub(4),
        height: area.height,
    };
    if inner.width < 10 || inner.height == 0 {
        return;
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    // Track line index ranges for clickable tool rows.
    let mut tool_line_ranges: Vec<(usize, usize, String)> = Vec::new();

    for item in &state.transcript {
        match item {
            TranscriptItem::User { text } => {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "YOU",
                    theme.muted_style().add_modifier(Modifier::BOLD),
                )));
                for raw_line in text.lines() {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().bg(theme.bg).fg(theme.accent)),
                        Span::styled(
                            raw_line.to_string(),
                            Style::default().bg(theme.bg).fg(theme.fg),
                        ),
                    ]));
                }
            }
            TranscriptItem::Assistant { text, thinking } => {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    APP_NAME.to_string(),
                    theme.accent_bold(),
                )));
                if let Some(th) = thinking
                    && !th.is_empty()
                    && state.expand_details
                {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "  reasoning: {}",
                            truncate_chars(th, inner.width as usize - 14)
                        ),
                        theme.muted_style().add_modifier(Modifier::ITALIC),
                    )));
                }
                let mut in_code = false;
                for raw in text.lines() {
                    let trimmed = raw.trim_start();
                    if trimmed.starts_with("```") {
                        in_code = !in_code;
                        continue;
                    }
                    if in_code {
                        lines.push(Line::from(Span::styled(
                            format!("  {raw}"),
                            Style::default().bg(theme.surface).fg(theme.fg),
                        )));
                    } else if let Some(heading) = trimmed.strip_prefix("### ") {
                        lines.push(Line::from(Span::styled(
                            heading.to_string(),
                            Style::default()
                                .bg(theme.bg)
                                .fg(theme.fg)
                                .add_modifier(Modifier::BOLD),
                        )));
                    } else {
                        lines.push(render_inline_markdown(raw, theme));
                    }
                }
            }
            TranscriptItem::ToolEvent {
                tool_use_id,
                tool_name,
                summary,
                detail,
                status_glyph,
                is_error,
                is_running,
                expanded,
            } => {
                let start_line = lines.len();
                let glyph_color = if *is_error {
                    theme.error
                } else if *is_running {
                    theme.accent
                } else {
                    theme.success
                };
                let show_detail = *expanded || state.expand_details;
                let suffix = if detail.is_some() {
                    if show_detail { " ▾" } else { " ›" }
                } else {
                    ""
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{status_glyph} "),
                        Style::default().bg(theme.bg).fg(glyph_color),
                    ),
                    Span::styled(
                        tool_name.clone(),
                        Style::default().bg(theme.bg).fg(theme.fg),
                    ),
                    Span::styled(format!("  {summary}{suffix}"), theme.muted_style()),
                ]));
                if show_detail && let Some(d) = detail {
                    for dl in d.lines().take(14) {
                        lines.push(Line::from(Span::styled(
                            format!("  │ {dl}"),
                            Style::default().bg(theme.surface).fg(theme.muted),
                        )));
                    }
                }
                tool_line_ranges.push((start_line, lines.len(), tool_use_id.clone()));
            }
            TranscriptItem::SystemNotice { text, is_error } => {
                lines.push(Line::from(""));
                let col = if *is_error {
                    theme.error
                } else {
                    theme.warning
                };
                let prefix = if *is_error { "! " } else { "• " };
                for (i, line) in text.lines().enumerate() {
                    lines.push(Line::from(Span::styled(
                        if i == 0 {
                            format!("{prefix}{line}")
                        } else {
                            format!("  {line}")
                        },
                        Style::default().bg(theme.bg).fg(col),
                    )));
                }
            }
        }
    }

    if let Some((verb, phase_label)) = &state.active_turn_spinner {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(format!("• {verb}… "), theme.accent_bold()),
            Span::styled(
                format!("({phase_label} · Esc interrupt)"),
                theme.muted_style(),
            ),
        ]));
    }

    let total_lines = lines.len() as u16;
    let viewport_h = inner.height;
    let max_scroll = total_lines.saturating_sub(viewport_h);
    let scroll_y = max_scroll.saturating_sub(state.scroll_from_bottom.min(max_scroll));

    for (start_l, _end_l, tool_id) in tool_line_ranges {
        let sl = start_l as u16;
        if sl >= scroll_y && sl < scroll_y + viewport_h {
            let screen_y = inner.y + (sl - scroll_y);
            hits.tool_rows.push((
                Rect {
                    x: inner.x,
                    y: screen_y,
                    width: inner.width,
                    height: 1,
                },
                tool_id,
            ));
        }
    }

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.canvas_style())
            .scroll((scroll_y, 0))
            .wrap(Wrap { trim: false }),
        inner,
    );
}

fn render_composer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let box_area = Rect {
        x: area.x + 1.min(area.width),
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    hits.composer = Some(box_area);

    let border_col =
        if state.focus == FocusTarget::Composer && matches!(state.modal, ModalState::None) {
            theme.accent
        } else {
            theme.border
        };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().bg(theme.surface).fg(border_col))
        .style(theme.surface_style());

    let inner = block.inner(box_area);
    frame.render_widget(block, box_area);

    let text_line = if state.input.is_empty() {
        Line::from(vec![
            Span::styled("› ", Style::default().bg(theme.surface).fg(theme.accent)),
            Span::styled(
                "Ask, build, investigate… (/theme paper, Ctrl+O details, /exit)",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled("› ", Style::default().bg(theme.surface).fg(theme.accent)),
            Span::styled(
                state.input.clone(),
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
        ])
    };
    frame.render_widget(
        Paragraph::new(text_line).style(theme.surface_style()),
        inner,
    );

    if matches!(state.modal, ModalState::None)
        && state.focus == FocusTarget::Composer
        && inner.width > 3
    {
        let cursor_x =
            inner.x + 2 + (state.input_cursor_cols as u16).min(inner.width.saturating_sub(3));
        frame.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_footer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
) {
    let div = "─".repeat(area.width as usize);
    frame.render_widget(
        Paragraph::new(div).style(Style::default().bg(theme.bg).fg(theme.border)),
        Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        },
    );
    if area.height < 2 {
        return;
    }

    let (auth_label, auth_color) = match state.trust_mode {
        TrustMode::Trusted => ("• HOST", theme.success),
        TrustMode::ReadOnly => ("• HOST · read-only", theme.warning),
        TrustMode::UntrustedReadOnly => ("• Authority not granted", theme.warning),
    };
    let model_info = match &state.model_label {
        Some(m) => m.clone(),
        None => "deterministic local".into(),
    };
    let mut left_spans = vec![
        Span::styled(
            format!(" {auth_label}"),
            Style::default().bg(theme.bg).fg(auth_color),
        ),
        Span::styled(" · ", theme.muted_style()),
        Span::styled(model_info, theme.muted_style()),
        Span::styled(format!(" · {}", state.theme.name), theme.muted_style()),
    ];
    if let Some((inp, out)) = state.last_tokens {
        left_spans.push(Span::styled(
            format!(" · tok {}/{}", inp, out),
            theme.muted_style(),
        ));
    }

    let hints = match &state.modal {
        ModalState::TrustDialog { .. } => "Tab/←→ focus · Enter select · Esc cancel ",
        ModalState::Approval { .. } => "Tab/←→ choose · Enter confirm · Esc deny ",
        ModalState::ThemeStudio { .. } => "↑↓ preview · Enter save · Esc revert ",
        ModalState::ConfigDrawer { .. } => "/ filter · Esc clear/close ",
        ModalState::None => {
            if state.active_turn_spinner.is_some() {
                "Esc interrupt · Ctrl+O details · Wheel scroll "
            } else {
                "Ctrl+P commands · Ctrl+O details · /help "
            }
        }
        _ => "↑↓ navigate · Enter select · Esc close ",
    };

    let row = Rect {
        x: area.x,
        y: area.y + 1,
        width: area.width,
        height: 1,
    };
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(20),
            Constraint::Length(hints.len() as u16 + 1),
        ])
        .split(row);

    frame.render_widget(
        Paragraph::new(Line::from(left_spans)).style(theme.canvas_style()),
        cols[0],
    );
    if area.width >= 78 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(hints, theme.muted_style())))
                .alignment(ratatui::layout::Alignment::Right)
                .style(theme.canvas_style()),
            cols[1],
        );
    }
}

fn render_trust_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    selected_idx: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let w = area.width.saturating_sub(6).min(86);
    let h = area.height.saturating_sub(4).min(18);
    let popup = centered_rect(w, h, area);
    frame.render_widget(Clear, popup);
    frame.render_widget(Block::default().style(theme.surface_style()), popup);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().bg(theme.surface).fg(theme.warning))
        .style(theme.surface_style());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let lines = vec![
        Line::from(Span::styled(
            "Trust this workspace?",
            Style::default()
                .bg(theme.surface)
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            truncate_chars(&state.cwd_display, inner.width.saturating_sub(1) as usize),
            Style::default()
                .bg(theme.surface)
                .fg(theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "Soteria may encounter untrusted code. Trust never authorizes unrestricted execution.",
            Style::default().bg(theme.surface).fg(theme.muted),
        )),
        Line::from(""),
        kv_line("Read files", "Within authorized scope", theme.fg, theme),
        kv_line(
            "Write files",
            "Requires authorization",
            theme.warning,
            theme,
        ),
        kv_line("Execute code", "Restricted", theme.warning, theme),
        kv_line(
            "External network",
            "Not implicitly authorized",
            theme.muted,
            theme,
        ),
        kv_line(
            "Repo instructions",
            "Untrusted until policy permits",
            theme.muted,
            theme,
        ),
    ];

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(9),
            Constraint::Length(2),
            Constraint::Length(1),
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        rows[0],
    );

    let buttons = ["Continue read-only", "Configure trust", "Cancel"];
    let mut x_cursor = rows[1].x;
    for (idx, label) in buttons.iter().enumerate() {
        let active = idx == selected_idx;
        let text = if active {
            format!(" › {label} ")
        } else {
            format!("   {label} ")
        };
        let bw = text.chars().count() as u16;
        if x_cursor + bw <= rows[1].x + rows[1].width {
            let rect = Rect {
                x: x_cursor,
                y: rows[1].y,
                width: bw,
                height: 1,
            };
            let style = if active {
                Style::default()
                    .bg(theme.selection)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.fg)
            };
            frame.render_widget(Paragraph::new(text).style(style), rect);
            hits.modal_buttons.push((rect, idx));
            x_cursor += bw + 2;
        }
    }

    frame.render_widget(
        Paragraph::new("Applies to every provider and model-free workflow.")
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        rows[2],
    );
}

fn render_approval_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    req: &soteria_core::workbench::StructuredApprovalRequest,
    selected_idx: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let w = area.width.saturating_sub(6).min(88);
    let h = area.height.saturating_sub(4).min(17);
    let popup = centered_rect(w, h, area);
    frame.render_widget(Clear, popup);
    frame.render_widget(Block::default().style(theme.surface_style()), popup);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().bg(theme.surface).fg(theme.warning))
        .style(theme.surface_style());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let max_val_w = inner.width.saturating_sub(25) as usize;
    let paths_written = if req.effects.paths_written.is_empty() {
        "None".into()
    } else {
        truncate_chars(&req.effects.paths_written.join(", "), max_val_w)
    };
    let net_hosts = if req.effects.network_hosts.is_empty() {
        "None".into()
    } else {
        truncate_chars(&req.effects.network_hosts.join(", "), max_val_w)
    };

    let lines = vec![
        Line::from(Span::styled(
            format!("Permission required · {:?}", req.authority_required),
            Style::default()
                .bg(theme.surface)
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            truncate_chars(&req.reason, inner.width.saturating_sub(1) as usize),
            Style::default()
                .bg(theme.surface)
                .fg(theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        kv_line("Tool", &req.tool_name, theme.fg, theme),
        kv_line(
            "Execution tier",
            &format!("{:?}", req.execution_tier),
            theme.fg,
            theme,
        ),
        kv_line("Paths written", &paths_written, theme.fg, theme),
        kv_line("Network hosts", &net_hosts, theme.muted, theme),
        kv_line(
            "Reversible",
            if req.effects.destructive {
                "No (destructive)"
            } else if req.effects.reversible {
                "Yes"
            } else {
                "No"
            },
            if req.effects.destructive {
                theme.error
            } else {
                theme.fg
            },
            theme,
        ),
    ];

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(1)])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        rows[0],
    );

    let buttons = ["Deny", "Allow once", "Allow session"];
    let mut x_cursor = rows[1].x;
    for (idx, label) in buttons.iter().enumerate() {
        let active = idx == selected_idx;
        let text = if active {
            format!(" › {label} ")
        } else {
            format!("   {label} ")
        };
        let bw = text.chars().count() as u16;
        if x_cursor + bw <= rows[1].x + rows[1].width {
            let rect = Rect {
                x: x_cursor,
                y: rows[1].y,
                width: bw,
                height: 1,
            };
            let style = if active {
                Style::default()
                    .bg(theme.selection)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.fg)
            };
            frame.render_widget(Paragraph::new(text).style(style), rect);
            hits.modal_buttons.push((rect, idx));
            x_cursor += bw + 2;
        }
    }
}

fn kv_line<'a>(
    key: &'a str,
    val: &'a str,
    val_color: ratatui::style::Color,
    theme: &RatatuiTheme,
) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("{key:<24}"),
            Style::default().bg(theme.surface).fg(theme.muted),
        ),
        Span::styled(
            val.to_string(),
            Style::default().bg(theme.surface).fg(val_color),
        ),
    ])
}

pub(crate) fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect {
        x,
        y,
        width: width.max(10),
        height: height.max(6),
    }
}

pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = s.chars().take(keep).collect();
    format!("{prefix}…")
}

fn render_inline_markdown(raw: &str, theme: &RatatuiTheme) -> Line<'static> {
    let base = Style::default().bg(theme.bg).fg(theme.fg);
    let code_style = Style::default().bg(theme.surface).fg(theme.accent);
    let bold_style = base.add_modifier(Modifier::BOLD);

    let mut spans: Vec<Span<'static>> = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    let mut buf = String::new();

    while i < chars.len() {
        if chars[i] == '`'
            && let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '`')
        {
            if !buf.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut buf), base));
            }
            let inner: String = chars[i + 1..i + 1 + end_rel].iter().collect();
            spans.push(Span::styled(inner, code_style));
            i += end_rel + 2;
            continue;
        }
        if i + 1 < chars.len()
            && chars[i] == '*'
            && chars[i + 1] == '*'
            && let Some(end_rel) = chars[i + 2..].windows(2).position(|w| w == ['*', '*'])
        {
            if !buf.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut buf), base));
            }
            let inner: String = chars[i + 2..i + 2 + end_rel].iter().collect();
            spans.push(Span::styled(inner, bold_style));
            i += end_rel + 4;
            continue;
        }
        buf.push(chars[i]);
        i += 1;
    }
    if !buf.is_empty() {
        spans.push(Span::styled(buf, base));
    }
    Line::from(spans)
}
