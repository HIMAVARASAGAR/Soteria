//! CP7 Ratatui interactive overlays, drawers, and autocomplete widgets aligned to `soteria-design`:
//! Command Palette (`Ctrl+P`), Theme Studio (live preview + revert on Esc), Context Inspector,
//! Security Findings Drawer, Capabilities Matrix, Session Resume Picker, Diff Review (`similar`),
//! Config (`/search`), and Help.

use crate::app::{AppStateSnapshot, HitRegions, ModalState};
use crate::markdown::render_diff_lines;
use crate::menu;
use crate::render::truncate_chars;
use crate::theme::RatatuiTheme;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap},
};
use soteria_runtime::commands::CommandSpec;
use unicode_width::UnicodeWidthStr;

use soteria_core::theme::SoteriaPaletteId;
use soteria_core::workbench::FindingSeverity;
use soteria_security::trust::PermissionMode;

use soteria_runtime::commands::{COMMANDS, completions, filter_palette_commands};

fn command_row(
    frame: &mut Frame<'_>,
    area: Rect,
    cmd: &CommandSpec,
    query: &str,
    selected: bool,
    t: &RatatuiTheme,
) {
    let w = usize::from(area.width.saturating_sub(3));
    let category = if w >= 79 { 15 } else { 0 };
    let mut parts = menu::matched(cmd.slash, query.trim_start_matches('/'), 16.min(w), t);
    if selected && query.trim_matches('/').is_empty() {
        parts[0].style = menu::accent(t);
    }
    let description = w.saturating_sub(16 + category);
    parts.push(Span::styled(
        menu::fit(cmd.label, description),
        if selected {
            Style::default().fg(t.fg)
        } else {
            menu::dim(t)
        },
    ));
    if category != 0 {
        parts.push(Span::styled(format!("{:>14} ", cmd.category), menu::dim(t)))
    }
    menu::entry(frame, area, selected, parts, t);
}

pub fn render_autocomplete_strip(
    frame: &mut Frame<'_>,
    composer_area: Rect,
    state: &AppStateSnapshot,
    hits: &mut HitRegions,
    t: &RatatuiTheme,
) {
    let items = completions(state.composer.text(), state.reasoning);
    let slots = (items.len().min(6) as u16).min(composer_area.y.saturating_sub(3));
    if slots == 0 || composer_area.width < 14 {
        return;
    }
    let selected = state.completion_index.min(items.len() - 1);
    let popup = Rect::new(
        composer_area.x + 1,
        composer_area.y - (slots + 2),
        composer_area.width.saturating_sub(2).min(98),
        slots + 2,
    );
    frame.render_widget(Clear, popup);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().fg(t.border))
        .style(t.surface_style())
        .title(Span::styled(
            format!(" Commands  {} ", menu::position(selected, items.len())),
            menu::accent(t),
        ));
    if popup.width >= 58 {
        block = block.title(
            Line::from(Span::styled(" Tab complete   Enter run ", menu::dim(t))).right_aligned(),
        );
    }
    let body = block.inner(popup);
    frame.render_widget(block, popup);
    for (row, i) in menu::window(items.len(), selected, slots).enumerate() {
        let rect = menu::at(body, row);
        hits.command_rows.push((rect, items[i].slash));
        command_row(
            frame,
            rect,
            items[i],
            state.composer.text(),
            selected == i,
            t,
        );
    }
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
            let t = theme;
            let body = menu::panel(
                frame,
                area,
                "Reasoning effort",
                "/effort",
                (78, choices.len().min(10) as u16 + 9),
                PICK,
                t,
            );
            let [top, list, hint] = Layout::vertical([
                Constraint::Length(2),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .areas(body);
            frame.render_widget(
                Line::from(vec![
                    Span::styled("Model   ", menu::dim(t)),
                    Span::styled(
                        state.model_label.as_deref().unwrap_or("None"),
                        menu::accent(t),
                    ),
                    Span::styled(format!("   ·   {}", state.effort_label), menu::dim(t)),
                ]),
                menu::at(top, 0),
            );
            let status = if *is_custom_unknown {
                "Unverified route. Custom settings may be ignored."
            } else {
                state.reasoning_status.label()
            };
            frame.render_widget(
                Line::from(status).style(Style::default().fg(if *is_custom_unknown {
                    t.warning
                } else {
                    t.muted
                })),
                menu::at(top, 1),
            );
            for (row, i) in menu::window(choices.len(), *selected, list.height).enumerate() {
                let v = choices[i];
                let rect = menu::at(list, row);
                let note = if v == "default" {
                    "Use the provider default".into()
                } else if *is_custom_unknown {
                    "Custom level".into()
                } else {
                    let effective = state.reasoning.display_for(v);
                    if effective == v {
                        String::new()
                    } else {
                        effective
                    }
                };
                menu::entry(
                    frame,
                    rect,
                    i == *selected,
                    vec![
                        Span::raw(format!("{v:14}")),
                        Span::styled(note, menu::dim(t)),
                    ],
                    t,
                );
                hits.modal_buttons.push((rect, i));
            }
            frame.render_widget(
                Line::from("/effort <tokens>   ·   /effort protocol <mode>").style(menu::dim(t)),
                hint,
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
        } => render_theme_studio(frame, area, *saved_id, *selected_idx, palettes, theme, hits),
        ModalState::RequestSize { report, scroll } => {
            render_request_size_modal(frame, area, report, *scroll, theme, hits)
        }
        ModalState::ContextInspector { report, scroll } => {
            render_context_inspector(frame, area, report, *scroll, theme, hits)
        }
        ModalState::FindingsDrawer { scan, selected_idx } => {
            render_findings_drawer(frame, area, scan, *selected_idx, theme, hits)
        }
        ModalState::CapabilitiesView { report, scroll } => {
            render_capabilities_modal(frame, area, report, *scroll, theme, hits)
        }
        ModalState::SessionPicker {
            sessions,
            selected_idx,
        } => render_session_picker(frame, area, sessions, *selected_idx, theme, hits),
        ModalState::ConfigDrawer {
            filter,
            searching,
            selected_idx,
        } => render_config_drawer(frame, area, state, filter, *searching, *selected_idx, hits),
        ModalState::DiffReview {
            changes,
            selected_idx,
            scroll,
        } => render_diff_review(frame, area, changes, *selected_idx, *scroll, theme, hits),
        ModalState::HelpDrawer { scroll } => render_help_drawer(frame, area, state, *scroll, hits),
        ModalState::None | ModalState::TrustDialog { .. } | ModalState::Approval { .. } => {}
    }
}

