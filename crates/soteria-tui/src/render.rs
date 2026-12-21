//! Pure Ratatui rendering functions aligned to `soteria-design` SVGs and exact-wrapped transcript layout.

use crate::app::{AppStateSnapshot, FocusTarget, HitRegions, ModalState};
use crate::overlays::{render_active_overlay, render_autocomplete_strip};
use crate::theme::RatatuiTheme;
use crate::transcript::build_visual_transcript;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
};
use soteria_core::{APP_NAME, APP_TAGLINE, APP_VERSION};
use unicode_width::UnicodeWidthStr;

pub fn render_app(frame: &mut Frame<'_>, state: &AppStateSnapshot, hits: &mut HitRegions) {
    hits.clear();
    let area = frame.area();
    let theme = &state.theme;

    // Critical invariant: paint full terminal area with canvas background so light
    // themes like Paper never show dark terminal background gaps.
    frame.render_widget(Block::default().style(theme.canvas_style()), area);

    let composer_text_w = area.width.saturating_sub(6).max(8) as usize;
    let comp_layout = state.composer.visual_layout(composer_text_w);
    let visible_comp_rows = (comp_layout.lines.len().clamp(1, 5)) as u16;
    let queue_rows = if state.queued_prompts.is_empty() {
        0
    } else {
        1
    };

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),                     // Header + divider
            Constraint::Min(4),                        // Welcome or scrollable conversation
            Constraint::Length(queue_rows),            // Optional queued prompts strip
            Constraint::Length(visible_comp_rows + 2), // Dynamic composer surface box
            Constraint::Length(2),                     // Divider + Footer bar
        ])
        .split(area);

    render_header(frame, root[0], state, theme);

    if state.transcript.is_empty() && state.active_turn_spinner.is_none() {
        render_welcome(frame, root[1], state, theme);
    } else {
        render_conversation(frame, root[1], state, theme, hits);
    }

    if queue_rows > 0 {
        render_queue_strip(frame, root[2], state, theme);
    }

    render_composer(frame, root[3], state, theme, hits, &comp_layout);
    render_footer(frame, root[4], state, theme);

    if matches!(state.modal, ModalState::None) {
        render_autocomplete_strip(frame, root[3], state, hits, theme);
    }

    match &state.modal {
        ModalState::None => {}
        ModalState::TrustDialog { selected_idx } => {
            render_trust_modal(frame, area, state, *selected_idx, theme, hits);
        }
        ModalState::Approval {
            request,
            selected_idx,
            scroll,
        } => {
            render_approval_modal(frame, area, request, *selected_idx, *scroll, theme, hits);
        }
        _ => render_active_overlay(frame, area, state, theme, hits),
    }
}

