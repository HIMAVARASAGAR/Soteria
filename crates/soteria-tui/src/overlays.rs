//! CP7 Ratatui interactive overlays, drawers, and autocomplete widgets aligned to `soteria-design`:
//! Command Palette (`Ctrl+P`), Theme Studio (live preview + revert on Esc), Context Inspector,
//! Security Findings Drawer, Capabilities Matrix, Session Resume Picker, Diff Review (`similar`),
//! Config (`/search`), and Help.

use crate::app::{AppStateSnapshot, HitRegions, ModalState};
use crate::markdown::render_diff_lines;
use crate::render::{centered_rect, truncate_chars};
use crate::theme::RatatuiTheme;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
};
use similar::{ChangeTag, TextDiff};
use soteria_core::theme::SoteriaPaletteId;
use soteria_core::workbench::FindingSeverity;
use soteria_security::trust::PermissionMode;

use soteria_runtime::commands::{COMMANDS, completions, filter_palette_commands};

pub fn render_autocomplete_strip(
    frame: &mut Frame<'_>,
    composer_area: Rect,
    state: &AppStateSnapshot,
    hits: &mut HitRegions,
    theme: &RatatuiTheme,
) {
    let matches = completions(state.composer.text(), state.reasoning);
    if matches.is_empty() {
        return;
    }
    let rows = matches.len().min(5) as u16;
    if composer_area.y < rows + 2 {
        return;
    }
    let popup = Rect {
        x: composer_area.x + 1,
        y: composer_area.y - (rows + 2),
        width: composer_area.width.saturating_sub(2).min(78),
        height: rows + 2,
    };
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().bg(theme.surface).fg(theme.border))
        .style(theme.surface_style());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let start = state.completion_index.saturating_sub(rows as usize - 1);
    let lines: Vec<_> = matches
        .iter()
        .skip(start)
        .take(rows.into())
        .enumerate()
        .map(|(row, cmd)| {
            let selected = row + start == state.completion_index;
            hits.command_rows.push((
                Rect::new(inner.x, inner.y + row as u16, inner.width, 1),
                cmd.slash,
            ));
            Line::from(format!(
                "{} {:<15} {}",
                if selected { "›" } else { " " },
                cmd.slash,
                cmd.label
            ))
            .style(if selected {
                Style::default().bg(theme.selection).fg(theme.fg)
            } else {
                theme.surface_style()
            })
        })
        .collect();
    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