const PICK: menu::Keys = &[("↑↓", "Move"), ("Enter", "Apply"), ("Esc", "Close")];
const SCROLL: menu::Keys = &[("↑↓", "Scroll"), ("PgUp/PgDn", "Page"), ("Esc", "Close")];

fn render_permissions_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    selected: usize,
    grants: &[&str],
    state: &AppStateSnapshot,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let modes = [
        PermissionMode::ReadOnly,
        PermissionMode::Ask,
        PermissionMode::AllowEditsSession,
        PermissionMode::FullAccess,
    ];
    let body = menu::panel(
        frame,
        area,
        "Session permissions",
        "/permissions",
        (82, 15),
        PICK,
        t,
    );
    let [top, list, notes] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(3),
    ])
    .areas(body);
    let active = state.permission_mode;
    let grants = if grants.is_empty() {
        "none".to_owned()
    } else {
        grants.join(", ")
    };
    frame.render_widget(
        Line::from(vec![
            Span::styled("Active  ", menu::dim(t)),
            Span::styled(active.label(), menu::accent(t)),
        ]),
        menu::at(top, 0),
    );
    frame.render_widget(
        Line::from(format!("Tool grants · {grants}")).style(menu::dim(t)),
        menu::at(top, 1),
    );
    let y = usize::from(list.height > 4);
    for (row, i) in menu::window(4, selected, list.height).enumerate() {
        let m = modes[i];
        let locked = state.force_read_only && m != PermissionMode::ReadOnly;
        let rect = menu::at(list, y + row);
        let marker = if m == active { "● " } else { "  " };
        let label = if locked {
            format!("[locked] {}", m.label())
        } else {
            m.label().to_owned()
        };
        let mut parts = vec![
            Span::styled(marker, Style::default().fg(t.success)),
            Span::styled(
                if locked || body.width < 72 {
                    label
                } else {
                    menu::fit(&label, 26)
                },
                if locked {
                    menu::dim(t)
                } else {
                    Style::default().fg(t.fg)
                },
            ),
        ];
        if !locked && body.width >= 72 {
            parts.push(Span::styled(m.description(), menu::dim(t)))
        }
        menu::entry(frame, rect, i == selected, parts, t);
        hits.modal_buttons.push((rect, i));
    }
    menu::rule(frame, menu::at(notes, 0), t);
    let note = if state.force_read_only {
        "--trust-read-only locks this session to Read-only."
    } else if body.width < 72 {
        modes[selected.min(3)].description()
    } else {
        [
            "Inspects the workspace and disables ComputerUse.",
            "You can grant one tool at a time for this session.",
            "Write and Edit stay within the workspace.",
            "Shell commands can delete project files.",
        ][selected.min(3)]
    };
    frame.render_widget(
        Line::from(note).style(Style::default().fg(if state.force_read_only {
            t.warning
        } else {
            t.fg
        })),
        menu::at(notes, 1),
    );
    frame.render_widget(
        Line::from(if state.force_read_only || selected == 0 {
            "No edits, shell commands or ComputerUse."
        } else {
            "Resets tool grants. Computer actions still ask."
        })
        .style(menu::dim(t)),
        menu::at(notes, 2),
    );
}