fn render_queue_strip(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
) {
    let count = state.queued_prompts.len();
    let preview = state
        .queued_prompts
        .first()
        .map(|p| {
            truncate_chars(
                p.lines().next().unwrap_or(""),
                area.width.saturating_sub(42) as usize,
            )
        })
        .unwrap_or_default();
    let line = Line::from(vec![
        Span::styled(
            format!(" Queued ({count}): "),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(preview, Style::default().bg(theme.surface).fg(theme.fg)),
        Span::styled(
            "  · Ctrl+X clear · /queue",
            Style::default().bg(theme.surface).fg(theme.muted),
        ),
    ]);
    frame.render_widget(Paragraph::new(line).style(theme.surface_style()), area);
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
        ModalState::RequestSize { .. } => "Request size",
        ModalState::ContextInspector { .. } => "Context Inspector",
        ModalState::FindingsDrawer { .. } => "Security / Audit",
        ModalState::CapabilitiesView { .. } => "Capabilities",
        ModalState::SessionPicker { .. } => "Sessions",
        ModalState::ConfigDrawer { .. } => "Config",
        ModalState::DiffReview { .. } => "Diff Review",
        ModalState::EffortPicker { .. } => "Reasoning effort",
        ModalState::PermissionsPicker { .. } => "Permissions",
        ModalState::Providers(_) => "Providers",
        ModalState::Management(m) => m.tab.title(),
        ModalState::ModelPicker(_) => "Models",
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

    let right = match &state.branch {
        Some(b) if area.width >= 76 => format!("{} · {b}", state.workspace_name),
        _ => state.workspace_name.clone(),
    };

    use soteria_security::trust::PermissionMode;
    let (mode, color) = match state.permission_mode {
        PermissionMode::ReadOnly => ("Read-only", theme.muted),
        PermissionMode::Ask => ("Ask", theme.muted),
        PermissionMode::AllowEditsSession => ("Edits", theme.accent),
        PermissionMode::FullAccess => ("Full access", theme.warning),
    };
    let left_spans = vec![
        Span::styled(format!(" {APP_NAME}"), theme.accent_bold()),
        Span::styled(
            format!(" · {mode}"),
            Style::default().bg(theme.bg).fg(color),
        ),
        Span::styled(" / ", theme.muted_style()),
        Span::styled(breadcrumb, Style::default().bg(theme.bg).fg(theme.fg)),
    ];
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

    let branch_line = state.branch.clone().unwrap_or_default();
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

    let vt = build_visual_transcript(state, theme, inner.width as usize);
    let total_lines = vt.total_rows();
    let viewport_h = usize::from(inner.height);
    let max_scroll = total_lines.saturating_sub(viewport_h);
    let clamped_from_bottom = usize::from(state.scroll_from_bottom).min(max_scroll);
    let scroll_y = max_scroll.saturating_sub(clamped_from_bottom);

    hits.transcript_max_scroll = max_scroll.min(u16::MAX as usize) as u16;
    hits.transcript_area = Some(inner);

    let mut visible_lines: Vec<Line<'static>> = Vec::with_capacity(viewport_h);
    for (row_offset, row) in vt
        .rows
        .into_iter()
        .skip(scroll_y)
        .take(viewport_h)
        .enumerate()
    {
        if let Some(target) = row.hit {
            let screen_y = inner.y + row_offset as u16;
            let width = (row.line.width() as u16).max(1).min(inner.width);
            hits.transcript_hits.push((
                Rect {
                    x: inner.x,
                    y: screen_y,
                    width,
                    height: 1,
                },
                target,
            ));
        }
        visible_lines.push(row.line);
    }

    // Lines are pre-wrapped to exact `inner.width` in `build_visual_transcript`,
    // so rendering without `.wrap()` preserves a 1-to-1 coordinate mapping.
    frame.render_widget(
        Paragraph::new(Text::from(visible_lines)).style(theme.canvas_style()),
        inner,
    );
}

fn render_composer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
    layout: &crate::composer::ComposerVisualLayout,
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

    let visible_h = usize::from(inner.height).max(1);
    let scroll_row = layout
        .cursor_row
        .saturating_sub(visible_h.saturating_sub(1));
    hits.composer_text_area = Some(Rect {
        x: inner.x.saturating_add(2),
        y: inner.y,
        width: inner.width.saturating_sub(2),
        height: inner.height,
    });
    hits.composer_scroll_row = scroll_row;

    let lines: Vec<Line<'static>> = if state.composer.is_empty() {
        vec![Line::from(vec![
            Span::styled("› ", Style::default().bg(theme.surface).fg(theme.accent)),
            Span::styled(
                if state.active_turn_spinner.is_some() {
                    "Type to queue follow-up (Enter queue · Ctrl+Enter steer)…"
                } else {
                    "Ask, build, investigate… (/help, Ctrl+P commands, Shift+Enter newline)"
                },
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ])]
    } else {
        layout
            .lines
            .iter()
            .enumerate()
            .skip(scroll_row)
            .take(visible_h)
            .map(|(i, seg)| {
                let prefix = if i == 0 { "› " } else { "  " };
                Line::from(vec![
                    Span::styled(prefix, Style::default().bg(theme.surface).fg(theme.accent)),
                    Span::styled(
                        seg.text.clone(),
                        Style::default().bg(theme.surface).fg(theme.fg),
                    ),
                ])
            })
            .collect()
    };

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );

    if matches!(state.modal, ModalState::None)
        && state.focus == FocusTarget::Composer
        && inner.width > 3
    {
        let rel_row = layout.cursor_row.saturating_sub(scroll_row) as u16;
        let cursor_x = inner.x + 2 + (layout.cursor_col as u16).min(inner.width.saturating_sub(3));
        let cursor_y = inner.y + rel_row.min(inner.height.saturating_sub(1));
        frame.set_cursor_position((cursor_x, cursor_y));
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

    let model_info = match &state.model_label {
        Some(m) => m.clone(),
        None => "deterministic local".into(),
    };
    let mut left_spans = vec![
        Span::styled(model_info, theme.muted_style()),
        Span::styled(
            format!(" · {}", state.effort_label),
            Style::default().bg(theme.bg).fg(theme.accent),
        ),
        Span::styled(format!(" · {}", state.theme.name), theme.muted_style()),
    ];
    if let Some((inp, out)) = state.last_tokens {
        left_spans.push(Span::styled(
            format!(" · tok {}/{}", inp, out),
            theme.muted_style(),
        ));
    }
    if state.scroll_from_bottom > 0 {
        left_spans.push(Span::styled(
            format!(" · ↑{}", state.scroll_from_bottom),
            Style::default().bg(theme.bg).fg(theme.accent),
        ));
    }

    if let Some((key, until)) = state.exit_hint
        && std::time::Instant::now() < until
    {
        frame.render_widget(
            Paragraph::new(format!(
                "Press Ctrl-{} again to exit",
                key.to_ascii_uppercase()
            ))
            .style(theme.muted_style()),
            Rect {
                y: area.y + 1,
                height: 1,
                ..area
            },
        );
        return;
    }
    let hints = match &state.modal {
        ModalState::TrustDialog { .. } => "Tab/←→ focus · Enter select · Esc cancel ",
        ModalState::Approval { .. } => "Tab choose · Enter confirm · Esc deny · PgUp/PgDn details",
        ModalState::PermissionsPicker { .. } => "↑↓ choose · Enter apply · Esc close ",
        ModalState::ThemeStudio { .. } => "↑↓ preview · Enter save · Esc revert ",
        ModalState::ConfigDrawer { .. } => "/ filter · Esc clear/close ",
        ModalState::None => {
            if state.active_turn_spinner.is_some() {
                if state.expand_details {
                    "Esc interrupt · Enter queue · Ctrl+O hide details "
                } else {
                    "Esc interrupt · Enter queue · Ctrl+O details "
                }
            } else if state.expand_details {
                "Ctrl+P commands · Ctrl+O hide details · /help "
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

    let buttons = ["Continue read-only", "Trust workspace", "Cancel"];
    let mut x_cursor = rows[1].x;
    for (idx, label) in buttons.iter().enumerate() {
        let active = idx == selected_idx;
        let text = if active {
            format!(" › {label} ")
        } else {
            format!("   {label} ")
        };
        let bw = text.width() as u16;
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
    scroll: u16,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let w = area.width.saturating_sub(6).min(88);
    let h = area.height.saturating_sub(4).min(22);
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

    let paths_written = if req.effects.paths_written.is_empty() {
        "None".into()
    } else {
        req.effects.paths_written.join(", ")
    };
    let net_hosts = if req.effects.network_hosts.is_empty() {
        "None".into()
    } else {
        req.effects.network_hosts.join(", ")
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
            soteria_core::redaction::sanitize_terminal_text(&req.reason).replace('\n', " ↵ "),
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

    let rows = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(req.choices.len() as u16),
    ])
    .split(inner);
    let lines: Vec<_> = lines
        .into_iter()
        .flat_map(|line| crate::transcript::wrap_line_to_width(line, inner.width.max(1) as usize))
        .collect();
    let max_scroll = lines
        .len()
        .saturating_sub(rows[0].height as usize)
        .min(u16::MAX as usize) as u16;
    let offset = scroll.min(max_scroll);
    frame.render_widget(
        Paragraph::new(lines)
            .style(theme.surface_style())
            .scroll((offset, 0)),
        rows[0],
    );
    if max_scroll > 0 {
        frame.render_widget(
            Paragraph::new(format!(
                "PgUp/PgDn details · {} / {}",
                offset + 1,
                max_scroll.saturating_add(1)
            ))
            .style(theme.muted_style()),
            rows[1],
        );
    }

    for (idx, choice) in req.choices.iter().enumerate() {
        let label = match choice {
            soteria_core::workbench::ApprovalChoice::Deny => "Deny",
            soteria_core::workbench::ApprovalChoice::AllowOnce => "Allow once",
            soteria_core::workbench::ApprovalChoice::AllowSession => match req.tool_name.as_str() {
                "Bash" => "Allow routine Bash for session",
                "Edit" => "Allow Edit for session",
                "Write" => "Allow Write for session",
                _ => "Allow for session",
            },
            soteria_core::workbench::ApprovalChoice::AllowPersistent => "Full access",
            soteria_core::workbench::ApprovalChoice::EditScope => "Edit scope",
        };
        let active = idx == selected_idx;
        let text = if active {
            format!(" › {label} ")
        } else {
            format!("   {label} ")
        };
        if idx >= rows[2].height as usize {
            break;
        }
        let rect = Rect::new(rows[2].x, rows[2].y + idx as u16, rows[2].width, 1);
        let style = if active {
            Style::default()
                .bg(theme.selection)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            theme.surface_style()
        };
        frame.render_widget(Paragraph::new(text).style(style), rect);
        hits.modal_buttons.push((rect, idx));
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
