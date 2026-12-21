//! Searchable, metadata-aware model selector distinguishing chat vs specialized models
//! and exposing truthful reasoning support status.

use crate::app::{AppStateSnapshot, HitRegions, ModalState, ModelDiscoveryOutcome, TranscriptItem};
use crate::menu;
use crate::theme::RatatuiTheme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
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

    const FILTERS: [Option<CatalogFilter>; 12] = {
        use CatalogFilter::*;
        use ModelCategory::*;
        [
            None,
            Some(Category(Chat)),
            Some(Reasoning),
            Some(Vision),
            Some(Tools),
            Some(Category(Embedding)),
            Some(Category(Rerank)),
            Some(Category(Image)),
            Some(Category(Video)),
            Some(Category(Audio)),
            Some(Category(Safety)),
            Some(Category(Unknown)),
        ]
    };

    pub fn cycle_category_filter(&mut self) {
        self.cycle(false);
    }
    fn cycle(&mut self, back: bool) {
        let current = Self::FILTERS
            .iter()
            .position(|v| *v == self.category_filter)
            .unwrap_or(0);
        let n = Self::FILTERS.len();
        self.category_filter = Self::FILTERS[(current + if back { n - 1 } else { 1 }) % n];
        self.selected = 0;
    }

    pub(crate) fn load_catalog(&mut self, models: Vec<DiscoveredModel>, active: Option<&str>) {
        self.models = models;
        self.status.clear();
        self.selected = self
            .matches()
            .iter()
            .position(|model| Some(model.id.as_str()) == active)
            .unwrap_or(0);
    }

    pub(crate) fn scroll(&mut self, down: bool) {
        self.selected = menu::scroll(self.selected, self.matches().len(), down);
    }
}

pub fn refresh(state: &mut AppStateSnapshot, session: &RuntimeSession) {
    if let Some(job) = state.model_discovery.take() {
        job.abort();
    }
    let session = session.clone();
    let mut next = ModelPicker {
        status: "Loading provider catalog…".into(),
        ..Default::default()
    };
    if let ModalState::ModelPicker(old) = &state.modal {
        next.query = old.query.clone();
        next.category_filter = old.category_filter;
    }
    state.modal = ModalState::ModelPicker(next);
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
        KeyCode::BackTab => picker.cycle(true),
        KeyCode::Home => picker.selected = 0,
        KeyCode::End => picker.selected = count.saturating_sub(1),
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            picker.query.clear();
            picker.selected = 0;
        }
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

fn context(c: Option<u64>) -> String {
    match c {
        Some(c) if c >= 1_000_000 => format!("{:.1}M", c as f64 / 1_000_000.0),
        Some(c) if c >= 1_000 => format!("{}k", c / 1_000),
        Some(c) => c.to_string(),
        None => "—".into(),
    }
}

fn support(status: ReasoningSupportStatus) -> &'static str {
    match status {
        ReasoningSupportStatus::Supported => "Yes",
        ReasoningSupportStatus::Unsupported => "No",
        ReasoningSupportStatus::ProviderControlled => "Provider",
        ReasoningSupportStatus::Unknown => "Unknown",
    }
}

fn ability(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "—",
    }
}

