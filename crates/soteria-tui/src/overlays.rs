//! CP7 Ratatui interactive overlays, drawers, and autocomplete widgets aligned to `soteria-design`:
//! Command Palette (`Ctrl+P`), Theme Studio (live preview + revert on Esc), Context Inspector,
//! Security Findings Drawer, Capabilities Matrix, Session Resume Picker, Diff Review (`similar`),
//! Config (`/search`), and Help.

use crate::app::{AppStateSnapshot, HitRegions, ModalState};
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

#[derive(Debug, Clone, Copy)]
pub struct PaletteCommandEntry {
    pub slash: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

pub const COMMAND_PALETTE_ITEMS: &[PaletteCommandEntry] = &[
    PaletteCommandEntry {
        slash: "/themes",
        label: "Open Theme Studio (8 palettes, live preview)",
        category: "Appearance",
    },
    PaletteCommandEntry {
        slash: "/context",
        label: "Inspect Context Budget & Token Accounting",
        category: "Telemetry",
    },
    PaletteCommandEntry {
        slash: "/audit",
        label: "Run Deterministic Zero-LLM Security Scan",
        category: "Security",
    },
    PaletteCommandEntry {
        slash: "/capabilities",
        label: "Probe Host Capabilities & Execution Tiers",
        category: "Security",
    },
    PaletteCommandEntry {
        slash: "/diff",
        label: "Review Session File Modifications",
        category: "Workspace",
    },
    PaletteCommandEntry {
        slash: "/resume",
        label: "Switch or Resume Persisted SQLite Session",
        category: "Sessions",
    },
    PaletteCommandEntry {
        slash: "/config",
        label: "View Config & Workspace Authority (/ filter)",
        category: "Settings",
    },
    PaletteCommandEntry {
        slash: "/compact",
        label: "Compact Older History & Archive to FTS5",
        category: "Telemetry",
    },
    PaletteCommandEntry {
        slash: "/read-only",
        label: "Toggle Strict Read-Only Inspection Mode",
        category: "Security",
    },
    PaletteCommandEntry {
        slash: "/details",
        label: "Toggle Expanded Tool Output Details (Ctrl+O)",
        category: "View",
    },
    PaletteCommandEntry {
        slash: "/help",
        label: "Show Keyboard Shortcuts & Commands",
        category: "Help",
    },
    PaletteCommandEntry {
        slash: "/clear",
        label: "Clear Visual Transcript",
        category: "View",
    },
    PaletteCommandEntry {
        slash: "/exit",
        label: "Restore Terminal & Exit Soteria",
        category: "Session",
    },
];

pub fn filter_palette_commands(query: &str) -> Vec<&'static PaletteCommandEntry> {
    let q = query.trim().to_ascii_lowercase();
    COMMAND_PALETTE_ITEMS
        .iter()
        .filter(|item| {
            q.is_empty()
                || item.slash.contains(&q)
                || item.label.to_ascii_lowercase().contains(&q)
                || item.category.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

pub fn render_autocomplete_strip(
    frame: &mut Frame<'_>,
    composer_area: Rect,
    input: &str,
    theme: &RatatuiTheme,
) {
    let trimmed = input.trim_start();
    if !trimmed.starts_with('/') || trimmed.contains(' ') {
        return;
    }
    let matches = filter_palette_commands(trimmed);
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

    let lines: Vec<Line<'static>> = matches
        .into_iter()
        .take(5)
        .map(|m| {
            Line::from(vec![
                Span::styled(
                    format!("{:<15}", m.slash),
                    Style::default()
                        .bg(theme.surface)
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_chars(m.label, inner.width.saturating_sub(16) as usize),
                    Style::default().bg(theme.surface).fg(theme.muted),
                ),
            ])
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
    let _ = hits;
    match &state.modal {
        ModalState::CommandPalette {
            query,
            selected_idx,
        } => render_command_palette(frame, area, query, *selected_idx, theme),
        ModalState::ThemeStudio {
            saved_id,
            selected_idx,
            palettes,
        } => render_theme_studio(frame, area, *saved_id, *selected_idx, palettes, theme),
        ModalState::ContextInspector { report } => {
            render_context_inspector(frame, area, report, theme)
        }
        ModalState::FindingsDrawer { scan, selected_idx } => {
            render_findings_drawer(frame, area, scan, *selected_idx, theme)
        }
        ModalState::CapabilitiesView { report } => {
            render_capabilities_modal(frame, area, report, theme)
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
        } => render_diff_review(frame, area, changes, *selected_idx, theme),
        ModalState::HelpDrawer => render_help_drawer(frame, area, theme),
        ModalState::None | ModalState::TrustDialog { .. } | ModalState::Approval { .. } => {}
    }
}

fn overlay_frame(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    max_w: u16,
    max_h: u16,
    theme: &RatatuiTheme,
) -> Rect {
    let w = area.width.saturating_sub(4).min(max_w);
    let h = area.height.saturating_sub(4).min(max_h);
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
    theme: &RatatuiTheme,
) {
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

    let items = filter_palette_commands(query);
    let lines: Vec<Line<'static>> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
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
                    "{} · window {} · input budget {}",
                    report.model, report.budget.context_window, report.budget.input_budget
                ),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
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
        Line::from(""),
    ];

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

fn render_capabilities_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::HostCapabilityReport,
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Host Capabilities & Execution Tiers",
        82,
        22,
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
    ];
    for e in &report.execution_environments {
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:?}: ", e.tier),
                Style::default().bg(theme.surface).fg(theme.accent),
            ),
            Span::styled(
                if e.available { "ready" } else { "unavailable" },
                Style::default().bg(theme.surface).fg(if e.available {
                    theme.success
                } else {
                    theme.warning
                }),
            ),
            Span::styled(
                format!(" — {}", e.detail),
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Probed Tools:",
        Style::default().bg(theme.surface).fg(theme.fg),
    )));
    for chunk in report.binaries.values().collect::<Vec<_>>().chunks(3) {
        let mut spans = Vec::new();
        for b in chunk {
            let glyph = if b.available { "✓" } else { "·" };
            let col = if b.available {
                theme.success
            } else {
                theme.muted
            };
            spans.push(Span::styled(
                format!("  {glyph} {:<16}", b.name),
                Style::default().bg(theme.surface).fg(col),
            ));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Esc close",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));

    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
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
        for (i, s) in sessions.iter().take(12).enumerate() {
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
                    format!("{:<12} ", s.trust_mode),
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
        ("trust_mode", format!("{:?}", state.trust_mode)),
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
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<20}", k),
                Style::default().bg(bg).fg(theme.muted),
            ),
            Span::styled(
                truncate_chars(v, inner.width.saturating_sub(24) as usize),
                Style::default().bg(bg).fg(theme.fg),
            ),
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
    theme: &RatatuiTheme,
) {
    let inner = overlay_frame(frame, area, "Diff Review (/diff)", 88, 22, theme);
    let mut lines = Vec::new();
    if changes.is_empty() {
        lines.push(Line::from(Span::styled(
            "No file modifications recorded in this session yet.",
            Style::default().bg(theme.surface).fg(theme.muted),
        )));
        let sample_diff = TextDiff::from_lines(
            "fn status() { /* untouched */ }",
            "fn status() { /* untouched */ }",
        );
        let _ = sample_diff;
    } else {
        for (i, ch) in changes.iter().enumerate() {
            let sel = i == selected_idx;
            let bg = if sel { theme.selection } else { theme.surface };
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {:?} ", ch.operation),
                    Style::default().bg(bg).fg(theme.accent),
                ),
                Span::styled(
                    format!("{} ", ch.path),
                    Style::default().bg(bg).fg(theme.fg),
                ),
                Span::styled(
                    format!(
                        "+{} -{}",
                        ch.insertions.unwrap_or(0),
                        ch.deletions.unwrap_or(0)
                    ),
                    Style::default().bg(bg).fg(theme.success),
                ),
            ]));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Esc close",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));
    let _ = ChangeTag::Equal;
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        inner,
    );
}

