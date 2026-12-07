//! Searchable, metadata-aware model selector distinguishing chat vs specialized models
//! and exposing truthful reasoning support status.

use crate::app::{AppStateSnapshot, HitRegions, ModalState, ModelDiscoveryOutcome, TranscriptItem};
use crate::overlays::overlay_frame;
use crate::theme::RatatuiTheme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::Paragraph,
};
use soteria_providers::{DiscoveredModel, ModelCategory, ReasoningSupportStatus};
use soteria_runtime::RuntimeSession;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogFilter {
    Category(ModelCategory),
    Reasoning,
    Vision,
    Tools,
}

impl CatalogFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::Category(cat) => cat.label(),
            Self::Reasoning => "reasoning",
            Self::Vision => "vision",
            Self::Tools => "tools",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ModelPicker {
    pub models: Vec<DiscoveredModel>,
    pub query: String,
    pub selected: usize,
    pub status: String,
    pub category_filter: Option<CatalogFilter>,
}

impl ModelPicker {
    fn matches(&self) -> Vec<&DiscoveredModel> {
        let query = self.query.to_lowercase();
        self.models
            .iter()
            .filter(|m| {
                let filter_ok = match self.category_filter {
                    None => true,
                    Some(CatalogFilter::Category(cat)) => m.category == cat,
                    Some(CatalogFilter::Reasoning) => {
                        m.capabilities.reasoning == Some(true)
                            || matches!(m.reasoning_support, ReasoningSupportStatus::Supported)
                    }
                    Some(CatalogFilter::Vision) => m.capabilities.vision == Some(true),
                    Some(CatalogFilter::Tools) => m.capabilities.tools == Some(true),
                };
                filter_ok
                    && (query.is_empty()
                        || m.id.to_lowercase().contains(&query)
                        || m.category.label().contains(&query)
                        || m.capabilities.badges().iter().any(|b| b.contains(&query)))
            })
            .collect()
    }

    pub fn cycle_category_filter(&mut self) {
        use CatalogFilter::*;
        use ModelCategory::*;
        self.category_filter = match self.category_filter {
            None => Some(Category(Chat)),
            Some(Category(Chat)) => Some(Reasoning),
            Some(Reasoning) => Some(Vision),
            Some(Vision) => Some(Tools),
            Some(Tools) => Some(Category(Embedding)),
            Some(Category(Embedding)) => Some(Category(Rerank)),
            Some(Category(Rerank)) => Some(Category(Image)),
            Some(Category(Image)) => Some(Category(Video)),
            Some(Category(Video)) => Some(Category(Safety)),
            Some(Category(Safety)) => Some(Category(Unknown)),
            Some(_) => None,
        };
        self.selected = 0;
    }
}

pub fn refresh(state: &mut AppStateSnapshot, session: &RuntimeSession) {
    if let Some(job) = state.model_discovery.take() {
        job.abort();
    }
    let session = session.clone();
    state.modal = ModalState::ModelPicker(ModelPicker {
        status: "Loading provider catalog…".into(),
        ..Default::default()
    });
    state.model_discovery = Some(tokio::spawn(async move {
        ModelDiscoveryOutcome::Catalog(session.available_model_catalog().await)
    }));
}

pub fn activate(state: &mut AppStateSnapshot, session: &RuntimeSession, model: &str) {
    match session.select_model(model) {
        Ok(model) => {
            state.model_label = Some(model.clone());
            state.reasoning = session.reasoning_capability();
            state.reasoning_status = session.reasoning_support_status();
            state.effort_label = session.effort_status_label();
            state.last_tokens = None;
            state.transcript.push(TranscriptItem::SystemNotice {
                text: format!("Selected model {model}"),
                is_error: false,
            });
        }
        Err(text) => state.transcript.push(TranscriptItem::SystemNotice {
            text,
            is_error: true,
        }),
    }
    state.modal = ModalState::None;
}