pub fn render_active_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    match &state.modal {
        ModalState::EffortPicker {
            choices,
            selected,
            is_custom_unknown,
        } => {
            let inner = overlay_frame(
                frame,
                area,
                "Reasoning Effort (/effort) · Up/Down select · Enter apply · Esc close",
                76,
                19,
                theme,
            );
            let mut lines = vec![
                Line::from(vec![
                    Span::styled("Model: ", theme.muted_style()),
                    Span::styled(
                        state.model_label.as_deref().unwrap_or("none").to_string(),
                        Style::default().bg(theme.surface).fg(theme.accent),
                    ),
                    Span::styled("   Active: ", theme.muted_style()),
                    Span::styled(
                        state.effort_label.clone(),
                        Style::default()
                            .bg(theme.surface)
                            .fg(theme.fg)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("Support status: ", theme.muted_style()),
                    Span::styled(
                        state.reasoning_status.label().to_string(),
                        theme.muted_style(),
                    ),
                ]),
                Line::from(""),
            ];

            if *is_custom_unknown {
                lines.push(Line::from(Span::styled(
                    "Capabilities unverified for this route. Choose an explicit level (custom):",
                    Style::default().bg(theme.surface).fg(theme.warning),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    "Supported reasoning levels / token budgets:",
                    Style::default().bg(theme.surface).fg(theme.accent),
                )));
            }
            for (i, v) in choices.iter().enumerate() {
                let row_y = inner.y + lines.len() as u16;
                if row_y < inner.y + inner.height {
                    hits.modal_buttons
                        .push((Rect::new(inner.x, row_y, inner.width, 1), i));
                }
                let sel = i == *selected;
                let suffix = if *is_custom_unknown && *v != "default" {
                    "  (custom)"
                } else {
                    let note = state.reasoning.display_for(v);
                    if note == *v { "" } else { "  (effective)" }
                };
                let raw_row = format!("{} {v}{suffix}", if sel { "›" } else { " " });
                let row_txt = if sel {
                    format!("{raw_row:<width$}", width = inner.width as usize)
                } else {
                    raw_row
                };
                lines.push(Line::from(row_txt).style(if sel {
                    Style::default().bg(theme.selection).fg(theme.fg)
                } else {
                    theme.surface_style()
                }));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Tip: numeric budget via `/effort <tokens>` · protocol override via `/effort protocol <mode>`",
                theme.muted_style(),
            )));
            frame.render_widget(
                Paragraph::new(Text::from(lines))
                    .style(theme.surface_style())
                    .wrap(Wrap { trim: false }),
                inner,
            );
        }
        ModalState::PermissionsPicker { selected, grants } => {
            render_permissions_picker(frame, area, *selected, grants, state, theme, hits)
        }
        ModalState::Providers(manager) => manager.render(frame, area, theme, hits),
        ModalState::Management(modal) => {
            crate::management::render(frame, area, modal, state, theme, hits)
        }
        ModalState::ModelPicker(picker) => {
            crate::model_picker::render(frame, area, picker, state, theme, hits)
        }
        ModalState::CommandPalette {
            query,
            selected_idx,
        } => render_command_palette(frame, area, query, *selected_idx, state, hits),
        ModalState::ThemeStudio {
            saved_id,
            selected_idx,
            palettes,
        } => render_theme_studio(frame, area, *saved_id, *selected_idx, palettes, theme),
        ModalState::RequestSize { report, scroll } => {
            render_request_size_modal(frame, area, report, *scroll, theme)
        }
        ModalState::ContextInspector { report } => {
            render_context_inspector(frame, area, report, theme)
        }
        ModalState::FindingsDrawer { scan, selected_idx } => {
            render_findings_drawer(frame, area, scan, *selected_idx, theme)
        }
        ModalState::CapabilitiesView { report, scroll } => {
            render_capabilities_modal(frame, area, report, *scroll, theme)
        }
        ModalState::SessionPicker {
            sessions,
            selected_idx,
        } => render_session_picker(frame, area, sessions, *selected_idx, theme),
        ModalState::ConfigDrawer {
            filter,
            searching,
            selected_idx,
        } => render_config_drawer(frame, area, state, filter, *searching, *selected_idx, theme),
        ModalState::DiffReview {
            changes,
            selected_idx,
            scroll,
        } => render_diff_review(frame, area, changes, *selected_idx, *scroll, theme),
        ModalState::HelpDrawer { scroll } => render_help_drawer(frame, area, state, *scroll),
        ModalState::None | ModalState::TrustDialog { .. } | ModalState::Approval { .. } => {}
    }
}

fn render_permissions_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    selected: usize,
    grants: &[&str],
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = overlay_frame(frame, area, "Session permissions", 82, 16, theme);
    let current = state.permission_mode;
    let modes = [
        PermissionMode::ReadOnly,
        PermissionMode::Ask,
        PermissionMode::AllowEditsSession,
        PermissionMode::FullAccess,
    ];
    let mut lines = vec![
        Line::from(vec![
            Span::styled("Active mode: ", theme.muted_style()),
            Span::styled(
                current.label(),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            if grants.is_empty() {
                "Tool grants · none".to_owned()
            } else {
                format!("Tool grants · {}", grants.join(", "))
            },
            theme.muted_style(),
        )),
        Line::from(""),
    ];
    for (i, mode) in modes.iter().enumerate() {
        let row_y = inner.y + lines.len() as u16;
        if row_y < inner.y + inner.height {
            hits.modal_buttons
                .push((Rect::new(inner.x, row_y, inner.width, 1), i));
        }
        let sel = i == selected;
        let mark = if *mode == current { "* " } else { "  " };
        let locked = state.force_read_only && *mode != PermissionMode::ReadOnly;

        let raw_row = format!(
            "{} {}{}{}  {}",
            if sel { "›" } else { " " },
            mark,
            if locked { "[locked] " } else { "" },
            mode.label(),
            mode.description()
        );
        let row_txt = if sel {
            format!(
                "{:<width$}",
                truncate_chars(&raw_row, inner.width as usize),
                width = inner.width as usize
            )
        } else {
            truncate_chars(&raw_row, inner.width as usize)
        };
        lines.push(Line::from(row_txt).style(if sel {
            Style::default().bg(theme.selection).fg(theme.fg)
        } else if locked {
            theme.muted_style()
        } else {
            theme.surface_style()
        }));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Selecting a mode clears tool grants. Computer actions still ask.",
        theme.muted_style(),
    )));
    if state.force_read_only {
        lines.push(Line::from(Span::styled(
            "--trust-read-only locks this session to Read-only.",
            Style::default().bg(theme.surface).fg(theme.warning),
        )));
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        inner,
    );
}