fn render_command_palette(
    frame: &mut Frame<'_>,
    area: Rect,
    query: &str,
    selected_idx: usize,
    state: &AppStateSnapshot,
    hits: &mut HitRegions,
) {
    let t = &state.theme;
    let items = filter_palette_commands(query, state.reasoning);
    let selected = selected_idx.min(items.len().saturating_sub(1));
    let body = menu::panel(
        frame,
        area,
        "Command Palette",
        &menu::position(selected, items.len()),
        (106, 25),
        &[
            ("↑↓", "Move"),
            ("Enter", "Run"),
            ("PgUp/PgDn", "Page"),
            ("Esc", "Close"),
        ],
        t,
    );
    let [search, line, list, preview] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(if body.height > 7 { 3 } else { 0 }),
    ])
    .areas(body);
    menu::search(
        frame,
        search,
        query,
        "Search commands, aliases or groups",
        if query.is_empty() {
            "Ctrl+P"
        } else {
            "Ctrl+U clear"
        },
        t,
    );
    menu::rule(frame, line, t);
    for (row, i) in menu::window(items.len(), selected, list.height).enumerate() {
        let rect = menu::at(list, row);
        hits.command_rows.push((rect, items[i].slash));
        command_row(frame, rect, items[i], query, i == selected, t);
    }
    if let Some(cmd) = items.get(selected) {
        menu::rule(frame, menu::at(preview, 0), t);
        let usage = format!("{} {}", cmd.slash, cmd.arguments);
        let category = cmd.category;
        let available = (preview.width as usize).saturating_sub(category.width() + 1);
        frame.render_widget(
            Line::from(vec![
                Span::styled(menu::fit(&usage, available), menu::accent(t)),
                Span::styled(format!(" {category}"), menu::dim(t)),
            ]),
            menu::at(preview, 1),
        );
        frame.render_widget(
            Line::from(if cmd.aliases.is_empty() {
                truncate_chars(cmd.label, body.width as usize)
            } else {
                truncate_chars(
                    &format!("Aliases   {}", cmd.aliases.join("   ")),
                    body.width as usize,
                )
            }),
            menu::at(preview, 2),
        );
    } else {
        menu::empty(
            frame,
            list,
            "No matching commands",
            "Try another word or press Ctrl+U to clear.",
            t,
        );
    }
}

fn render_theme_studio(
    frame: &mut Frame<'_>,
    area: Rect,
    saved: SoteriaPaletteId,
    selected: usize,
    palettes: &[SoteriaPaletteId],
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let body = menu::panel(
        frame,
        area,
        "Theme Studio",
        "Live preview",
        (68, 15),
        &[("↑↓", "Preview"), ("Enter", "Save"), ("Esc", "Revert")],
        t,
    );
    let [head, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(body);
    frame.render_widget(
        Line::from("Preview a palette across the terminal.").style(menu::dim(t)),
        menu::at(head, 0),
    );
    for (row, i) in menu::window(palettes.len(), selected, list.height).enumerate() {
        let id = palettes[i];
        let p = RatatuiTheme::from_palette(id, t.no_color);
        let mut parts = vec![Span::raw(menu::fit(&p.name, 16))];
        if list.width >= 44 && !t.no_color {
            for color in [p.bg, p.selection, p.accent, p.success, p.warning, p.error] {
                parts.push(Span::styled("██", Style::default().fg(color)));
                parts.push(Span::raw(" "));
            }
        }
        if id == saved {
            parts.push(Span::styled("  ● Saved", Style::default().fg(t.success)))
        }
        let rect = menu::at(list, row);
        menu::entry(frame, rect, i == selected, parts, t);
        hits.modal_buttons.push((rect, i));
    }
}

fn render_context_inspector(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::ContextAccountingReport,
    scroll: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = menu::panel(
        frame,
        area,
        "Context usage",
        "/context",
        (102, 26),
        SCROLL,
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
        "Use /compact to archive older messages.",
        Style::default().bg(theme.surface).fg(theme.muted),
    )));

    menu::document(frame, inner, lines, scroll, theme, hits);
}