pub fn key(state: &mut AppStateSnapshot, session: &RuntimeSession, key: KeyEvent) {
    let ModalState::ModelPicker(picker) = &mut state.modal else {
        return;
    };
    let count = picker.matches().len();
    match key.code {
        KeyCode::Esc => state.modal = ModalState::None,
        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            refresh(state, session)
        }
        KeyCode::Tab => picker.cycle_category_filter(),
        KeyCode::Down if count > 0 => picker.selected = (picker.selected + 1) % count,
        KeyCode::Up if count > 0 => picker.selected = (picker.selected + count - 1) % count,
        KeyCode::PageDown if count > 0 => picker.selected = (picker.selected + 8).min(count - 1),
        KeyCode::PageUp if count > 0 => picker.selected = picker.selected.saturating_sub(8),
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            picker.query.push(c);
            picker.selected = 0;
        }
        KeyCode::Backspace => {
            picker.query.pop();
            picker.selected = 0;
        }
        KeyCode::Enter => {
            if let Some(model) = picker.matches().get(picker.selected).map(|m| m.id.clone()) {
                activate(state, session, &model);
            } else if !picker.query.trim().is_empty() {
                let custom = picker.query.trim().to_string();
                activate(state, session, &custom);
            }
        }
        _ => {}
    }
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    picker: &ModelPicker,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = overlay_frame(frame, area, "Model Catalog (/model)", 110, 32, theme);
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(4),
            Constraint::Length(1),
        ])
        .split(inner);

    let provider_name = state.provider_label.as_deref().unwrap_or("unconfigured");
    let active_model = state.model_label.as_deref().unwrap_or("none");
    let filter_badge = picker.category_filter.map(|c| c.label()).unwrap_or("all");

    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                "Provider: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                provider_name.to_string(),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "   Active: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                active_model.to_string(),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.success)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                "Search: ",
                Style::default().bg(theme.surface).fg(theme.muted),
            ),
            Span::styled(
                if picker.query.is_empty() {
                    "(type model id or category…)"
                } else {
                    picker.query.as_str()
                },
                Style::default()
                    .bg(theme.surface)
                    .fg(if picker.query.is_empty() {
                        theme.muted
                    } else {
                        theme.fg
                    }),
            ),
            Span::styled(
                format!("   [Tab filter: {filter_badge}]"),
                Style::default().bg(theme.surface).fg(theme.accent),
            ),
        ]),
        Line::from(Span::styled(
            picker.status.clone(),
            Style::default().bg(theme.surface).fg(theme.muted),
        )),
        Line::from(Span::styled(
            "─".repeat(rows[0].width as usize),
            Style::default().bg(theme.surface).fg(theme.border),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).style(theme.surface_style()),
        rows[0],
    );

    let models = picker.matches();
    let total_rows = usize::from(rows[1].height).max(2);
    // Reserve 1 top row for column headers, plus 1 bottom row when list scrolls.
    let mut data_slots = total_rows.saturating_sub(1).max(1);
    let has_scroll_footer = models.len() > data_slots && total_rows >= 3;
    if has_scroll_footer {
        data_slots = data_slots.saturating_sub(1).max(1);
    }
    let start = (picker.selected + 1)
        .saturating_sub(data_slots)
        .min(models.len().saturating_sub(data_slots));
    let mut list_lines = Vec::new();
    // Reserve: 2 (marker) + 1 + 6 (ctx) + 1 + 14 (category+badges) + 1 + 15 (reason status) = 40 cols.
    let id_col_w = rows[1].width.saturating_sub(41).max(14) as usize;

    list_lines.push(Line::from(vec![
        Span::styled("  ", Style::default().bg(theme.surface).fg(theme.muted)),
        Span::styled(
            format!("{:<id_col_w$}", "MODEL"),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {:>6}", "CTX"),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {:<14}", "TYPE / CAPS"),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {:<15}", "REASONING"),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let mut rendered_count = 0usize;
    for (idx, model) in models.iter().enumerate().skip(start).take(data_slots) {
        let sel = idx == picker.selected;
        let is_active = state.model_label.as_deref() == Some(model.id.as_str());
        let bg = if sel { theme.selection } else { theme.surface };
        let marker = if is_active {
            "●"
        } else if sel {
            "›"
        } else {
            " "
        };
        let cat_col = match model.category {
            ModelCategory::Chat => theme.success,
            ModelCategory::Embedding | ModelCategory::Rerank => theme.warning,
            ModelCategory::Unknown => theme.muted,
            _ => theme.accent,
        };
        let reason_txt = match model.reasoning_support {
            ReasoningSupportStatus::Supported => "reason:yes",
            ReasoningSupportStatus::Unsupported => "reason:no",
            ReasoningSupportStatus::ProviderControlled => "reason:vendor",
            ReasoningSupportStatus::Unknown => "reason:unknown",
        };
        let reason_col = match model.reasoning_support {
            ReasoningSupportStatus::Supported => theme.success,
            ReasoningSupportStatus::Unsupported => theme.muted,
            _ => theme.warning,
        };
        let ctx_txt = match model.context_window {
            Some(c) if c >= 1_000_000 => format!("{:.1}M", c as f64 / 1_000_000.0),
            Some(c) if c >= 1_000 => format!("{}k", c / 1_000),
            Some(c) => format!("{c}"),
            None => "-".into(),
        };

        let row_y = rows[1].y + list_lines.len() as u16;
        hits.modal_buttons
            .push((Rect::new(rows[1].x, row_y, rows[1].width, 1), idx));

        let truncated_id = crate::render::truncate_chars(&model.id, id_col_w);
        let cap_badges = model.capabilities.badges().join(",");
        let cat_display = if cap_badges.is_empty() {
            model.category.label().to_string()
        } else {
            format!("{}:{}", model.category.label(), cap_badges)
        };
        list_lines.push(Line::from(vec![
            Span::styled(
                format!("{marker} "),
                Style::default().bg(bg).fg(if is_active {
                    theme.success
                } else {
                    theme.accent
                }),
            ),
            Span::styled(
                format!("{truncated_id:<id_col_w$}"),
                Style::default().bg(bg).fg(theme.fg),
            ),
            Span::styled(
                format!(" {:>6}", ctx_txt),
                Style::default().bg(bg).fg(theme.muted),
            ),
            Span::styled(
                format!(" {:<14}", crate::render::truncate_chars(&cat_display, 14)),
                Style::default().bg(bg).fg(cat_col),
            ),
            Span::styled(
                format!(" {:<15}", reason_txt),
                Style::default().bg(bg).fg(reason_col),
            ),
        ]));
        rendered_count += 1;
    }

    if has_scroll_footer && rendered_count > 0 {
        list_lines.push(Line::from(Span::styled(
            format!(
                "  Showing {}-{} of {}  (↑ {} above · ↓ {} below · PgUp/PgDn)",
                start + 1,
                start + rendered_count,
                models.len(),
                start,
                models.len().saturating_sub(start + rendered_count),
            ),
            Style::default().bg(theme.surface).fg(theme.muted),
        )));
    }

    if models.is_empty() {
        let msg = if picker.models.is_empty() {
            "No models loaded yet."
        } else if !picker.query.trim().is_empty() {
            "No catalog match — press Enter to select typed custom model ID."
        } else {
            "No matching models in this filter (Tab to switch filter)."
        };
        list_lines.push(Line::from(Span::styled(
            msg,
            Style::default().bg(theme.surface).fg(theme.muted),
        )));
    }
    frame.render_widget(
        Paragraph::new(Text::from(list_lines)).style(theme.surface_style()),
        rows[1],
    );

    frame.render_widget(
        Paragraph::new(
            "↑↓ select · Tab category · Enter apply/custom · Ctrl+R refresh · Esc close",
        )
        .style(Style::default().bg(theme.surface).fg(theme.muted)),
        rows[2],
    );
}