pub(crate) fn overlay_frame(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    min_pref_w: u16,
    min_pref_h: u16,
    theme: &RatatuiTheme,
) -> Rect {
    // Scale proportionally to terminal dimensions instead of staying tiny on large screens.
    let target_w = (area.width * 86 / 100).max(min_pref_w).min(168);
    let target_h = (area.height * 82 / 100).max(min_pref_h).min(48);
    let w = area.width.saturating_sub(4).min(target_w);
    let h = area.height.saturating_sub(4).min(target_h);
    let popup = centered_rect(w, h, area);
    frame.render_widget(Clear, popup);
    frame.render_widget(Block::default().style(theme.surface_style()), popup);
    let block = Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().bg(theme.surface).fg(theme.accent))
        .style(theme.surface_style());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    inner
}

fn render_command_palette(
    frame: &mut Frame<'_>,
    area: Rect,
    query: &str,
    selected_idx: usize,
    state: &AppStateSnapshot,
    hits: &mut HitRegions,
) {
    let theme = &state.theme;
    let inner = overlay_frame(frame, area, "Command Palette (Ctrl+P)", 76, 20, theme);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                "Filter: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                if query.is_empty() {
                    "(type to search commands…)"
                } else {
                    query
                },
                Style::default().bg(theme.surface).fg(if query.is_empty() {
                    theme.muted
                } else {
                    theme.fg
                }),
            ),
        ]))
        .style(theme.surface_style()),
        rows[0],
    );

    let items = filter_palette_commands(query, state.reasoning);
    let height = usize::from(rows[1].height);
    let start = (selected_idx + 1).saturating_sub(height);
    let lines: Vec<Line<'static>> = items
        .iter()
        .enumerate()
        .skip(start)
        .take(height)
        .map(|(i, item)| {
            hits.command_rows.push((
                Rect::new(rows[1].x, rows[1].y + (i - start) as u16, rows[1].width, 1),
                item.slash,
            ));
            let sel = i == selected_idx;
            let bg = if sel { theme.selection } else { theme.surface };
            Line::from(vec![
                Span::styled(
                    if sel { " › " } else { "   " },
                    Style::default().bg(bg).fg(theme.accent),
                ),
                Span::styled(
                    format!("{:<14}", item.slash),
                    Style::default()
                        .bg(bg)
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:<11}", item.category),
                    Style::default().bg(bg).fg(theme.muted),
                ),
                Span::styled(
                    truncate_chars(item.label, inner.width.saturating_sub(30) as usize),
                    Style::default().bg(bg).fg(theme.fg),
                ),
            ])
        })
        .collect();

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new("↑↓ navigate · Enter run · Esc close")
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        rows[2],
    );
}

