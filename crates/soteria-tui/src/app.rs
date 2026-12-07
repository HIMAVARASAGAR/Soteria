//! Interactive Ratatui event loop bound to authoritative `RuntimeSession` and semantic events.

use crate::render::render_app;
use crate::terminal::TerminalGuard;
use crate::theme::RatatuiTheme;
use crossterm::event::{
    Event, EventStream, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use futures::StreamExt;
use ratatui::layout::Rect;
use soteria_core::SPINNER_VERBS;
use soteria_core::events::{ExecutionPhase, RuntimeEvent, StreamDeltaKind};
use soteria_core::theme::SoteriaPaletteId;
use soteria_core::workbench::{ApprovalChoice, StructuredApprovalRequest};
use soteria_runtime::RuntimeSession;
use soteria_runtime::commands::{COMMANDS, CommandId, completions, parse_command};
use soteria_security::trust::TrustMode;
use std::collections::HashSet;
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Composer,
    Transcript,
}

#[derive(Debug, Clone)]
pub enum ModalState {
    None,
    TrustDialog {
        selected_idx: usize,
    },
    Approval {
        request: Box<StructuredApprovalRequest>,
        selected_idx: usize,
    },
    CommandPalette {
        query: String,
        selected_idx: usize,
    },
    ModelPicker(crate::model_picker::ModelPicker),
    EffortPicker {
        choices: Vec<&'static str>,
        selected: usize,
    },
    Providers(Box<crate::provider_manager::Manager>),
    ThemeStudio {
        saved_id: SoteriaPaletteId,
        selected_idx: usize,
        palettes: Vec<SoteriaPaletteId>,
    },
    RequestSize {
        report: String,
    },
    ContextInspector {
        report: soteria_workbench::ContextAccountingReport,
    },
    FindingsDrawer {
        scan: soteria_workbench::UnifiedScanResult,
        selected_idx: usize,
    },
    CapabilitiesView {
        report: soteria_workbench::HostCapabilityReport,
    },
    SessionPicker {
        sessions: Vec<soteria_storage::SessionRecord>,
        selected_idx: usize,
    },
    ConfigDrawer {
        filter: String,
        searching: bool,
        selected_idx: usize,
    },
    DiffReview {
        changes: Vec<soteria_core::workbench::FileChangeRecord>,
        selected_idx: usize,
    },
    HelpDrawer {
        scroll: usize,
    },
}

#[derive(Debug, Clone)]
pub enum TranscriptItem {
    User {
        text: String,
    },
    Assistant {
        text: String,
        thinking: Option<String>,
    },
    ToolEvent {
        tool_use_id: String,
        tool_name: String,
        summary: String,
        detail: Option<String>,
        status_glyph: char,
        is_error: bool,
        is_running: bool,
        expanded: bool,
    },
    SystemNotice {
        text: String,
        is_error: bool,
    },
}

#[derive(Default)]
pub struct HitRegions {
    pub composer: Option<Rect>,
    pub command_rows: Vec<(Rect, &'static str)>,
    pub modal_buttons: Vec<(Rect, usize)>,
    pub tool_rows: Vec<(Rect, String)>,
}

impl HitRegions {
    pub fn clear(&mut self) {
        self.composer = None;
        self.modal_buttons.clear();
        self.command_rows.clear();
        self.tool_rows.clear();
    }
}

pub struct AppStateSnapshot {
    pub theme: RatatuiTheme,
    pub force_read_only: bool,
    pub trust_mode: TrustMode,
    pub workspace_name: String,
    pub cwd_display: String,
    pub branch: Option<String>,
    pub provider_label: Option<String>,
    pub reasoning: soteria_providers::ReasoningCapability,
    pub model_label: Option<String>,
    pub transcript: Vec<TranscriptItem>,
    pub expanded_tools: HashSet<String>,
    pub expand_details: bool,
    pub active_turn_spinner: Option<(String, String)>,
    pub input: String,
    pub conversation_change: Option<ConversationChange>,
    pub model_discovery: Option<tokio::task::JoinHandle<Result<Vec<String>, String>>>,
    pub completion_index: usize,
    pub input_cursor_cols: usize,
    pub scroll_from_bottom: u16,
    pub focus: FocusTarget,
    pub modal: ModalState,
    pub last_tokens: Option<(u64, u64)>,
    pub modal_tx: Option<tokio::sync::mpsc::UnboundedSender<ModalState>>,
}

pub enum ConversationChange {
    Fresh,
    Resume(String),
}

fn conversation_transcript(session: &RuntimeSession) -> Vec<TranscriptItem> {
    use soteria_providers::ProviderMessage;
    session
        .messages()
        .into_iter()
        .filter_map(|message| match message {
            ProviderMessage::User { content } => Some(TranscriptItem::User { text: content }),
            ProviderMessage::Assistant {
                content: Some(text),
                ..
            } => Some(TranscriptItem::Assistant {
                text,
                thinking: None,
            }),
            _ => None,
        })
        .collect()
}

pub struct RunTuiOptions {
    pub startup_notice: Option<String>,
    pub initial_palette: SoteriaPaletteId,
    pub force_read_only: bool,
    pub show_trust_dialog: bool,
    pub mouse_enabled: bool,
}

pub async fn run_interactive_tui(
    runtime: &soteria_runtime::AgentSessionRuntime,
    mut session: RuntimeSession,
    opts: RunTuiOptions,
) -> std::io::Result<()> {
    let mut guard = TerminalGuard::enter(opts.mouse_enabled)?;
    let no_color = std::env::var_os("NO_COLOR").is_some();

    let cwd_str = session.cwd.display().to_string();
    let workspace_name = session
        .cwd
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| cwd_str.clone());
    let branch = detect_git_branch(&session.cwd);
    let (modal_tx, mut modal_rx) = tokio::sync::mpsc::unbounded_channel::<ModalState>();
    let diag = session.diagnostics();
    let provider_label = session.provider_label();