fn render_help_drawer(frame: &mut Frame<'_>, area: Rect, theme: &RatatuiTheme) {
    let inner = overlay_frame(frame, area, "Soteria Help & Keybindings", 78, 20, theme);
    let rows = [
        ("Ctrl+P", "Command Palette"),
        ("Ctrl+O / /details", "Expand/collapse tool output details"),
        ("Esc", "Interrupt active stream / close modal"),
        ("/themes", "Open Theme Studio (8 palettes, live preview)"),
        ("/context", "Inspect live Context Governor token breakdown"),
        ("/audit", "Run zero-LLM security workbench scan"),
        (
            "/capabilities",
            "Inspect host tools & container/sandbox tiers",
        ),
        ("/diff", "Review session file changes"),
        ("/config", "Open settings drawer (/ non-trapping filter)"),
        ("/resume", "Browse persisted SQLite sessions"),
        ("!<cmd>", "Execute shell command directly (Trusted only)"),
    ];
    let mut lines: Vec<Line<'static>> = rows
        .iter()
        .map(|(k, desc)| {
            Line::from(vec![
                Span::styled(
                    format!("  {:<20}", k),
                    Style::default()
                        .bg(theme.surface)
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(*desc, Style::default().bg(theme.surface).fg(theme.fg)),
            ])
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Esc close",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));
    frame.render_widget(
        Paragraph::new(Text::from(lines)).style(theme.surface_style()),
        inner,
    );
}