fn render_theme_studio(
    frame: &mut Frame<'_>,
    area: Rect,
    saved_id: SoteriaPaletteId,
    selected_idx: usize,
    palettes: &[SoteriaPaletteId],
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Theme Studio — Live Full-Canvas Preview",
        74,
        18,
        theme,
    );
    let mut lines = vec![
        Line::from(Span::styled(
            "Select a palette (preview updates live behind dialog):",
            Style::default().bg(theme.surface).fg(theme.muted),
        )),
        Line::from(""),
    ];

    for (i, id) in palettes.iter().enumerate() {
        let sel = i == selected_idx;
        let saved_mark = if *id == saved_id { " (saved)" } else { "" };
        let bg = if sel { theme.selection } else { theme.surface };
        let preview_theme = RatatuiTheme::from_palette(*id, theme.no_color);
        lines.push(Line::from(vec![
            Span::styled(
                if sel { " › " } else { "   " },
                Style::default().bg(bg).fg(theme.accent),
            ),
            Span::styled(
                "■■ ",
                Style::default()
                    .bg(preview_theme.bg)
                    .fg(preview_theme.accent),
            ),
            Span::styled(
                format!("{:<12}", preview_theme.name),
                Style::default().bg(bg).fg(theme.fg).add_modifier(if sel {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ),
            Span::styled(
                format!("{saved_mark:<12}"),
                Style::default().bg(bg).fg(theme.success),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "↑↓ live preview · Enter save to preferences.json · Esc revert",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

fn render_context_inspector(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::ContextAccountingReport,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Context Governor & Token Accounting",
        84,
        22,
        theme,
    );
    let pct = ((report.estimated_total_tokens as f64) / (report.budget.input_budget.max(1) as f64)
        * 100.0)
        .min(100.0);
    let bar_w = inner.width.saturating_sub(24).min(42) as usize;
    let filled = ((pct / 100.0) * (bar_w as f64)).round() as usize;
    let bar = format!(
        "[{}{}] {:.1}%",
        "█".repeat(filled.min(bar_w)),
        "░".repeat(bar_w.saturating_sub(filled)),
        pct
    );

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                "Model: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                format!(
                    "{} · source: {}",
                    report.model,
                    if report.metadata_source.is_empty() {
                        "unknown"
                    } else {
                        &report.metadata_source
                    }
                ),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Limits: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                format!(
                    "published {} · effective {} · input budget {} · reserve {}{}",
                    report
                        .published_context_window
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "unknown".into()),
                    report.budget.context_window,
                    report.budget.input_budget,
                    report.budget.output_reservation,
                    report
                        .user_context_cap
                        .map(|c| format!(" · user cap {c}"))
                        .unwrap_or_default()
                ),
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Estimated local total: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                format!("{} tok  {bar}", report.estimated_total_tokens),
                Style::default().bg(theme.surface).fg(theme.accent),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Provider measured in/out: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                match (
                    report.provider_measured_input_tokens,
                    report.provider_measured_output_tokens,
                ) {
                    (Some(i), Some(o)) => format!("{i} in / {o} out (authoritative)"),
                    _ => "Pending first API response usage".into(),
                },
                Style::default().bg(theme.surface).fg(theme.success),
            ),
        ]),
    ];
    for c in &report.conflicts {
        lines.push(Line::from(Span::styled(
            format!("Conflict: {c}"),
            Style::default().bg(theme.surface).fg(theme.warning),
        )));
    }
    lines.push(Line::from(""));

    for cat in &report.categories {
        if cat.tokens == 0 && cat.is_deferred {
            continue;
        }
        let tag = if cat.is_deferred { " (deferred)" } else { "" };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<26}", format!("{}{tag}", cat.name)),
                Style::default().bg(theme.surface).fg(if cat.is_deferred {
                    theme.muted
                } else {
                    theme.fg
                }),
            ),
            Span::styled(
                format!("{:>7} tok", cat.tokens),
                Style::default().bg(theme.surface).fg(theme.accent),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Esc close · /compact to archive older messages into FTS5",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

fn render_findings_drawer(
    frame: &mut Frame<'_>,
    area: Rect,
    scan: &soteria_workbench::UnifiedScanResult,
    selected_idx: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Security Workbench — Deterministic Findings (/audit)",
        92,
        24,
        theme,
    );
    let crit = scan
        .counts_by_severity
        .get("CRITICAL")
        .copied()
        .unwrap_or(0);
    let high = scan.counts_by_severity.get("HIGH").copied().unwrap_or(0);
    let med = scan.counts_by_severity.get("MEDIUM").copied().unwrap_or(0);
    let low = scan.counts_by_severity.get("LOW").copied().unwrap_or(0);

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!(
                    "Scanned {} files ({} SBOM pkgs): ",
                    scan.files_scanned, scan.components_tracked
                ),
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
            Span::styled(
                format!("CRITICAL {crit} "),
                Style::default().bg(theme.surface).fg(theme.error),
            ),
            Span::styled(
                format!("HIGH {high} "),
                Style::default().bg(theme.surface).fg(theme.warning),
            ),
            Span::styled(
                format!("MED {med} LOW {low}"),
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ]),
        Line::from(""),
    ];

    if scan.findings.is_empty() {
        lines.push(Line::from(Span::styled(
            "✓ Zero findings detected in zero-LLM deterministic scan.",
            Style::default().bg(theme.surface).fg(theme.success),
        )));
    } else {
        for (i, f) in scan.findings.iter().take(10).enumerate() {
            let sel = i == selected_idx;
            let bg = if sel { theme.selection } else { theme.surface };
            let sev_col = match f.severity {
                FindingSeverity::Critical | FindingSeverity::High => theme.error,
                FindingSeverity::Medium => theme.warning,
                _ => theme.muted,
            };
            let loc = match (&f.file, f.line) {
                (Some(file), Some(l)) => format!("{file}:{l}"),
                (Some(file), None) => file.clone(),
                _ => f.target.clone(),
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {:<9}", format!("{:?}", f.severity)),
                    Style::default()
                        .bg(bg)
                        .fg(sev_col)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:<24} ", truncate_chars(&loc, 23)),
                    Style::default().bg(bg).fg(theme.accent),
                ),
                Span::styled(
                    truncate_chars(&f.title, inner.width.saturating_sub(36) as usize),
                    Style::default().bg(bg).fg(theme.fg),
                ),
            ]));
        }
        if let Some(active) = scan.findings.get(selected_idx) {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "─".repeat(inner.width.min(86) as usize),
                Style::default().bg(theme.surface).fg(theme.border),
            )));
            lines.push(Line::from(vec![
                Span::styled("Rule: ", Style::default().bg(theme.surface).fg(theme.muted)),
                Span::styled(
                    format!(
                        "{} ({}) · {:?}",
                        active.rule, active.scanner, active.confidence
                    ),
                    Style::default().bg(theme.surface).fg(theme.fg),
                ),
            ]));
            if let Some(masked) = &active.masked_value {
                lines.push(Line::from(vec![
                    Span::styled(
                        "Match: ",
                        Style::default().bg(theme.surface).fg(theme.muted),
                    ),
                    Span::styled(
                        truncate_chars(masked, inner.width.saturating_sub(9) as usize),
                        Style::default().bg(theme.surface).fg(theme.warning),
                    ),
                ]));
            }
            if let Some(rem) = &active.remediation {
                lines.push(Line::from(vec![
                    Span::styled(
                        "Fix:   ",
                        Style::default().bg(theme.surface).fg(theme.muted),
                    ),
                    Span::styled(
                        truncate_chars(rem, inner.width.saturating_sub(9) as usize),
                        Style::default().bg(theme.surface).fg(theme.success),
                    ),
                ]));
            }
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "↑↓ inspect · Esc close",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