    let mut state = AppStateSnapshot {
        theme: RatatuiTheme::from_palette(opts.initial_palette, no_color),
        force_read_only: opts.force_read_only,
        trust_mode: session.trust_mode(),
        workspace_name,
        cwd_display: cwd_str,
        branch,
        provider_label,
        model_label: diag.model,
        reasoning: session.reasoning_capability(),
        transcript: conversation_transcript(&session),
        expanded_tools: HashSet::new(),
        expand_details: false,
        active_turn_spinner: None,
        input: String::new(),
        conversation_change: None,
        model_discovery: None,
        completion_index: 0,
        input_cursor_cols: 0,
        scroll_from_bottom: 0,
        focus: FocusTarget::Composer,
        modal: if opts.show_trust_dialog {
            ModalState::TrustDialog { selected_idx: 0 }
        } else {
            ModalState::None
        },
        last_tokens: None,
        modal_tx: Some(modal_tx),
    };

    if let Some(text) = opts.startup_notice {
        state.transcript.push(TranscriptItem::SystemNotice {
            text,
            is_error: true,
        });
    }

    let mut rx = session.subscribe();
    let mut reader = EventStream::new();
    let mut hits = HitRegions::default();
    let mut spinner_idx: usize = 0;
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut should_quit = false;

    while !should_quit {
        guard.terminal.draw(|f| render_app(f, &state, &mut hits))?;

        tokio::select! {
            _ = tick.tick(), if state.active_turn_spinner.is_some() => {
                spinner_idx = (spinner_idx + 1) % SPINNER_VERBS.len();
                if let Some((_, phase)) = &mut state.active_turn_spinner {
                    let next_verb = SPINNER_VERBS[(spinner_idx / 8) % SPINNER_VERBS.len()];
                    state.active_turn_spinner = Some((next_verb.to_string(), phase.clone()));
                }
            }
            ev = rx.recv() => {
                if let Ok(rt_ev) = ev {
                    apply_runtime_event(&mut state, rt_ev, &session);
                }
            }
            result = async {
                match &mut state.model_discovery {
                    Some(job) => job.await.map_err(|err| err.to_string()).and_then(|v| v),
                    None => std::future::pending().await,
                }
            } => {
                state.model_discovery = None;
                if let ModalState::Providers(manager) = &mut state.modal {manager.finish_probe(result)} else if let ModalState::ModelPicker(picker) = &mut state.modal {
                    match result {
                        Ok(models) => {
                            picker.status = format!("{} models returned by the provider", models.len());
                            picker.models = models;
                            picker.selected = 0;
                        }
                        Err(err) => picker.status = err,
                    }
                }
            }
            Some(new_modal) = modal_rx.recv() => {
                if matches!(state.modal, ModalState::None) { state.modal = new_modal; }
            }
            term_ev = reader.next() => {
                match term_ev {
                    Some(Ok(Event::Key(key))) if key.kind != KeyEventKind::Release => {
                        should_quit = handle_key_event(&mut state, &session, key);
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        handle_mouse_event(&mut state, &session, mouse, &hits, &mut should_quit);
                    }
                    Some(Ok(Event::Resize(_, _))) => {
                        // Immediate redraw on next loop iteration.
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break,
                }
            }
        }
        if !matches!(state.modal, ModalState::ModelPicker(_))
            && !matches!(&state.modal,ModalState::Providers(manager) if manager.probing)
            && let Some(job) = state.model_discovery.take()
        {
            job.abort();
        }
        if let Some(change) = state.conversation_change.take() {
            let id = match &change {
                ConversationChange::Fresh => None,
                ConversationChange::Resume(id) => Some(id.as_str()),
            };
            match runtime.switch_conversation(&session, id) {
                Ok(next) => {
                    session = next;
                    rx = session.subscribe();
                    let (tx, next_modal_rx) = tokio::sync::mpsc::unbounded_channel();
                    modal_rx = next_modal_rx;
                    state.modal_tx = Some(tx);
                    state.transcript = conversation_transcript(&session);
                    state.model_label = session.diagnostics().model;
                    state.reasoning = session.reasoning_capability();
                    state.provider_label = session.provider_label();
                    state.last_tokens = session
                        .last_usage()
                        .map(|u| (u.input_tokens, u.output_tokens));
                    state.expanded_tools.clear();
                    state.input.clear();
                    state.input_cursor_cols = 0;
                    state.completion_index = 0;
                    state.scroll_from_bottom = 0;
                    state.active_turn_spinner = None;
                    state.modal = ModalState::None;
                }
                Err(text) => state.transcript.push(TranscriptItem::SystemNotice {
                    text,
                    is_error: true,
                }),
            }
        }
    }

    guard.restore();
    Ok(())
}

fn apply_runtime_event(state: &mut AppStateSnapshot, ev: RuntimeEvent, session: &RuntimeSession) {
    match ev {
        RuntimeEvent::TurnStarted { .. } => {
            let verb = SPINNER_VERBS[state.transcript.len() % SPINNER_VERBS.len()];
            state.active_turn_spinner = Some((verb.to_string(), "provider wait".into()));
            state.scroll_from_bottom = 0;
        }
        RuntimeEvent::PhaseChanged { phase, .. } => {
            if let Some((verb, _)) = &state.active_turn_spinner {
                let label = phase.display_label().to_string();
                state.active_turn_spinner = Some((verb.clone(), label));
            }
            if matches!(phase, ExecutionPhase::Completed | ExecutionPhase::Cancelled) {
                state.active_turn_spinner = None;
            }
        }
        RuntimeEvent::StreamDelta {
            delta_type, delta, ..
        } => {
            if let Some(TranscriptItem::Assistant { text, thinking }) = state.transcript.last_mut()
            {
                match delta_type {
                    StreamDeltaKind::Thinking => {
                        let buf = thinking.get_or_insert_with(String::new);
                        buf.push_str(&delta);
                    }
                    StreamDeltaKind::Text => text.push_str(&delta),
                    StreamDeltaKind::ToolInput => {}
                }
            } else {
                match delta_type {
                    StreamDeltaKind::Thinking => state.transcript.push(TranscriptItem::Assistant {
                        text: String::new(),
                        thinking: Some(delta),
                    }),
                    StreamDeltaKind::Text => state.transcript.push(TranscriptItem::Assistant {
                        text: delta,
                        thinking: None,
                    }),
                    StreamDeltaKind::ToolInput => {}
                }
            }
        }
        RuntimeEvent::ToolRequested {
            tool_name,
            tool_use_id,
            ..
        } => {
            state.transcript.push(TranscriptItem::ToolEvent {
                tool_use_id: tool_use_id.clone(),
                tool_name,
                summary: "running…".into(),
                detail: None,
                status_glyph: '•',
                is_error: false,
                is_running: true,
                expanded: state.expanded_tools.contains(&tool_use_id),
            });
        }
        RuntimeEvent::ToolCompleted {
            tool_use_id,
            is_error,
            summary,
            output,
            ..
        } => {
            for item in state.transcript.iter_mut().rev() {
                if let TranscriptItem::ToolEvent {
                    tool_use_id: id,
                    summary: s,
                    detail,
                    status_glyph,
                    is_error: err_flag,
                    is_running,
                    ..
                } = item
                    && *id == tool_use_id
                {
                    *is_running = false;
                    *err_flag = is_error;
                    *status_glyph = if is_error { '×' } else { '✓' };
                    *s = summary.unwrap_or_else(|| {
                        if is_error {
                            "failed".into()
                        } else {
                            "completed".into()
                        }
                    });
                    if output.is_some() {
                        *detail = output;
                    } else if is_error && detail.is_none() {
                        *detail = Some(s.clone());
                    }
                    break;
                }
            }
        }
        RuntimeEvent::PermissionRequested { approval, .. } => {
            state.modal = ModalState::Approval {
                request: approval,
                selected_idx: 0,
            };
        }
        RuntimeEvent::PermissionResolved { .. } => {
            if matches!(state.modal, ModalState::Approval { .. }) {
                state.modal = ModalState::None;
            }
        }
        RuntimeEvent::TurnCompleted { cancelled, .. } => {
            state.active_turn_spinner = None;
            if let Some(u) = session.last_usage() {
                state.last_tokens = Some((u.input_tokens, u.output_tokens));
            }
            if cancelled {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: "Turn interrupted cleanly. Previous completed operations retained."
                        .into(),
                    is_error: false,
                });
            }
        }
        RuntimeEvent::Error { message, .. } => {
            state.active_turn_spinner = None;
            state.transcript.push(TranscriptItem::SystemNotice {
                text: message,
                is_error: true,
            });
        }
        _ => {}
    }
}

