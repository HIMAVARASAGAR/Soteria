use crate::app::{AppStateSnapshot, HitRegions, ModalState, TranscriptItem};
use crate::overlays::overlay_frame;
use crate::theme::RatatuiTheme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, layout::Rect, text::Line, widgets::Paragraph};
use soteria_runtime::RuntimeSession;

#[derive(Clone, Debug, Default)]
pub struct ModelPicker {
    pub models: Vec<String>,
    pub query: String,
    pub selected: usize,
    pub status: String,
}

impl ModelPicker {
    fn matches(&self) -> Vec<&String> {
        let query = self.query.to_lowercase();
        self.models
            .iter()
            .filter(|model| model.to_lowercase().contains(&query))
            .collect()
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
    state.model_discovery = Some(tokio::spawn(
        async move { session.available_models().await },
    ));
}

pub fn activate(state: &mut AppStateSnapshot, session: &RuntimeSession, model: &str) {
    match session.select_model(model) {
        Ok(model) => {
            state.model_label = Some(model.clone());
            state.reasoning = session.reasoning_capability();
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
        KeyCode::Down if count > 0 => picker.selected = (picker.selected + 1) % count,
        KeyCode::Up if count > 0 => picker.selected = (picker.selected + count - 1) % count,
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            picker.query.push(c);
            picker.selected = 0;
        }
        KeyCode::Backspace => {
            picker.query.pop();
            picker.selected = 0;
        }
        KeyCode::Enter => {
            if let Some(model) = picker.matches().get(picker.selected).map(|m| (*m).clone()) {
                activate(state, session, &model);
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
    let inner = overlay_frame(frame, area, "Select model", 84, 20, theme);
    let models = picker.matches();
    let mut lines = vec![
        Line::from(format!(
            "{}   Current: {}",
            state.provider_label.as_deref().unwrap_or("Provider"),
            state.model_label.as_deref().unwrap_or("none")
        )),
        Line::from(format!("Filter: {}", picker.query)),
        Line::from(picker.status.clone()),
    ];
    let height = usize::from(inner.height.saturating_sub(4));
    let start = (picker.selected + 1).saturating_sub(height);
    for (idx, model) in models.iter().enumerate().skip(start).take(height) {
        let sel = idx == picker.selected;
        hits.modal_buttons.push((
            Rect::new(inner.x, inner.y + lines.len() as u16, inner.width, 1),
            idx,
        ));
        lines.push(
            Line::from(format!("{} {model}", if sel { "›" } else { " " })).style(if sel {
                ratatui::style::Style::default()
                    .bg(theme.selection)
                    .fg(theme.fg)
            } else {
                theme.surface_style()
            }),
        );
    }
    if models.is_empty() && !picker.models.is_empty() {
        lines.push(Line::from("No matching models"));
    }
    lines.push(Line::from(
        "↑↓ select · Enter apply · Ctrl+R refresh · Esc close",
    ));
    frame.render_widget(Paragraph::new(lines).style(theme.surface_style()), inner);
}