fn render_request_size_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::RequestSizeReport,
    scroll: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Request Size & Context Composition (/request-size)",
        92,
        24,
        theme,
    );
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                "Estimated context load: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                format!(
                    "{} tokens (~{} bytes)",
                    report.estimated_tokens, report.estimated_bytes
                ),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Provider usage: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                match (
                    report.provider_measured_input_tokens,
                    report.provider_measured_output_tokens,
                ) {
                    (Some(inp), Some(out)) => format!("{inp} input / {out} output tokens"),
                    _ => "Not yet measured by provider".into(),
                },
                Style::default().bg(theme.surface).fg(theme.success),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Composition by Category",
            Style::default()
                .bg(theme.surface)
                .fg(theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
    ];

    let bar_w = inner.width.saturating_sub(48).clamp(8, 28) as usize;
    if report.contributors.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No contributors recorded.",
            Style::default().bg(theme.surface).fg(theme.muted),
        )));
    } else {
        for row in &report.contributors {
            let pct = if report.estimated_tokens > 0 {
                (row.tokens as f64 / report.estimated_tokens as f64) * 100.0
            } else {
                0.0
            };
            let fill = ((pct / 100.0) * (bar_w as f64)).round() as usize;
            let bar = format!(
                "{}{}",
                "█".repeat(fill.min(bar_w)),
                "░".repeat(bar_w.saturating_sub(fill))
            );
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:<22}", truncate_chars(&row.label, 21)),
                    Style::default().bg(theme.surface).fg(theme.fg),
                ),
                Span::styled(
                    format!("{bar} "),
                    Style::default().bg(theme.surface).fg(theme.accent),
                ),
                Span::styled(
                    format!("{:>6} tok ({:>4.1}%)  ~{} B", row.tokens, pct, row.bytes),
                    Style::default().bg(theme.surface).fg(theme.muted),
                ),
            ]));
        }
    }

    if !report.contributor_details.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Individual Contributor Drill-Down",
            Style::default()
                .bg(theme.surface)
                .fg(theme.fg)
                .add_modifier(Modifier::BOLD),
        )));
        for item in &report.contributor_details {
            let pct = if report.estimated_tokens > 0 {
                (item.tokens as f64 / report.estimated_tokens as f64) * 100.0
            } else {
                0.0
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  [{:<10}] ", truncate_chars(&item.item_kind, 10)),
                    Style::default().bg(theme.surface).fg(theme.accent),
                ),
                Span::styled(
                    format!("{:<30} ", truncate_chars(&item.label, 29)),
                    Style::default().bg(theme.surface).fg(theme.fg),
                ),
                Span::styled(
                    format!("{:>6} tok ({:>4.1}%)  {}", item.tokens, pct, item.preview),
                    Style::default().bg(theme.surface).fg(theme.muted),
                ),
            ]));
        }
    }

    if !report.diagnostics_notes.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Observations",
            Style::default()
                .bg(theme.surface)
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )));
        for note in &report.diagnostics_notes {
            lines.push(Line::from(Span::styled(
                format!("  • {note}"),
                Style::default().bg(theme.surface).fg(theme.warning),
            )));
        }
    }

    let body_h = inner.height.saturating_sub(2) as usize;
    let max_off = lines.len().saturating_sub(body_h);
    let offset = scroll.min(max_off);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(inner);
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .scroll((offset as u16, 0))
            .wrap(Wrap { trim: false }),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new("↑↓/PgUp/PgDn scroll · /compact archive older tool outputs · Esc close")
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        rows[1],
    );
}