fn handle_key_event(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    key: crossterm::event::KeyEvent,
) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('d'))
    {
        session.cancel_active_turn();
        return true;
    }

    match &mut state.modal {
        ModalState::TrustDialog { selected_idx } => {
            match key.code {
                KeyCode::Left | KeyCode::Up => {
                    *selected_idx = (*selected_idx + 2) % 3;
                }
                KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                    *selected_idx = (*selected_idx + 1) % 3;
                }
                KeyCode::Esc => {
                    return true;
                }
                KeyCode::Enter => {
                    let choice = *selected_idx;
                    return activate_trust_choice(state, session, choice);
                }
                _ => {}
            }
            return false;
        }
        ModalState::Approval {
            request,
            selected_idx,
        } => {
            let req_id = request.id.clone();
            match key.code {
                KeyCode::Left | KeyCode::Up => *selected_idx = (*selected_idx + 2) % 3,
                KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                    *selected_idx = (*selected_idx + 1) % 3
                }
                KeyCode::Esc | KeyCode::Char('n') => {
                    session.resolve_permission(&req_id, ApprovalChoice::Deny);
                    state.modal = ModalState::None;
                }
                KeyCode::Char('y') => {
                    session.resolve_permission(&req_id, ApprovalChoice::AllowOnce);
                    state.modal = ModalState::None;
                }
                KeyCode::Enter => {
                    let choice = match *selected_idx {
                        1 => ApprovalChoice::AllowOnce,
                        2 => ApprovalChoice::AllowSession,
                        _ => ApprovalChoice::Deny,
                    };
                    session.resolve_permission(&req_id, choice);
                    state.modal = ModalState::None;
                }
                _ => {}
            }
            return false;
        }
        ModalState::EffortPicker { choices, selected } => {
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up => *selected = (*selected + choices.len() - 1) % choices.len(),
                KeyCode::Down | KeyCode::Tab => *selected = (*selected + 1) % choices.len(),
                KeyCode::Enter => {
                    let cmd = format!("/effort {}", choices[*selected]);
                    state.modal = ModalState::None;
                    return handle_composer_submit(state, session, cmd);
                }
                _ => {}
            }
            return false;
        }
        ModalState::Providers(_) => {
            crate::provider_manager::key(state, session, key);
            return false;
        }
        ModalState::ModelPicker(_) => {
            crate::model_picker::key(state, session, key);
            return false;
        }
        ModalState::CommandPalette {
            query,
            selected_idx,
        } => {
            let items = soteria_runtime::commands::filter_palette_commands(query, state.reasoning);
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up if !items.is_empty() => {
                    *selected_idx = (*selected_idx + items.len() - 1) % items.len();
                }
                KeyCode::Down if !items.is_empty() => {
                    *selected_idx = (*selected_idx + 1) % items.len();
                }
                KeyCode::Backspace => {
                    query.pop();
                    *selected_idx = 0;
                }
                KeyCode::Enter => {
                    if let Some(entry) = items.get(*selected_idx) {
                        let cmd = entry.slash.to_string();
                        state.modal = ModalState::None;
                        return handle_composer_submit(state, session, cmd);
                    }
                    state.modal = ModalState::None;
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.push(c);
                    *selected_idx = 0;
                }
                _ => {}
            }
            return false;
        }
        ModalState::ThemeStudio {
            saved_id,
            selected_idx,
            palettes,
        } => {
            let len = palettes.len().max(1);
            match key.code {
                KeyCode::Up => {
                    *selected_idx = (*selected_idx + len - 1) % len;
                    let pid = palettes[*selected_idx];
                    state.theme = RatatuiTheme::from_palette(pid, state.theme.no_color);
                }
                KeyCode::Down => {
                    *selected_idx = (*selected_idx + 1) % len;
                    let pid = palettes[*selected_idx];
                    state.theme = RatatuiTheme::from_palette(pid, state.theme.no_color);
                }
                KeyCode::Enter => {
                    let chosen = palettes[*selected_idx];
                    state.theme = RatatuiTheme::from_palette(chosen, state.theme.no_color);
                    if let Ok(mut prefs) = session.storage().load_preferences() {
                        prefs.theme = Some(chosen);
                        let _ = session.storage().save_preferences(&prefs);
                    }
                    state.modal = ModalState::None;
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Theme saved: {}", state.theme.name),
                        is_error: false,
                    });
                }
                KeyCode::Esc => {
                    let revert = *saved_id;
                    state.theme = RatatuiTheme::from_palette(revert, state.theme.no_color);
                    state.modal = ModalState::None;
                }
                _ => {}
            }
            return false;
        }
        ModalState::ConfigDrawer {
            filter,
            searching,
            selected_idx,
        } => {
            match key.code {
                KeyCode::Esc => {
                    if *searching || !filter.is_empty() {
                        *searching = false;
                        filter.clear();
                        *selected_idx = 0;
                    } else {
                        state.modal = ModalState::None;
                    }
                }
                KeyCode::Char('/') if !*searching => {
                    *searching = true;
                }
                KeyCode::Backspace if *searching => {
                    filter.pop();
                    *selected_idx = 0;
                }
                KeyCode::Char(c)
                    if *searching && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    filter.push(c);
                    *selected_idx = 0;
                }
                KeyCode::Up => {
                    *selected_idx = (*selected_idx + 5) % 6;
                }
                KeyCode::Down => {
                    *selected_idx = (*selected_idx + 1) % 6;
                }
                _ => {}
            }
            return false;
        }
        ModalState::FindingsDrawer { scan, selected_idx } => {
            let len = scan.findings.len().clamp(1, 14);
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up => *selected_idx = (*selected_idx + len - 1) % len,
                KeyCode::Down => *selected_idx = (*selected_idx + 1) % len,
                _ => {}
            }
            return false;
        }
        ModalState::SessionPicker {
            sessions,
            selected_idx,
        } => {
            let len = sessions.len().max(1);
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up => *selected_idx = (*selected_idx + len - 1) % len,
                KeyCode::Down => *selected_idx = (*selected_idx + 1) % len,
                KeyCode::Enter => {
                    if let Some(rec) = sessions.get(*selected_idx) {
                        state.conversation_change =
                            Some(ConversationChange::Resume(rec.id.clone()));
                    }
                    state.modal = ModalState::None;
                }
                _ => {}
            }
            return false;
        }
        ModalState::RequestSize { .. }
        | ModalState::ContextInspector { .. }
        | ModalState::CapabilitiesView { .. }
        | ModalState::DiffReview { .. } => {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter) {
                state.modal = ModalState::None;
            }
            return false;
        }
        ModalState::HelpDrawer { scroll } => {
            match key.code {
                KeyCode::Down => *scroll = (*scroll + 1).min(COMMANDS.len()),
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Esc | KeyCode::Enter => state.modal = ModalState::None,
                _ => {}
            }
            return false;
        }
        ModalState::None => {}
    }

    if key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
    {
        state.modal = ModalState::CommandPalette {
            query: String::new(),
            selected_idx: 0,
        };
        return false;
    }

    if key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('o') | KeyCode::Char('O'))
    {
        state.expand_details = !state.expand_details;
        return false;
    }

    let matches = completions(&state.input, state.reasoning);
    if !matches.is_empty() {
        let len = matches.len();
        match key.code {
            KeyCode::Down | KeyCode::Up => {
                let delta = if key.code == KeyCode::Down {
                    1
                } else {
                    len - 1
                };
                state.completion_index = (state.completion_index + delta) % len;
                return false;
            }
            KeyCode::Tab | KeyCode::Enter => {
                let cmd = matches[state.completion_index.min(len - 1)];
                state.completion_index = 0;
                if key.code == KeyCode::Enter {
                    state.input.clear();
                    state.input_cursor_cols = 0;
                    return handle_composer_submit(state, session, cmd.slash.into());
                }
                state.input = format!("{} ", cmd.slash);
                state.input_cursor_cols = state.input.width();
                return false;
            }
            KeyCode::Esc => {
                state.input.clear();
                state.input_cursor_cols = 0;
                state.completion_index = 0;
                return false;
            }
            _ => {}
        }
    }
    match key.code {
        KeyCode::Esc => {
            let _ = session.cancel_active_turn();
        }
        KeyCode::PageUp => {
            state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(6);
        }
        KeyCode::PageDown => {
            state.scroll_from_bottom = state.scroll_from_bottom.saturating_sub(6);
        }
        KeyCode::Backspace => {
            state.completion_index = 0;
            state.input.pop();
            state.input_cursor_cols = state.input.width();
        }
        KeyCode::Enter => {
            let text = state.input.trim().to_string();
            state.input.clear();
            state.input_cursor_cols = 0;
            if !text.is_empty() {
                return handle_composer_submit(state, session, text);
            }
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.input.push(c);
            state.input_cursor_cols = state.input.width();
        }
        _ => {}
    }
    false
}