fn filters(
    frame: &mut Frame<'_>,
    area: Rect,
    current: Option<CatalogFilter>,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let current = ModelPicker::FILTERS
        .iter()
        .position(|v| *v == current)
        .unwrap_or(0);
    let labels: Vec<_> = ModelPicker::FILTERS
        .iter()
        .map(|v| v.map(CatalogFilter::label).unwrap_or("all"))
        .collect();
    let mut start = 0;
    let width = area.width as usize;
    // Keep whole tabs on screen and always expose the selected filter.
    while start < current
        && labels[start..=current]
            .iter()
            .map(|s| s.len() + 2)
            .sum::<usize>()
            + 4
            > width
    {
        start += 1;
    }
    let mut spans = Vec::new();
    if start != 0 {
        spans.push(Span::styled("‹ ", menu::dim(t)))
    }
    let mut space = width.saturating_sub(spans.len() * 2);
    for (i, label) in labels.iter().enumerate().skip(start) {
        if space < label.len() + 2 + if i + 1 < labels.len() { 2 } else { 0 } && i > current {
            spans.push(Span::styled(" ›", menu::dim(t)));
            break;
        }
        let style = if i == current {
            t.selection_style()
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            menu::dim(t)
        };
        if space >= label.len() + 2 {
            let rect = Rect::new(
                area.x + (width - space) as u16,
                area.y,
                (label.len() + 2) as u16,
                1,
            );
            hits.model_tabs.push((rect, ModelPicker::FILTERS[i]));
        }
        spans.push(Span::styled(format!(" {label} "), style));
        space = space.saturating_sub(label.len() + 2);
    }
    frame.render_widget(Line::from(spans), area);
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    picker: &ModelPicker,
    state: &AppStateSnapshot,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let models = picker.matches();
    let count = models.len();
    let selected = picker.selected.min(count.saturating_sub(1));
    let custom = count == 0 && !picker.query.trim().is_empty();
    let info = menu::position(selected, count);
    let provider = state.provider_label.as_deref().unwrap_or("No provider");
    let body = menu::panel(
        frame,
        area,
        "Model Catalog",
        &info,
        (114, (picker.models.len().min(18) as u16 + 12).max(16)),
        &[
            ("↑↓", "Move"),
            ("Enter", if custom { "Use ID" } else { "Select" }),
            ("Tab", "Filter"),
            ("Ctrl+R", "Reload"),
            ("Esc", "Close"),
        ],
        t,
    );
    let [top, tabs, heading, items, detail] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(body.height > 6)),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(if body.height > 8 { 4 } else { 1 }),
    ])
    .areas(body);
    let tag = if tabs.height == 0 {
        picker
            .category_filter
            .map(CatalogFilter::label)
            .unwrap_or("all")
    } else {
        provider
    };
    menu::search(
        frame,
        top,
        &picker.query,
        "Search by model, type or capability",
        tag,
        t,
    );
    if tabs.height > 0 {
        filters(frame, tabs, picker.category_filter, t, hits)
    }
    if count == 0 {
        let (message, tip) = if custom {
            (
                "Use a custom model ID",
                "Enter selects the typed ID. Ctrl+U clears the search.",
            )
        } else if state.model_discovery.is_some() {
            (
                "Loading models…",
                "You can type a model ID while discovery runs.",
            )
        } else if !picker.models.is_empty() {
            (
                "No models in this filter",
                "Use Tab or Shift+Tab to change the filter.",
            )
        } else if !picker.status.is_empty() {
            (
                "Catalog unavailable",
                "Check /provider or use Ctrl+R to retry.",
            )
        } else {
            ("No models returned", "Type an ID or check /provider.")
        };
        menu::empty(frame, items, message, tip, t);
    }
    let w = items.width as usize;
    let caps = w >= 72;
    let reasoning = w >= 60;
    let category = w >= 42;
    let context_width = if w >= 32 { 8 } else { 0 };
    let id_width = w.saturating_sub(
        5 + context_width
            + 10 * usize::from(category)
            + 16 * usize::from(caps)
            + 11 * usize::from(reasoning),
    );
    if count > 0 {
        let mut headers = format!("     {:id_width$}", "MODEL");
        if context_width > 0 {
            headers.push_str("    CTX ")
        }
        if category {
            headers.push_str("  TYPE    ")
        }
        if caps {
            headers.push_str("  VISION  TOOLS ")
        }
        if reasoning {
            headers.push_str("  REASONING")
        }
        frame.render_widget(Line::from(headers).style(menu::dim(t)), heading);
    }
    for (row, i) in menu::window(count, selected, items.height).enumerate() {
        let m = models[i];
        let active = state.model_label.as_deref() == Some(m.id.as_str());
        let rect = menu::at(items, row);
        hits.modal_buttons.push((rect, i));
        let mut fields = vec![Span::styled(
            if active { "● " } else { "  " },
            Style::default().fg(t.success),
        )];
        fields.extend(menu::matched(&m.id, &picker.query, id_width, t));
        if context_width > 0 {
            fields.push(Span::styled(
                format!("{:>7} ", context(m.context_window)),
                menu::dim(t),
            ))
        }
        if category {
            fields.push(Span::styled(
                format!("  {:8}", m.category.label()),
                menu::dim(t),
            ))
        }
        if caps {
            for v in [m.capabilities.vision, m.capabilities.tools] {
                fields.push(Span::styled(
                    format!("  {:6}", ability(v)),
                    if v == Some(true) {
                        Style::default().fg(t.fg)
                    } else {
                        menu::dim(t)
                    },
                ));
            }
        }
        if reasoning {
            fields.push(Span::styled(
                format!("  {}", support(m.reasoning_support)),
                menu::dim(t),
            ))
        }
        menu::entry(frame, rect, i == selected, fields, t);
    }
    let mut lines = vec![];
    if let Some(m) = models.get(selected) {
        lines.push(Line::from(vec![
            Span::styled("Selected  ", menu::dim(t)),
            Span::styled(&m.id, menu::accent(t)),
        ]));
        let text = if caps {
            format!(
                "{} context   ·   {}   ·   {}   ·   — unknown",
                m.context_window
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into()),
                m.category.label(),
                m.metadata_source
            )
        } else {
            format!(
                "{}   Vision {}   Tools {}   Reasoning {}",
                m.category.label(),
                ability(m.capabilities.vision),
                ability(m.capabilities.tools),
                support(m.reasoning_support)
            )
        };
        lines.push(Line::from(text));
    } else if !picker.status.is_empty() && picker.models.is_empty() {
        lines.push(Line::from(Span::styled(
            picker.status.clone(),
            Style::default().fg(t.warning),
        )));
    } else if custom {
        lines.push(Line::from(Span::styled(
            "Custom IDs are unverified.",
            Style::default().fg(t.warning),
        )));
    }
    lines.push(Line::from(vec![
        Span::styled("● Active  ", Style::default().fg(t.success)),
        Span::raw(state.model_label.as_deref().unwrap_or("None")),
    ]));
    let [rule, details] = Layout::vertical([
        Constraint::Length(u16::from(detail.height > 1)),
        Constraint::Min(1),
    ])
    .areas(detail);
    menu::rule(frame, rule, t);
    frame.render_widget(Paragraph::new(lines).style(t.surface_style()), details);
}