fn render_capabilities_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::HostCapabilityReport,
    scroll: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Capabilities, Dependencies & Verification (/capabilities)",
        96,
        28,
        theme,
    );
    let mut lines = vec![
        Line::from(Span::styled(
            format!("Platform: {} / {}", report.platform, report.arch),
            Style::default()
                .bg(theme.surface)
                .fg(theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Built-in Capabilities (verified in-process):",
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
    ];
    for b in &report.built_in {
        lines.push(Line::from(vec![
            Span::styled(
                "  [verified] ",
                Style::default().bg(theme.surface).fg(theme.success),
            ),
            Span::styled(
                format!("{:<30} ", b.name),
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
            Span::styled(
                b.detail.clone(),
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Execution Tiers (verified vs detected):",
        Style::default()
            .bg(theme.surface)
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
    )));
    for e in &report.execution_environments {
        let (badge, col) = if e.available && e.verified {
            ("verified", theme.success)
        } else if e.available {
            ("detected", theme.warning)
        } else {
            ("unavailable", theme.error)
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<12}", format!("{:?}", e.tier)),
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
            Span::styled(
                format!("[{badge:<11}] "),
                Style::default().bg(theme.surface).fg(col),
            ),
            Span::styled(
                e.detail.clone(),
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "External Dependencies (PATH detection only — does not prove operational guarantees):",
        Style::default()
            .bg(theme.surface)
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
    )));
    let cols = if inner.width >= 100 { 3 } else { 2 };
    for chunk in report.binaries.values().collect::<Vec<_>>().chunks(cols) {
        let mut spans = Vec::new();
        for b in chunk {
            let (glyph, col) = if b.available {
                ("●", theme.success)
            } else {
                ("○", theme.muted)
            };
            spans.push(Span::styled(
                format!("  {glyph} {:<18}", b.name),
                Style::default().bg(theme.surface).fg(col),
            ));
        }
        lines.push(Line::from(spans));
    }
    if !report.limitations.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Platform & Verification Limitations:",
            Style::default()
                .bg(theme.surface)
                .fg(theme.warning)
                .add_modifier(Modifier::BOLD),
        )));
        for lim in &report.limitations {
            lines.push(Line::from(Span::styled(
                format!("  • {lim}"),
                Style::default().bg(theme.surface).fg(theme.muted),
            )));
        }
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(inner);
    let offset = scroll.min(lines.len().saturating_sub(rows[0].height as usize));
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .scroll((offset as u16, 0))
            .wrap(Wrap { trim: false }),
        rows[0],
    );
    frame.render_widget(
        Paragraph::new("↑↓/PgUp/PgDn scroll · Esc close")
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        rows[1],
    );
}