fn handle_mouse_event(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    mouse: crossterm::event::MouseEvent,
    hits: &HitRegions,
    should_quit: &mut bool,
) {
    let x = mouse.column;
    let y = mouse.row;
    match mouse.kind {
        MouseEventKind::ScrollUp => {
            state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(3);
        }
        MouseEventKind::ScrollDown => {
            state.scroll_from_bottom = state.scroll_from_bottom.saturating_sub(3);
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some((_, command)) = hits
                .command_rows
                .iter()
                .find(|(rect, _)| rect.contains((x, y).into()))
            {
                state.modal = ModalState::None;
                state.input.clear();
                state.input_cursor_cols = 0;
                state.completion_index = 0;
                *should_quit = handle_composer_submit(state, session, (*command).into());
                return;
            }
            for (rect, idx) in &hits.modal_buttons {
                if rect.contains((x, y).into()) {
                    match state.modal.clone() {
                        ModalState::EffortPicker { choices, .. } => {
                            if let Some(value) = choices.get(*idx) {
                                state.modal = ModalState::None;
                                handle_composer_submit(state, session, format!("/effort {value}"));
                            }
                        }
                        ModalState::Providers(_) => {
                            crate::provider_manager::click(state, session, *idx)
                        }
                        ModalState::ModelPicker(_) => {
                            if let ModalState::ModelPicker(picker) = &mut state.modal {
                                picker.selected = *idx;
                            }
                            crate::model_picker::key(
                                state,
                                session,
                                crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                            );
                        }
                        ModalState::TrustDialog { .. } => {
                            *should_quit = activate_trust_choice(state, session, *idx);
                        }
                        ModalState::Approval { request, .. } => {
                            let choice = match *idx {
                                1 => ApprovalChoice::AllowOnce,
                                2 => ApprovalChoice::AllowSession,
                                _ => ApprovalChoice::Deny,
                            };
                            session.resolve_permission(&request.id, choice);
                            state.modal = ModalState::None;
                        }
                        _ => state.modal = ModalState::None,
                    }
                    return;
                }
            }
            for (rect, tool_id) in &hits.tool_rows {
                if rect.contains((x, y).into()) {
                    if !state.expanded_tools.remove(tool_id) {
                        state.expanded_tools.insert(tool_id.clone());
                    }
                    for item in &mut state.transcript {
                        if let TranscriptItem::ToolEvent {
                            tool_use_id,
                            expanded,
                            ..
                        } = item
                            && tool_use_id == tool_id
                        {
                            *expanded = state.expanded_tools.contains(tool_id);
                        }
                    }
                    return;
                }
            }
            if let Some(c) = hits.composer
                && c.contains((x, y).into())
            {
                state.focus = FocusTarget::Composer;
            }
        }
        _ => {}
    }
}

