use crate::app::{AppStateSnapshot, HitRegions, ModalState, ModelDiscoveryOutcome, TranscriptItem};
use crate::{RatatuiTheme, menu};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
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

fn credential_label<'a>(key: &Secret, source: &'a str) -> &'a str {
    if !key.0.is_empty() {
        return "••••••••";
    }
    match source {
        "environment" => "From provider environment",
        "none" => "No key",
        _ => "Saved in Keychain",
    }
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

    pub(crate) fn scroll(&mut self, down: bool) {
        if self.probing {
            return;
        }
        let count = match self.page {
            Page::List => self.profiles.len() + 1,
            Page::Routes => profiles::ROUTES.len(),
            _ => return,
        };
        self.selected = menu::scroll(self.selected, count, down);
    }

    pub fn render(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        t: &RatatuiTheme,
        hits: &mut HitRegions,
    ) {
        let (title, info, selected, count, keys): (_, _, _, _, menu::Keys) = match &self.page {
            Page::List => (
                "Provider profiles",
                "/provider",
                self.selected,
                self.profiles.len() + 1,
                &[
                    ("Enter", "Use"),
                    ("a", "Add"),
                    ("e", "Edit"),
                    ("t", "Test"),
                    ("d", "Remove"),
                    ("Esc", "Close"),
                ],
            ),
            Page::Routes => (
                "Add provider",
                "Choose a route",
                self.selected,
                profiles::ROUTES.len(),
                &[("↑↓", "Move"), ("Enter", "Configure"), ("Esc", "Back")],
            ),
            Page::Form { draft, field, .. } => (
                "Configure provider",
                draft.provider.as_str(),
                *field,
                4,
                &[
                    ("Tab", "Next field"),
                    ("Ctrl+U", "Clear"),
                    ("Enter", if *field == 3 { "Save" } else { "Next" }),
                    ("Esc", "Back"),
                ],
            ),
            Page::ConfirmRemove(_) => (
                "Remove provider",
                "Confirm",
                self.selected,
                2,
                &[("↑↓", "Move"), ("Enter", "Confirm"), ("Esc", "Back")],
            ),
        };
        let keys = if self.probing {
            &[("Esc", "Cancel test")][..]
        } else {
            keys
        };
        let height = if matches!(self.page, Page::Form { .. }) {
            16
        } else {
            count.clamp(4, 16) as u16 + 9
        };
        let body = menu::panel(frame, area, title, info, (92, height), keys, t);
        let [head, list, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .areas(body);
        let heading = match &self.page {
            Page::List if self.profiles.is_empty() => {
                "Add a provider to connect a chat model.".into()
            }
            Page::List => format!("{} saved   ·   ● Active profile", self.profiles.len()),
            Page::Routes => "Select the default connection settings for your profile.".into(),
            Page::Form { .. } => "Enter on the API key field saves the profile.".into(),
            Page::ConfirmRemove(p) => format!("Remove the saved profile “{}”?", p.name),
        };
        frame.render_widget(
            Line::from(heading).style(if matches!(self.page, Page::ConfirmRemove(_)) {
                Style::default().fg(t.warning)
            } else {
                menu::dim(t)
            }),
            menu::at(head, 0),
        );
        menu::rule(frame, menu::at(head, 1), t);
        let mut note = None;
        let space = if matches!(self.page, Page::Form { .. }) && list.height >= 7 {
            2
        } else {
            1
        };
        for (row, i) in menu::window(count, selected, list.height).enumerate() {
            let sel = i == selected;
            let rect = menu::at(list, row * space);
            let width = rect.width.saturating_sub(3) as usize;
            let (key, parts) = match &self.page {
                Page::List => {
                    if let Some(p) = self.profiles.get(i) {
                        let current = self.active.as_ref() == Some(&p.id);
                        let name = (width / 3).max(14);
                        let kind = if width >= 42 { 18 } else { 0 };
                        if sel {
                            note = Some(format!("{}   ·   {}", p.name, p.model));
                        }
                        (
                            i,
                            vec![
                                Span::styled(
                                    if current { "● " } else { "  " },
                                    Style::default().fg(t.success),
                                ),
                                Span::raw(menu::fit(&p.name, name)),
                                Span::styled(menu::fit(&p.provider, kind), menu::dim(t)),
                                Span::raw(menu::tail(
                                    &p.model,
                                    width.saturating_sub(name + kind + 2),
                                )),
                            ],
                        )
                    } else {
                        (i, vec![Span::styled("+ Add provider", menu::accent(t))])
                    }
                }
                Page::Routes => {
                    let route = &profiles::ROUTES[i];
                    if sel {
                        note = Some(format!("Default endpoint   {}", route.endpoint));
                    }
                    (
                        i,
                        vec![
                            Span::raw(menu::fit(route.id, 23)),
                            Span::styled(route.model, menu::dim(t)),
                        ],
                    )
                }
                Page::Form { draft, key, .. } => {
                    let (label, value) = match i {
                        0 => ("Name", draft.name.as_str()),
                        1 => ("Endpoint", draft.endpoint.as_str()),
                        2 => ("Model", draft.model.as_str()),
                        _ => ("API key", credential_label(key, &draft.credential)),
                    };
                    if sel {
                        note = Some(
                            [
                                "Choose a recognizable name for this connection.",
                                "Base URL for this provider.",
                                "Enter the exact model ID.",
                                "Secret input is masked. Press Enter to save.",
                            ][i]
                                .into(),
                        )
                    }
                    let text = menu::tail(value, width.saturating_sub(14));
                    (
                        i,
                        vec![
                            Span::styled(
                                menu::fit(label, 13),
                                if sel { menu::accent(t) } else { menu::dim(t) },
                            ),
                            Span::raw(text),
                            Span::styled(if sel { "▏" } else { "" }, menu::accent(t)),
                        ],
                    )
                }
                Page::ConfirmRemove(p) => {
                    note = Some(format!("{}   ·   {}", p.provider, p.model));
                    (
                        i + 1,
                        vec![if i == 0 {
                            Span::raw("Cancel")
                        } else {
                            Span::styled("Remove profile", Style::default().fg(t.error))
                        }],
                    )
                }
            };
            menu::entry(frame, rect, sel, parts, t);
            if !self.probing {
                hits.modal_buttons.push((rect, key));
            }
        }
        menu::rule(frame, menu::at(foot, 0), t);
        let message = if self.status.is_empty() {
            Span::styled(note.unwrap_or_default(), menu::dim(t))
        } else {
            Span::styled(
                &self.status,
                Style::default().fg(if self.probing { t.accent } else { t.warning }),
            )
        };
        let [_line, msg] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(foot);
        frame.render_widget(
            Paragraph::new(Line::from(message)).wrap(Wrap { trim: false }),
            msg,
        );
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
                        if !event.modifiers.intersects(
                            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
                        ) && !c.is_control()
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

#[cfg(test)]
pub fn paste(state: &mut AppStateSnapshot, text: &str) {
    let ModalState::Providers(manager) = &mut state.modal else {
        return;
    };
    manager.append_paste(text);
}

impl Manager {
    pub(crate) fn append_paste(&mut self, text: &str) {
        let Page::Form { draft, field, key } = &mut self.page else {
            return;
        };
        use crate::app::FormInput::{Label, Trimmed};
        match *field {
            0 => Label.append(&mut draft.name, text),
            1 => Trimmed.append(&mut draft.endpoint, text),
            2 => Trimmed.append(&mut draft.model, text),
            _ => Trimmed.append(&mut key.0, text),
        }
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
    fn state_with_manager(manager: Manager) -> AppStateSnapshot {
        crate::app::tests::test_state(ModalState::Providers(Box::new(manager)))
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
        let Page::Form { key, draft, .. } = &manager.page else {
            unreachable!()
        };
        assert_eq!(credential_label(key, &draft.credential), "••••••••");
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        term.draw(|frame| crate::render_app(frame, &state, &mut HitRegions::default()))
            .unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("••••••••") && !text.contains("example-value"));
    }

    #[test]
    fn paste_populates_model_and_enforces_byte_limit() {
        let mut state = state_with_manager(Manager::test_form("groq", 2));
        if let ModalState::Providers(manager) = &mut state.modal
            && let Page::Form { draft, .. } = &mut manager.page
        {
            draft.model.clear();
        }
        paste(&mut state, " fixture/model-z\n");
        {
            let ModalState::Providers(manager) = &state.modal else {
                panic!("expected Providers modal");
            };
            assert_eq!(manager.test_form_values().0.model, "fixture/model-z");
        }

        let long = "x".repeat(5000);
        paste(&mut state, &long);
        let ModalState::Providers(manager) = &state.modal else {
            panic!("expected Providers modal");
        };
        assert_eq!(manager.test_form_values().0.model.len(), 4096);
    }
}