fn render_session_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    sessions: &[soteria_storage::SessionRecord],
    selected_idx: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Persisted SQLite Sessions (/resume)",
        86,
        20,
        theme,
    );
    let mut lines = Vec::new();
    if sessions.is_empty() {
        lines.push(Line::from(Span::styled(
            "No prior saved sessions in config directory.",
            Style::default().bg(theme.surface).fg(theme.muted),
        )));
    } else {
        let height = usize::from(inner.height.saturating_sub(2));
        let start = (selected_idx + 1).saturating_sub(height);
        for (i, s) in sessions.iter().enumerate().skip(start).take(height) {
            let sel = i == selected_idx;
            let bg = if sel { theme.selection } else { theme.surface };
            lines.push(Line::from(vec![
                Span::styled(
                    if sel { " › " } else { "   " },
                    Style::default().bg(bg).fg(theme.accent),
                ),
                Span::styled(
                    format!("{} ", &s.id[..8.min(s.id.len())]),
                    Style::default().bg(bg).fg(theme.accent),
                ),
                Span::styled(
                    format!("{} ", s.updated_at.get(..16).unwrap_or(&s.updated_at)),
                    Style::default().bg(bg).fg(theme.warning),
                ),
                Span::styled(
                    truncate_chars(&s.cwd, inner.width.saturating_sub(28) as usize),
                    Style::default().bg(bg).fg(theme.fg),
                ),
            ]));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "↑↓ select · Enter resume · Esc close",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));
    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

fn render_config_drawer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    filter: &str,
    searching: bool,
    selected_idx: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Configuration (/ filter · Esc close)",
        82,
        20,
        theme,
    );
    let entries = [
        ("theme", state.theme.name.clone()),
        (
            "provider",
            state
                .provider_label
                .clone()
                .unwrap_or_else(|| "none".into()),
        ),
        (
            "model",
            state
                .model_label
                .clone()
                .unwrap_or_else(|| "deterministic".into()),
        ),
        ("expand_details", state.expand_details.to_string()),
        ("workspace", state.cwd_display.clone()),
    ];
    let q = filter.to_ascii_lowercase();
    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|(k, v)| q.is_empty() || k.contains(&q) || v.to_ascii_lowercase().contains(&q))
        .collect();

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                if searching {
                    "Search (/): "
                } else {
                    "Filter: "
                },
                Style::default().bg(theme.surface).fg(theme.accent),
            ),
            Span::styled(
                if filter.is_empty() {
                    "(press / to filter; Esc clears/closes)"
                } else {
                    filter
                },
                Style::default().bg(theme.surface).fg(theme.fg),
            ),
        ]),
        Line::from(""),
    ];
    for (i, (k, v)) in filtered.iter().enumerate() {
        let sel = i == selected_idx;
        let bg = if sel { theme.selection } else { theme.surface };
        let val_w = inner.width.saturating_sub(24) as usize;
        let clipped_val = truncate_chars(v, val_w);
        let padded_val = if sel {
            format!("{clipped_val:<val_w$}")
        } else {
            clipped_val
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} {:<20}", if sel { "›" } else { " " }, k),
                Style::default()
                    .bg(bg)
                    .fg(if sel { theme.accent } else { theme.muted }),
            ),
            Span::styled(padded_val, Style::default().bg(bg).fg(theme.fg)),
        ]));
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}