fn activate_trust_choice(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    idx: usize,
) -> bool {
    if idx >= 2 {
        return true;
    }
    let trusted = idx == 1 && !state.force_read_only;
    let mode = if trusted {
        TrustMode::Trusted
    } else {
        TrustMode::ReadOnly
    };
    session.set_trust_mode(mode);
    state.trust_mode = mode;
    state.modal = ModalState::None;
    match session.storage().remember_workspace(&session.cwd, trusted) {
        Ok(true) => {}
        Ok(false) => state.transcript.push(TranscriptItem::SystemNotice {
            text: "Workspace decision applies to this session only.".into(),
            is_error: false,
        }),
        Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
            text: format!("Could not persist workspace decision: {e}"),
            is_error: true,
        }),
    }
    false
}

fn handle_composer_submit(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    text: String,
) -> bool {
    if text.starts_with('/') {
        let (spec, args) = match parse_command(&text, state.reasoning) {
            Ok(parsed) => parsed,
            Err(error) => {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: error,
                    is_error: true,
                });
                return false;
            }
        };
        match spec.id {
            CommandId::Exit => {
                return true;
            }
            CommandId::Clear => {
                state.conversation_change = Some(ConversationChange::Fresh);
            }
            CommandId::Details => {
                state.expand_details = !state.expand_details;
            }
            CommandId::Security => match args {
                "" => {
                    let text = format!(
                        "Workspace access: {:?}. Use /security revoke to forget this workspace, or /security trust to review access.",
                        session.trust_mode()
                    );
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text,
                        is_error: false,
                    });
                }
                "trust" if !state.force_read_only => {
                    state.modal = ModalState::TrustDialog { selected_idx: 0 }
                }
                "trust" => state.transcript.push(TranscriptItem::SystemNotice {
                    text: "This session was launched with --trust-read-only.".into(),
                    is_error: true,
                }),
                "revoke" => {
                    session.set_trust_mode(TrustMode::ReadOnly);
                    state.trust_mode = TrustMode::ReadOnly;
                    match session.storage().forget_workspace(&session.cwd) {
                        Ok(()) => state.transcript.push(TranscriptItem::SystemNotice {
                            text: "Workspace trust revoked.".into(),
                            is_error: false,
                        }),
                        Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                            text: format!(
                                "Current session restricted. Could not remove saved trust: {e}"
                            ),
                            is_error: true,
                        }),
                    }
                }
                _ => state.transcript.push(TranscriptItem::SystemNotice {
                    text: "Usage: /security [trust|revoke]".into(),
                    is_error: true,
                }),
            },
            CommandId::ReadOnly => {
                let next = TrustMode::ReadOnly;
                session.set_trust_mode(next);
                state.trust_mode = next;
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Workspace authority switched to {next:?}"),
                    is_error: false,
                });
            }
            CommandId::Theme if args.is_empty() => {
                let all = SoteriaPaletteId::ALL.to_vec();
                let idx = all.iter().position(|&p| p == state.theme.id).unwrap_or(0);
                state.modal = ModalState::ThemeStudio {
                    saved_id: state.theme.id,
                    selected_idx: idx,
                    palettes: all,
                };
            }
            CommandId::Theme => {
                let chosen = args;
                if let Some(id) = SoteriaPaletteId::from_name_or_alias(chosen) {
                    state.theme = RatatuiTheme::from_palette(id, state.theme.no_color);
                    if let Ok(mut prefs) = session.storage().load_preferences() {
                        prefs.theme = Some(id);
                        let _ = session.storage().save_preferences(&prefs);
                    }
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Theme applied: {}", state.theme.name),
                        is_error: false,
                    });
                } else {
                    state.transcript.push(TranscriptItem::SystemNotice {
                text: format!("Unknown theme `{chosen}`. Try: lavender, paper, obsidian, midnight, ember, jade, dusk, retro."),
                is_error: true,
            });
                }
            }
            CommandId::Commands => {
                state.modal = ModalState::CommandPalette {
                    query: args.into(),
                    selected_idx: 0,
                };
            }
            CommandId::Effort if args.is_empty() => {
                let choices = state.reasoning.choices();
                let selected = session.reasoning_value().ok().and_then(|v| choices.iter().position(|&c| c == v)).unwrap_or(0);
                state.modal = ModalState::EffortPicker { choices, selected };
            }
            CommandId::Effort | CommandId::Thinking => {
                let result = session.configure_reasoning(args, spec.id == CommandId::Thinking);
                let is_error = result.is_err();
                state.transcript.push(TranscriptItem::SystemNotice {text:result.unwrap_or_else(|e|e),is_error});
            }
            CommandId::Provider => crate::provider_manager::open(state,session),
            CommandId::Model => match args {
                "" | "refresh" => crate::model_picker::refresh(state,session),
                "help" | "-h" | "--help" => state.transcript.push(TranscriptItem::SystemNotice {text:"/model opens the catalog. /model <id> selects an identifier. /model default restores the configured model.".into(),is_error:false}),
                "list" | "show" | "display" | "current" | "view" | "get" | "check" | "describe" | "print" | "version" | "about" | "status" | "?" => state.transcript.push(TranscriptItem::SystemNotice {text:format!("Current model: {}",session.diagnostics().model.as_deref().unwrap_or("none")),is_error:false}),
                model => crate::model_picker::activate(state,session,model),
            },
            CommandId::RequestSize => state.modal = ModalState::RequestSize {report:session.request_size().to_string()},
            CommandId::Context => {
                state.modal = ModalState::ContextInspector {
                    report: session.context_usage(),
                };
            }
            CommandId::Capabilities => {
                state.modal = ModalState::CapabilitiesView {
                    report: soteria_workbench::probe_host_capabilities(),
                };
            }
            CommandId::Audit => {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: "Running deterministic zero-LLM workbench security scan…".into(),
                    is_error: false,
                });
                let cwd = session.cwd.clone();
                if let Some(mtx) = state.modal_tx.clone() {
                    tokio::spawn(async move {
                        if let Ok(scan) = soteria_workbench::run_deterministic_security_scan(
                            &cwd,
                            soteria_workbench::UnifiedScanMode::All,
                            true,
                        )
                        .await
                        {
                            let _ = mtx.send(ModalState::FindingsDrawer {
                                scan,
                                selected_idx: 0,
                            });
                        }
                    });
                }
            }
            CommandId::Resume => {
                match session
                    .storage()
                    .workspace_sessions(&session.cwd, &session.session_id)
                {
                    Ok(sessions) if args.is_empty() => {
                        state.modal = ModalState::SessionPicker {
                            sessions,
                            selected_idx: 0,
                        }
                    }
                    Ok(sessions) if sessions.iter().any(|s| s.id == args) => {
                        state.conversation_change = Some(ConversationChange::Resume(args.into()))
                    }
                    Ok(_) => state.transcript.push(TranscriptItem::SystemNotice {
                        text: "No matching conversation in this workspace.".into(),
                        is_error: true,
                    }),
                    Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                        text: e.to_string(),
                        is_error: true,
                    }),
                }
            }
            CommandId::Config => {
                state.modal = ModalState::ConfigDrawer {
                    filter: String::new(),
                    searching: false,
                    selected_idx: 0,
                };
            }
            CommandId::Diff => {
                let changes = session.workbench_state().file_changes;
                state.modal = ModalState::DiffReview {
                    changes,
                    selected_idx: 0,
                };
            }
            CommandId::Compact => {
                let ok = session.compact_now(6);
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: if ok {
                        "Compacted older history into SQLite FTS5 virtual memory."
                    } else {
                        "Conversation too short to compact yet."
                    }
                    .into(),
                    is_error: false,
                });
            }
            CommandId::Help => state.modal = ModalState::HelpDrawer { scroll: 0 },
        }
        return false;
    }
    if let Some(shell_cmd) = text.strip_prefix('!') {
        let trimmed = shell_cmd.trim();
        if trimmed.is_empty() {
            return false;
        }
        if state.trust_mode != TrustMode::Trusted {
            state.transcript.push(TranscriptItem::SystemNotice {
                text: "Direct shell lane `!` is blocked in read-only / untrusted mode.".into(),
                is_error: true,
            });
            return false;
        }
        let out = std::process::Command::new("/bin/sh")
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .args(["-c", trimmed])
            .current_dir(&session.cwd)
            .output();
        match out {
            Ok(o) => {
                let combined = format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                let safe = soteria_core::redaction::sanitize_terminal_text(
                    &soteria_core::redaction::redact_secrets(&combined),
                );
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!(
                        "!{trimmed}\n{}",
                        if safe.trim().is_empty() {
                            "(ok)".into()
                        } else {
                            safe
                        }
                    ),
                    is_error: !o.status.success(),
                });
            }
            Err(e) => {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Shell execution failed: {e}"),
                    is_error: true,
                });
            }
        }
        return false;
    }

    state
        .transcript
        .push(TranscriptItem::User { text: text.clone() });
    state.scroll_from_bottom = 0;
    let sess = session.clone();
    tokio::spawn(async move {
        let _ = sess.submit_user_turn(&text).await;
    });
    false
}

fn detect_git_branch(cwd: &std::path::Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .env_clear()
        .envs(soteria_security::child_env::child_environment())
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}