fn render_findings_drawer(
    frame: &mut Frame<'_>,
    area: Rect,
    scan: &soteria_workbench::UnifiedScanResult,
    selected: usize,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let n = scan.findings.len();
    let body = menu::panel(
        frame,
        area,
        "Security findings",
        &menu::position(selected, n),
        (108, if n == 0 { 12 } else { 28 }),
        &[("↑↓", "Inspect"), ("Esc", "Close")],
        t,
    );
    let [summary, list, detail] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(if n == 0 { 0 } else { 6 }),
    ])
    .areas(body);
    let total = |name: &str| scan.counts_by_severity.get(name).copied().unwrap_or(0);
    frame.render_widget(
        Line::from(vec![
            Span::styled(
                format!(
                    "{} files   {} packages    ",
                    scan.files_scanned, scan.components_tracked
                ),
                menu::dim(t),
            ),
            Span::styled(
                format!("{} critical   ", total("CRITICAL")),
                Style::default().fg(t.error),
            ),
            Span::styled(
                format!("{} high   ", total("HIGH")),
                Style::default().fg(t.warning),
            ),
            Span::raw(format!("{} medium   {} low", total("MEDIUM"), total("LOW"))),
        ]),
        menu::at(summary, 0),
    );
    menu::rule(frame, menu::at(summary, 1), t);
    if n == 0 {
        menu::empty(
            frame,
            list,
            "No findings",
            "The selected checks returned no matches.",
            t,
        );
        return;
    }
    let location = |f: &soteria_core::workbench::Finding| match (&f.file, f.line) {
        (Some(file), Some(line)) => format!("{file}:{line}"),
        (Some(path), None) => path.clone(),
        _ => f.target.clone(),
    };
    for (row, i) in menu::window(n, selected, list.height).enumerate() {
        let f = &scan.findings[i];
        let color = match f.severity {
            FindingSeverity::Critical | FindingSeverity::High => t.error,
            FindingSeverity::Medium => t.warning,
            _ => t.muted,
        };
        let rect = menu::at(list, row);
        let w = list.width as usize;
        let file = if w >= 62 { w / 3 } else { 0 };
        menu::entry(
            frame,
            rect,
            selected == i,
            vec![
                Span::styled(
                    format!("{:10}", format!("{:?}", f.severity)),
                    Style::default().fg(color),
                ),
                Span::raw(menu::fit(&f.title, w.saturating_sub(file + 14))),
                Span::styled(format!(" {}", menu::tail(&location(f), file)), menu::dim(t)),
            ],
            t,
        );
        hits.modal_buttons.push((rect, i));
    }
    if let Some(f) = scan.findings.get(selected) {
        menu::rule(frame, menu::at(detail, 0), t);
        let mut lines = vec![
            Line::from(Span::styled(location(f), menu::accent(t))),
            Line::from(format!(
                "{}   ·   {}   ·   {:?}",
                f.rule, f.scanner, f.confidence
            )),
        ];
        if let Some(value) = &f.masked_value {
            lines.push(Line::from(Span::styled(
                format!("Match  {value}"),
                Style::default().fg(t.warning),
            )))
        }
        if let Some(rem) = &f.remediation {
            lines.push(Line::from(Span::styled(
                format!("Fix  {rem}"),
                Style::default().fg(t.success),
            )))
        }
        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }),
            detail
                .offset(ratatui::layout::Offset { x: 0, y: 1 })
                .intersection(detail),
        );
    }
}

fn render_request_size_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::RequestSizeReport,
    scroll: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = menu::panel(
        frame,
        area,
        "Request size",
        "/request-size",
        (104, 31),
        SCROLL,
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

    lines.push(Line::from(Span::styled(
        "Use /compact to archive older tool outputs.",
        menu::dim(theme),
    )));
    menu::document(frame, inner, lines, scroll, theme, hits);
}

