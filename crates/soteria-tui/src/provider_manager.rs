use crate::app::{AppStateSnapshot, HitRegions, ModalState, ModelDiscoveryOutcome, TranscriptItem};
use crate::{RatatuiTheme, overlays::overlay_frame};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Frame, layout::Rect, text::Line, widgets::Paragraph};
use soteria_runtime::{RuntimeSession, profiles};
use soteria_storage::ProviderProfile;

#[derive(Clone, Default)]
struct Secret(String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[credential]")
    }
}

#[derive(Clone, Debug)]
enum Page {
    List,
    Routes,
    Form {
        draft: ProviderProfile,
        field: usize,
        key: Secret,
    },
    ConfirmRemove(ProviderProfile),
}

#[derive(Clone, Debug)]
pub struct Manager {
    profiles: Vec<ProviderProfile>,
    active: Option<String>,
    page: Page,
    selected: usize,
    status: String,
    pub probing: bool,
}

impl Manager {
    fn load(session: &RuntimeSession) -> Result<Self, String> {
        let db = session.storage();
        Ok(Self {
            profiles: db.profiles().map_err(|e| e.to_string())?,
            active: db
                .profile_assignment(&session.session_id)
                .map_err(|e| e.to_string())?
                .flatten(),
            page: Page::List,
            selected: 0,
            status: profiles::cleanup_credentials(db).err().unwrap_or_default(),
            probing: false,
        })
    }

    pub fn finish_probe(&mut self, result: Result<Vec<String>, String>) {
        if self.probing {
            self.status = match result {
                Ok(ids) => format!("Catalog reachable · {} models returned", ids.len()),
                Err(e) => e,
            };
            self.probing = false;
        }
    }

    fn labels(&self) -> Vec<String> {
        match &self.page {
            Page::List => self
                .profiles
                .iter()
                .map(|p| {
                    format!(
                        "{}{} · {} · {}",
                        if Some(&p.id) == self.active.as_ref() {
                            "* "
                        } else {
                            ""
                        },
                        p.name,
                        p.provider,
                        p.model
                    )
                })
                .chain(std::iter::once("Add provider…".into()))
                .collect(),
            Page::Routes => profiles::ROUTES.iter().map(|r| r.id.to_owned()).collect(),
            Page::Form { draft, key, .. } => vec![
                format!("Name       {}", draft.name),
                format!("Endpoint   {}", draft.endpoint),
                format!("Model      {}", draft.model),
                format!(
                    "API key    {}",
                    if !key.0.is_empty() {
                        "••••••••"
                    } else if draft.credential == "environment" {
                        "(from provider environment)"
                    } else if draft.credential == "none" {
                        "(none)"
                    } else {
                        "(saved in Keychain)"
                    }
                ),
            ],
            Page::ConfirmRemove(p) => vec![
                format!("Remove provider profile {}?", p.name),
                "Cancel".into(),
                "Remove".into(),
            ],
        }
    }

    pub fn render(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        theme: &RatatuiTheme,
        hits: &mut HitRegions,
    ) {
        let (title, hint, selected) = match &self.page {
            Page::List => (
                "Provider profiles",
                "Enter activate · A add · E edit · T test · D remove · Esc close",
                self.selected,
            ),
            Page::Routes => (
                "Add provider",
                "↑↓ choose provider · Enter configure · Esc back",
                self.selected,
            ),
            Page::Form { field, .. } => (
                "Configure provider",
                "Tab or Enter next · Ctrl+U clear field · Enter on API key saves · Esc back",
                *field,
            ),
            Page::ConfirmRemove(_) => (
                "Remove provider",
                "↑↓ choose · Enter confirm · Esc back",
                self.selected + 1,
            ),
        };
        let inner = overlay_frame(frame, area, title, 90, 18, theme);
        let height = usize::from(inner.height.saturating_sub(3));
        let start = (selected + 1).saturating_sub(height);
        let mut lines = Vec::new();
        for (i, label) in self.labels().iter().enumerate().skip(start).take(height) {
            let sel = i == selected;
            hits.modal_buttons.push((
                Rect::new(inner.x, inner.y + lines.len() as u16, inner.width, 1),
                i,
            ));
            lines.push(
                Line::from(format!("{} {}", if sel { "›" } else { " " }, label)).style(if sel {
                    ratatui::style::Style::default()
                        .bg(theme.selection)
                        .fg(theme.fg)
                } else {
                    theme.surface_style()
                }),
            );
        }
        lines.push(Line::from(""));
        if !self.status.is_empty() {
            lines.push(Line::from(self.status.clone()));
        }
        lines.push(Line::from(hint));
        frame.render_widget(Paragraph::new(lines).style(theme.surface_style()), inner);
    }