fn render_diff_review(
    frame: &mut Frame<'_>,
    area: Rect,
    changes: &[soteria_core::workbench::FileChangeRecord],
    selected_idx: usize,
    scroll: usize,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(frame, area, "Diff Review (/diff)", 100, 28, theme);
    if changes.is_empty() {
        let lines = vec![
            Line::from(Span::styled(
                "No file modifications recorded in this session yet.",
                Style::default().bg(theme.surface).fg(theme.muted),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Esc close",
                Style::default().bg(theme.surface).fg(theme.muted),
            )),
        ];
        frame.render_widget(
            Paragraph::new(Text::from(lines))
                .style(theme.surface_style())
                .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length((changes.len() as u16).clamp(3, 8)),
            Constraint::Length(1),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    let mut list_lines = Vec::new();
    for (i, ch) in changes.iter().enumerate() {
        let sel = i == selected_idx;
        let bg = if sel { theme.selection } else { theme.surface };
        list_lines.push(Line::from(vec![
            Span::styled(
                if sel { " › " } else { "   " },
                Style::default().bg(bg).fg(theme.accent),
            ),
            Span::styled(
                format!("{:<7} ", format!("{:?}", ch.operation)),
                Style::default().bg(bg).fg(theme.accent),
            ),
            Span::styled(
                format!("{} ", ch.path),
                Style::default().bg(bg).fg(theme.fg),
            ),
            Span::styled(
                format!("+{} ", ch.insertions.unwrap_or(0)),
                Style::default().bg(bg).fg(theme.success),
            ),
            Span::styled(
                format!("-{}", ch.deletions.unwrap_or(0)),
                Style::default().bg(bg).fg(theme.error),
            ),
        ]));
    }
    frame.render_widget(
        Paragraph::new(Text::from(list_lines)).style(theme.surface_style()),
        chunks[0],
    );
    frame.render_widget(
        Paragraph::new("─".repeat(chunks[1].width as usize))
            .style(Style::default().bg(theme.surface).fg(theme.border)),
        chunks[1],
    );

    let active = changes.get(selected_idx).or_else(|| changes.first());
    let mut diff_lines = Vec::new();
    if let Some(ch) = active {
        if let Some(diff_txt) = &ch.diff_text {
            diff_lines.extend(render_diff_lines(diff_txt, theme, theme.surface));
        } else {
            diff_lines.push(Line::from(Span::styled(
                format!(
                    "{} (+{} -{}) — detailed hunks not recorded for this legacy entry.",
                    ch.path,
                    ch.insertions.unwrap_or(0),
                    ch.deletions.unwrap_or(0)
                ),
                Style::default().bg(theme.surface).fg(theme.muted),
            )));
        }
    }
    let offset = scroll.min(diff_lines.len().saturating_sub(chunks[2].height as usize));
    frame.render_widget(
        Paragraph::new(Text::from(diff_lines))
            .style(theme.surface_style())
            .scroll((offset as u16, 0))
            .wrap(Wrap { trim: false }),
        chunks[2],
    );
    frame.render_widget(
        Paragraph::new("↑↓ select file · PgUp/PgDn scroll diff · Esc close")
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        chunks[3],
    );
    let _ = (ChangeTag::Equal, TextDiff::from_lines("", ""));
}

fn render_help_drawer(frame: &mut Frame<'_>, area: Rect, state: &AppStateSnapshot, scroll: usize) {
    let theme = &state.theme;
    let inner = overlay_frame(
        frame,
        area,
        "Soteria Help · ↑↓ scroll · Esc close",
        78,
        20,
        theme,
    );
    let lines = [
        Line::from("Ctrl+P         Search commands"),
        Line::from("Ctrl+O         Toggle tool & reasoning details"),
        Line::from("Shift+Enter    Insert newline in composer (also Ctrl+J)"),
        Line::from("Alt+←/→        Move by word (Ctrl+W delete word left)"),
        Line::from("Enter (busy)   Queue follow-up prompt (Ctrl+Enter steer, Ctrl+X drop)"),
        Line::from("Esc            Close overlay or interrupt active turn"),
        Line::from(""),
    ]
    .into_iter()
    .chain(
        COMMANDS
            .iter()
            .filter(|cmd| cmd.available(state.reasoning))
            .map(|cmd| {
                Line::from(format!(
                    "{:<24} {}",
                    format!("{} {}", cmd.slash, cmd.arguments),
                    cmd.label
                ))
            }),
    )
    .collect::<Vec<_>>();
    let offset = scroll.min(lines.len().saturating_sub(inner.height.into()));
    frame.render_widget(
        Paragraph::new(lines)
            .style(theme.surface_style())
            .scroll((offset as u16, 0)),
        inner,
    );
}