fn render_capabilities_modal(
    frame: &mut Frame<'_>,
    area: Rect,
    report: &soteria_workbench::HostCapabilityReport,
    scroll: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = menu::panel(
        frame,
        area,
        "Capabilities",
        "/capabilities",
        (106, 32),
        SCROLL,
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
        "Dependencies found on PATH · availability untested",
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
            "Platform limitations",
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

    menu::document(frame, inner, lines, scroll, theme, hits);
}

fn render_session_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    sessions: &[soteria_storage::SessionRecord],
    selected: usize,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let n = sessions.len();
    let inner = menu::panel(
        frame,
        area,
        "Resume session",
        &menu::position(selected, n),
        (100, n.clamp(4, 14) as u16 + 9),
        &[("↑↓", "Move"), ("Enter", "Resume"), ("Esc", "Close")],
        t,
    );
    if n == 0 {
        menu::empty(
            frame,
            inner,
            "No saved sessions",
            "Start a conversation to see it here.",
            t,
        );
        return;
    }
    let [head, list, detail] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(3),
    ])
    .areas(inner);
    let name_w = (list.width as usize).saturating_sub(22);
    frame.render_widget(
        Line::from(format!(
            "   {}   Updated",
            menu::fit("Conversation", name_w)
        ))
        .style(menu::dim(t)),
        head,
    );
    for (row, i) in menu::window(n, selected, list.height).enumerate() {
        let s = &sessions[i];
        let short = s.id.chars().take(8).collect::<String>();
        let mut title = s
            .title
            .as_deref()
            .filter(|v| !v.is_empty())
            .unwrap_or(&short)
            .to_owned();
        if let Some(tag) = &s.tag {
            title.push_str(&format!("  ·  {tag}"))
        }
        let date = s
            .updated_at
            .chars()
            .take(16)
            .collect::<String>()
            .replace('T', " ");
        let rect = menu::at(list, row);
        menu::entry(
            frame,
            rect,
            i == selected,
            vec![
                Span::raw(menu::fit(&title, name_w)),
                Span::styled(format!("   {date}"), menu::dim(t)),
            ],
            t,
        );
        hits.modal_buttons.push((rect, i));
    }
    if let Some(s) = sessions.get(selected) {
        menu::rule(frame, menu::at(detail, 0), t);
        frame.render_widget(
            Line::from(menu::tail(&s.cwd, inner.width as usize)).style(menu::accent(t)),
            menu::at(detail, 1),
        );
        frame.render_widget(
            Line::from(format!(
                "{}   ·   {}   ·   {}",
                s.model.as_deref().unwrap_or("Local"),
                s.trust_mode,
                s.id
            ))
            .style(menu::dim(t)),
            menu::at(detail, 2),
        );
    }
}

pub(crate) fn config_entries(
    state: &AppStateSnapshot,
    filter: &str,
) -> Vec<(&'static str, String)> {
    let q = filter.to_lowercase();
    [
        ("theme", state.theme.name.clone()),
        (
            "provider",
            state
                .provider_label
                .clone()
                .unwrap_or_else(|| "None".into()),
        ),
        (
            "model",
            state.model_label.clone().unwrap_or_else(|| "Local".into()),
        ),
        ("effort", state.effort_label.clone()),
        ("permissions", state.permission_mode.label().into()),
        ("expand_details", state.expand_details.to_string()),
        ("workspace", state.cwd_display.clone()),
    ]
    .into_iter()
    .filter(|(k, v)| k.contains(&q) || v.to_lowercase().contains(&q))
    .collect()
}

fn render_config_drawer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    filter: &str,
    searching: bool,
    selected: usize,
    hits: &mut HitRegions,
) {
    let t = &state.theme;
    let entries = config_entries(state, filter);
    let inner = menu::panel(
        frame,
        area,
        "Configuration",
        "/config",
        (84, 14),
        &[
            ("↑↓", "Move"),
            ("/", "Filter"),
            ("Esc", if searching { "Clear" } else { "Close" }),
        ],
        t,
    );
    let [search, rule, list] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(inner);
    if searching {
        menu::search(frame, search, filter, "Filter settings", "", t)
    } else {
        frame.render_widget(
            Line::from("Current session   ·   Press / to filter settings").style(menu::dim(t)),
            search,
        );
    }
    menu::rule(frame, rule, t);
    if entries.is_empty() {
        menu::empty(
            frame,
            list,
            "No matching settings",
            "Press Esc to clear the filter.",
            t,
        );
    }
    for (row, i) in menu::window(entries.len(), selected, list.height).enumerate() {
        let (k, v) = &entries[i];
        let rect = menu::at(list, row);
        let w = list.width.saturating_sub(22) as usize;
        let mut parts = menu::matched(k, filter, 19, t);
        parts.push(Span::styled(
            menu::tail(v, w),
            if i == selected {
                menu::accent(t)
            } else {
                menu::dim(t)
            },
        ));
        menu::entry(frame, rect, selected == i, parts, t);
        hits.modal_buttons.push((rect, i));
    }
}