    fn input(&mut self, session: &RuntimeSession, event: KeyEvent) -> Result<bool, String> {
        let code = event.code;
        if code == KeyCode::Esc {
            if matches!(self.page, Page::List) {
                return Ok(true);
            }
            self.page = Page::List;
            self.selected = 0;
            self.status.clear();
            return Ok(false);
        }
        match &mut self.page {
            Page::Form { draft, field, key } => {
                let value = match *field {
                    0 => &mut draft.name,
                    1 => &mut draft.endpoint,
                    2 => &mut draft.model,
                    _ => &mut key.0,
                };
                match code {
                    KeyCode::Char('u') if event.modifiers.contains(KeyModifiers::CONTROL) => {
                        value.clear()
                    }
                    KeyCode::Char(c)
                        if !event.modifiers.contains(KeyModifiers::CONTROL)
                            && !event.modifiers.contains(KeyModifiers::ALT)
                            && !event.modifiers.contains(KeyModifiers::SUPER)
                            && !c.is_control()
                            && value.len() + c.len_utf8() <= 4096 =>
                    {
                        value.push(c)
                    }
                    KeyCode::Backspace => {
                        value.pop();
                    }
                    KeyCode::Up | KeyCode::BackTab => *field = (*field + 3) % 4,
                    KeyCode::Down | KeyCode::Tab => *field = (*field + 1) % 4,
                    KeyCode::Enter if *field < 3 => *field += 1,
                    KeyCode::Enter => {
                        profiles::save(session, draft.clone(), Some(&key.0))?;
                        return Ok(true);
                    }
                    _ => {}
                }
            }
            Page::List | Page::Routes | Page::ConfirmRemove(_) => {
                let count = match self.page {
                    Page::List => self.profiles.len() + 1,
                    Page::Routes => profiles::ROUTES.len(),
                    _ => 2,
                };
                match code {
                    KeyCode::Up => self.selected = (self.selected + count - 1) % count,
                    KeyCode::Down | KeyCode::Tab => self.selected = (self.selected + 1) % count,
                    KeyCode::Char('a') if matches!(self.page, Page::List) => {
                        self.page = Page::Routes;
                        self.selected = 0;
                    }
                    KeyCode::Char('e' | 'd') if matches!(self.page, Page::List) => {
                        if let Some(p) = self.profiles.get(self.selected).cloned() {
                            self.page = if code == KeyCode::Char('e') {
                                Page::Form {
                                    draft: p,
                                    field: 0,
                                    key: Secret::default(),
                                }
                            } else {
                                Page::ConfirmRemove(p)
                            };
                            self.selected = 0;
                        }
                    }
                    KeyCode::Enter => match &self.page {
                        Page::List => {
                            if let Some(p) = self.profiles.get(self.selected) {
                                profiles::select(session, p)?;
                                return Ok(true);
                            } else {
                                self.page = Page::Routes;
                                self.selected = 0
                            }
                        }
                        Page::Routes => {
                            let draft = profiles::draft(profiles::ROUTES[self.selected].id)?;
                            self.page = Page::Form {
                                draft,
                                field: 0,
                                key: Secret::default(),
                            };
                        }
                        Page::ConfirmRemove(p) => {
                            if self.selected == 1 {
                                profiles::remove(session, p)?;
                            }
                            *self = Self::load(session)?;
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        Ok(false)
    }
}

pub fn open(state: &mut AppStateSnapshot, session: &RuntimeSession) {
    match Manager::load(session) {
        Ok(manager) => state.modal = ModalState::Providers(Box::new(manager)),
        Err(text) => state.transcript.push(TranscriptItem::SystemNotice {
            text,
            is_error: true,
        }),
    }
}

pub fn key(state: &mut AppStateSnapshot, session: &RuntimeSession, event: KeyEvent) {
    let ModalState::Providers(manager) = &mut state.modal else {
        return;
    };
    if manager.probing {
        if event.code == KeyCode::Esc {
            manager.probing = false;
            manager.status.clear();
            if let Some(job) = state.model_discovery.take() {
                job.abort();
            }
        }
        return;
    }
    if matches!(manager.page, Page::List)
        && event.code == KeyCode::Char('t')
        && let Some(p) = manager.profiles.get(manager.selected).cloned()
    {
        let db = session.storage().clone();
        manager.status = format!("Testing model catalog for {}… (Esc cancels)", p.name);
        manager.probing = true;
        state.model_discovery = Some(tokio::spawn(async move {
            ModelDiscoveryOutcome::Probe(profiles::probe(db, p).await)
        }));
        return;
    }
    match manager.input(session, event) {
        Ok(close) => {
            state.model_label = session.diagnostics().model;
            state.reasoning = session.reasoning_capability();
            state.reasoning_status = session.reasoning_support_status();
            state.effort_label = session.effort_status_label();
            state.provider_label = session.provider_label();
            if close {
                state.modal = ModalState::None;
            }
        }
        Err(e) => manager.status = e,
    }
}

pub fn click(state: &mut AppStateSnapshot, session: &RuntimeSession, index: usize) {
    let ModalState::Providers(manager) = &mut state.modal else {
        return;
    };
    match &mut manager.page {
        Page::Form { field, .. } => {
            *field = index;
            return;
        }
        Page::ConfirmRemove(_) if index == 0 => return,
        Page::ConfirmRemove(_) => manager.selected = index - 1,
        _ => manager.selected = index,
    }
    key(
        state,
        session,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
}

pub fn paste(state: &mut AppStateSnapshot, text: &str) {
    let ModalState::Providers(manager) = &mut state.modal else {
        return;
    };
    let Page::Form { draft, field, key } = &mut manager.page else {
        return;
    };
    let trim_edges = *field != 0;
    let value = match *field {
        0 => &mut draft.name,
        1 => &mut draft.endpoint,
        2 => &mut draft.model,
        _ => &mut key.0,
    };
    let cleaned = if trim_edges { text.trim() } else { text };
    for ch in cleaned.chars().filter(|c| !c.is_control()) {
        if value.len() + ch.len_utf8() > 4096 {
            break;
        }
        value.push(ch);
    }
}

#[cfg(test)]
impl Manager {
    pub(crate) fn test_form(route_id: &str, field: usize) -> Self {
        Self {
            profiles: Vec::new(),
            active: None,
            page: Page::Form {
                draft: profiles::draft(route_id).expect("valid route"),
                field,
                key: Secret::default(),
            },
            selected: 0,
            status: String::new(),
            probing: false,
        }
    }

    pub(crate) fn test_form_values(&self) -> (&ProviderProfile, &str, usize) {
        match &self.page {
            Page::Form { draft, field, key } => (draft, &key.0, *field),
            _ => panic!("expected form page"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::RatatuiTheme;
    use soteria_core::theme::SoteriaPaletteId;
    use soteria_providers::ReasoningSupportStatus;
    use soteria_security::trust::TrustMode;
    use std::collections::HashSet;

    fn state_with_manager(manager: Manager) -> AppStateSnapshot {
        AppStateSnapshot {
            theme: RatatuiTheme::from_palette(SoteriaPaletteId::Obsidian, false),
            force_read_only: false,
            trust_mode: TrustMode::ReadOnly,
            workspace_name: "test".into(),
            cwd_display: "/tmp/test".into(),
            branch: None,
            provider_label: None,
            reasoning: Default::default(),
            reasoning_status: ReasoningSupportStatus::Unsupported,
            effort_label: "effort:unavailable".into(),
            model_label: None,
            transcript: Vec::new(),
            expanded_tools: HashSet::new(),
            expand_details: false,
            exit_hint: None,
            active_turn_id: None,
            active_turn_spinner: None,
            queued_prompts: Vec::new(),
            pending_steer: None,
            composer: crate::composer::ComposerState::new(),
            conversation_change: None,
            model_discovery: None,
            completion_index: 0,
            scroll_from_bottom: 0,
            focus: crate::app::FocusTarget::Composer,
            modal: ModalState::Providers(Box::new(manager)),
            last_tokens: None,
            modal_tx: None,
            notice_tx: None,
        }
    }

    #[test]
    fn paste_populates_api_key_and_sanitizes_whitespace_and_newlines() {
        let mut state = state_with_manager(Manager::test_form("groq", 3));
        paste(&mut state, "  example-value-123\r\n456\t  \n");

        let ModalState::Providers(manager) = &state.modal else {
            panic!("expected Providers modal");
        };
        let (_, entered, _) = manager.test_form_values();
        assert_eq!(entered, "example-value-123456");
        let labels = manager.labels();
        assert_eq!(labels[3], "API key    ••••••••");
    }

    #[test]
    fn paste_populates_model_and_enforces_byte_limit() {
        let mut state = state_with_manager(Manager::test_form("groq", 2));
        if let ModalState::Providers(manager) = &mut state.modal
            && let Page::Form { draft, .. } = &mut manager.page
        {
            draft.model.clear();
        }
        paste(&mut state, " openai/gpt-oss-120b\n");
        {
            let ModalState::Providers(manager) = &state.modal else {
                panic!("expected Providers modal");
            };
            assert_eq!(manager.test_form_values().0.model, "openai/gpt-oss-120b");
        }

        let long = "x".repeat(5000);
        paste(&mut state, &long);
        let ModalState::Providers(manager) = &state.modal else {
            panic!("expected Providers modal");
        };
        assert_eq!(manager.test_form_values().0.model.len(), 4096);
    }
}