fn render_diff_review(
    frame: &mut Frame<'_>,
    area: Rect,
    changes: &[soteria_core::workbench::FileChangeRecord],
    selected_idx: usize,
    scroll: usize,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = menu::panel(
        frame,
        area,
        "Diff Review",
        &menu::position(selected_idx, changes.len()),
        (116, if changes.is_empty() { 11 } else { 35 }),
        &[
            ("↑↓", "File"),
            ("PgUp/PgDn", "Scroll diff"),
            ("Esc", "Close"),
        ],
        theme,
    );
    if changes.is_empty() {
        menu::empty(
            frame,
            inner,
            "No changes recorded",
            "File edits from this session appear here.",
            theme,
        );
        return;
    }
    let cap = (inner.height / 3).clamp(1, 8);
    let chunks = Layout::vertical([
        Constraint::Length((changes.len().min(cap as usize)) as u16),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .split(inner);
    for (row, i) in menu::window(changes.len(), selected_idx, chunks[0].height).enumerate() {
        let ch = &changes[i];
        let rect = menu::at(chunks[0], row);
        let plus = format!("  +{}", ch.insertions.unwrap_or(0));
        let minus = format!("  -{}", ch.deletions.unwrap_or(0));
        let w = (rect.width as usize).saturating_sub(13 + plus.len() + minus.len());
        let name = menu::tail(&ch.path, w);
        menu::entry(
            frame,
            rect,
            i == selected_idx,
            vec![
                Span::styled(
                    menu::fit(&format!("{:?}", ch.operation), 10),
                    menu::dim(theme),
                ),
                Span::raw(menu::fit(&name, w)),
                Span::styled(plus, Style::default().fg(theme.success)),
                Span::styled(minus, Style::default().fg(theme.error)),
            ],
            theme,
        );
        hits.modal_buttons.push((rect, i));
    }
    menu::rule(frame, chunks[1], theme);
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
    menu::document(frame, chunks[2], diff_lines, scroll, theme, hits);
}

fn render_help_drawer(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &AppStateSnapshot,
    scroll: usize,
    hits: &mut HitRegions,
) {
    let t = &state.theme;
    let body = menu::panel(frame, area, "Soteria Help", "/help", (102, 31), SCROLL, t);
    let mut lines = vec![Line::from(Span::styled(
        "Keyboard shortcuts",
        menu::accent(t),
    ))];
    for (binding, action) in [
        ("Ctrl+P", "Search commands"),
        ("Ctrl+O", "Toggle tool and reasoning views"),
        ("Shift+Enter / Ctrl+J", "Insert a new line"),
        ("Alt+← / →", "Move by word"),
        ("Ctrl+W", "Delete a word"),
        ("Enter during a turn", "Queue another prompt"),
        ("Ctrl+Enter", "Steer the active turn"),
        ("Ctrl+X", "Clear queued prompts"),
        ("Esc", "Close a menu or interrupt a turn"),
    ] {
        lines.push(Line::from(vec![
            Span::styled(format!("  {binding:<23}"), menu::dim(t)),
            Span::raw(action),
        ]));
    }
    let mut groups = Vec::new();
    for cmd in COMMANDS.iter().filter(|c| c.available(state.reasoning)) {
        if !groups.contains(&cmd.category) {
            groups.push(cmd.category)
        }
    }
    for group in groups {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(group, menu::accent(t))));
        for c in COMMANDS
            .iter()
            .filter(|c| c.available(state.reasoning) && c.category == group)
        {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:17}", c.slash),
                    Style::default().fg(t.fg).add_modifier(Modifier::BOLD),
                ),
                Span::styled(c.label, menu::dim(t)),
            ]));
            if !c.arguments.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("                   {}", c.arguments),
                    menu::dim(t),
                )));
            }
        }
    }
    menu::document(frame, body, lines, scroll, t, hits);
}
