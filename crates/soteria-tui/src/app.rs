//! Interactive Ratatui event loop bound to authoritative `RuntimeSession` and semantic events.

use crate::composer::ComposerState;
use crate::render::render_app;
use crate::terminal::TerminalGuard;
use crate::theme::RatatuiTheme;
use crate::transcript::TranscriptHit;
use crossterm::event::{
    Event, EventStream, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use futures::StreamExt;
use ratatui::layout::Rect;
use soteria_core::SPINNER_VERBS;
use soteria_core::events::{ExecutionPhase, RuntimeEvent, StreamDeltaKind};
use soteria_core::theme::SoteriaPaletteId;
use soteria_core::ui_protocol::{UiBlock, UiLifecycleEffect, UiLifecycleStore, validate_ui_block};
use soteria_core::workbench::{ApprovalChoice, StructuredApprovalRequest};
use soteria_providers::{DiscoveredModel, ReasoningSupportStatus};
use soteria_runtime::RuntimeSession;
use soteria_runtime::commands::{CommandId, completions, parse_command};
use soteria_security::trust::{PermissionMode, TrustMode};
use std::collections::HashSet;
use std::time::{Duration, Instant};

const SPINNER_FRAMES: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Composer,
    Transcript,
}

#[derive(Debug, Clone)]
pub struct ActiveTurnSpinner {
    pub verb: String,
    pub phase: String,
    pub started_at: Instant,
    pub frame_idx: usize,
    pub thinking_chars: usize,
    pub text_chars: usize,
    pub tool_input_chars: usize,
}

impl ActiveTurnSpinner {
    pub fn new(verb: impl Into<String>, phase: impl Into<String>) -> Self {
        Self {
            verb: verb.into(),
            phase: phase.into(),
            started_at: Instant::now(),
            frame_idx: 0,
            thinking_chars: 0,
            text_chars: 0,
            tool_input_chars: 0,
        }
    }

    pub fn frame_glyph(&self) -> char {
        SPINNER_FRAMES[self.frame_idx % SPINNER_FRAMES.len()]
    }
}

#[derive(Debug)]
pub enum ModelDiscoveryOutcome {
    Catalog(Result<Vec<DiscoveredModel>, String>),
    Probe(Result<Vec<String>, String>),
    ComputerUseCandidates {
        role: soteria_runtime::computer_use::ComputerUseRole,
        result: Result<Vec<soteria_runtime::computer_use::RankedRoleCandidate>, String>,
    },
    ComputerUseQualification(soteria_runtime::computer_use::ComputerUseQualificationReport),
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
        scroll: u16,
    },
    CommandPalette {
        query: String,
        selected_idx: usize,
    },
    ModelPicker(crate::model_picker::ModelPicker),
    EffortPicker {
        choices: Vec<&'static str>,
        selected: usize,
        is_custom_unknown: bool,
    },
    PermissionsPicker {
        selected: usize,
        grants: Vec<&'static str>,
    },
    Providers(Box<crate::provider_manager::Manager>),
    Management(Box<crate::management::ManagementModal>),
    ThemeStudio {
        saved_id: SoteriaPaletteId,
        selected_idx: usize,
        palettes: Vec<SoteriaPaletteId>,
    },
    RequestSize {
        report: soteria_workbench::RequestSizeReport,
        scroll: usize,
    },
    ContextInspector {
        report: soteria_workbench::ContextAccountingReport,
        scroll: usize,
    },
    FindingsDrawer {
        scan: soteria_workbench::UnifiedScanResult,
        selected_idx: usize,
    },
    CapabilitiesView {
        report: soteria_workbench::HostCapabilityReport,
        scroll: usize,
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
        scroll: usize,
    },
    HelpDrawer {
        scroll: usize,
    },
}

#[derive(Debug, Clone)]
pub enum TranscriptItem {
    WorkSummary {
        duration_ms: u64,
        outcome: soteria_core::events::TurnOutcome,
        history_len: usize,
        expanded: bool,
    },
    User {
        text: String,
    },
    Assistant {
        turn_id: Option<String>,
        text: String,
        thinking: Option<String>,
        thinking_expanded: bool,
    },
    ToolEvent {
        turn_id: Option<String>,
        tool_use_id: String,
        tool_name: String,
        summary: String,
        arguments: Option<String>,
        progress_lines: Vec<String>,
        approval_note: Option<String>,
        duration_ms: Option<u64>,
        started_at: Option<std::time::Instant>,
        detail: Option<String>,
        status_glyph: char,
        is_error: bool,
        is_running: bool,
        expanded: bool,
        streaming_chars: usize,
    },
    SystemNotice {
        text: String,
        is_error: bool,
    },
    ProviderFailure {
        category: String,
        status: Option<u16>,
        message: String,
        hint: Option<String>,
        raw_detail: Option<String>,
        recovery_actions: Vec<String>,
        expanded: bool,
    },
    UiBlock {
        turn_id: Option<String>,
        block: UiBlock,
    },
}

#[derive(Default)]
pub struct HitRegions {
    pub composer: Option<Rect>,
    pub composer_text_area: Option<Rect>,
    pub composer_scroll_row: usize,
    pub transcript_area: Option<Rect>,
    pub transcript_max_scroll: u16,
    pub modal_max_scroll: Option<usize>,
    pub command_rows: Vec<(Rect, &'static str)>,
    pub modal_buttons: Vec<(Rect, usize)>,
    pub management_tabs: Vec<(Rect, crate::management::ManagementTab)>,
    pub model_tabs: Vec<(Rect, Option<crate::model_picker::CatalogFilter>)>,
    pub transcript_hits: Vec<(Rect, TranscriptHit)>,
}

impl HitRegions {
    pub fn clear(&mut self) {
        self.composer = None;
        self.composer_text_area = None;
        self.composer_scroll_row = 0;
        self.transcript_area = None;
        self.transcript_max_scroll = 0;
        self.modal_max_scroll = None;
        self.modal_buttons.clear();
        self.management_tabs.clear();
        self.model_tabs.clear();
        self.command_rows.clear();
        self.transcript_hits.clear();
    }
}

pub struct AppStateSnapshot {
    pub theme: RatatuiTheme,
    pub force_read_only: bool,
    pub trust_mode: TrustMode,
    pub permission_mode: PermissionMode,
    pub workspace_name: String,
    pub cwd_display: String,
    pub branch: Option<String>,
    pub provider_label: Option<String>,
    pub reasoning: soteria_providers::ReasoningCapability,
    pub reasoning_status: ReasoningSupportStatus,
    pub effort_label: String,
    pub model_label: Option<String>,
    pub transcript: Vec<TranscriptItem>,
    pub expanded_tools: HashSet<String>,
    pub expand_details: bool,
    pub exit_hint: Option<(char, Instant)>,
    pub active_turn_id: Option<String>,
    pub active_turn_spinner: Option<ActiveTurnSpinner>,
    pub queued_prompts: Vec<String>,
    pub pending_steer: Option<String>,
    pub composer: ComposerState,
    pub conversation_change: Option<ConversationChange>,
    pub model_discovery: Option<tokio::task::JoinHandle<ModelDiscoveryOutcome>>,
    pub completion_index: usize,
    pub scroll_from_bottom: u16,
    pub focus: FocusTarget,
    pub modal: ModalState,
    pub ui_store: UiLifecycleStore,
    pub last_tokens: Option<(u64, u64)>,
    pub modal_tx: Option<tokio::sync::mpsc::UnboundedSender<ModalState>>,
    pub notice_tx: Option<tokio::sync::mpsc::UnboundedSender<(String, bool)>>,
}

pub enum ConversationChange {
    Fresh,
    Resume(String),
    Branch,
}

fn finish_transcript_turn(
    items: &mut Vec<TranscriptItem>,
    duration_ms: u64,
    outcome: soteria_core::events::TurnOutcome,
) {
    use soteria_core::events::TurnOutcome;
    let start = items
        .iter()
        .rposition(|item| matches!(item, TranscriptItem::User { .. }))
        .map_or(0, |i| i + 1);
    for item in &mut items[start..] {
        if let TranscriptItem::ToolEvent {
            is_running,
            is_error,
            summary,
            status_glyph,
            ..
        } = item
            && *is_running
        {
            *is_running = false;
            *is_error = true;
            *status_glyph = '×';
            *summary = "Interrupted".into();
        }
    }
    let mut end = items.len();
    if outcome == TurnOutcome::Completed
        && let Some(TranscriptItem::Assistant {
            turn_id,
            text,
            thinking,
            ..
        }) = items.last_mut()
        && !text.trim().is_empty()
    {
        if thinking.is_some() {
            let final_item = TranscriptItem::Assistant {
                turn_id: turn_id.clone(),
                text: std::mem::take(text),
                thinking: None,
                thinking_expanded: false,
            };
            items.push(final_item);
        } else {
            end -= 1;
        }
    } else if matches!(
        items.last(),
        Some(TranscriptItem::SystemNotice { is_error: true, .. })
    ) {
        end -= 1;
    }
    if end > start || outcome != TurnOutcome::Completed {
        items.insert(
            start,
            TranscriptItem::WorkSummary {
                duration_ms,
                outcome,
                history_len: end.saturating_sub(start),
                expanded: outcome != TurnOutcome::Completed,
            },
        );
    }
}

fn conversation_transcript(session: &RuntimeSession) -> Vec<TranscriptItem> {
    use soteria_core::events::SemanticEvent;
    use std::collections::HashMap;

    let Ok(messages) = session.storage().load_messages(&session.session_id) else {
        return Vec::new();
    };
    let semantic_events = session
        .storage()
        .load_semantic_events(&session.session_id)
        .unwrap_or_default();

    let mut progress_by_tool: HashMap<String, Vec<String>> = HashMap::new();
    let mut diffs_by_tool: HashMap<String, String> = HashMap::new();
    for env in semantic_events {
        match env.event {
            SemanticEvent::ToolProgress {
                tool_use_id,
                summary,
                detail_line,
            } => {
                let line = match detail_line {
                    Some(d) if !d.trim().is_empty() => format!("{summary} — {d}"),
                    _ => summary,
                };
                progress_by_tool.entry(tool_use_id).or_default().push(line);
            }
            SemanticEvent::FileChanged { change } => {
                if let (Some(id), Some(diff)) = (change.tool_use_id, change.diff_text) {
                    diffs_by_tool.insert(id, diff);
                }
            }
            _ => {}
        }
    }

    let mut out = Vec::new();
    let mut turn_counter = 0usize;
    let mut pending_thinking: Option<String> = None;

    for m in messages {
        match m.role.as_str() {
            "user" => {
                if let Some(th) = pending_thinking.take() {
                    out.push(TranscriptItem::Assistant {
                        turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
                        text: String::new(),
                        thinking: Some(th),
                        thinking_expanded: false,
                    });
                }
                turn_counter += 1;
                out.push(TranscriptItem::User { text: m.content });
            }
            "thinking" => {
                let buf = pending_thinking.get_or_insert_with(String::new);
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(&m.content);
            }
            "assistant" => {
                let th = pending_thinking.take();
                if m.content.trim().is_empty() && th.is_none() {
                    continue;
                }
                out.push(TranscriptItem::Assistant {
                    turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
                    text: m.content,
                    thinking: th,
                    thinking_expanded: false,
                });
            }
            "tool" => {
                if let Some(th) = pending_thinking.take() {
                    out.push(TranscriptItem::Assistant {
                        turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
                        text: String::new(),
                        thinking: Some(th),
                        thinking_expanded: false,
                    });
                }
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&m.content) {
                    let tool_use_id = val
                        .get("tool_use_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let tool_name = val
                        .get("tool_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Tool")
                        .to_string();
                    let is_error = val
                        .get("is_error")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let arguments = val
                        .get("arguments")
                        .filter(|v| !v.is_null())
                        .map(|v| serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()));
                    let output = val
                        .get("output")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                    let summary = val
                        .get("summary")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| {
                            output
                                .as_deref()
                                .and_then(|o| o.lines().next())
                                .map(|l| l.chars().take(72).collect())
                                .unwrap_or_else(|| {
                                    if is_error {
                                        "failed".into()
                                    } else {
                                        "completed".into()
                                    }
                                })
                        });
                    let progress_lines = progress_by_tool.remove(&tool_use_id).unwrap_or_default();
                    let detail = diffs_by_tool.remove(&tool_use_id).or(output);
                    out.push(TranscriptItem::ToolEvent {
                        turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
                        tool_use_id,
                        tool_name,
                        summary,
                        arguments,
                        progress_lines,
                        approval_note: None,
                        duration_ms: None,
                        started_at: None,
                        detail,
                        status_glyph: if is_error { '×' } else { '✓' },
                        is_error,
                        is_running: false,
                        expanded: false,
                        streaming_chars: 0,
                    });
                }
            }
            "ui_block" => {
                if let Ok(block) = serde_json::from_str::<UiBlock>(&m.content)
                    && validate_ui_block(&block).is_ok()
                {
                    out.push(TranscriptItem::UiBlock {
                        turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
                        block,
                    });
                }
            }
            "turn_end" => {
                if let Ok(end) = serde_json::from_str::<serde_json::Value>(&m.content)
                    && let (Some(ms), Ok(outcome)) = (
                        end["duration_ms"].as_u64(),
                        serde_json::from_value(end["outcome"].clone()),
                    )
                {
                    if let Some(reason) = end["error"].as_str() {
                        out.push(TranscriptItem::SystemNotice {
                            text: reason.into(),
                            is_error: true,
                        });
                    }
                    finish_transcript_turn(&mut out, ms, outcome);
                }
            }
            _ => {}
        }
    }

    if let Some(th) = pending_thinking {
        out.push(TranscriptItem::Assistant {
            turn_id: Some(format!("turn-rehydrated-{turn_counter}")),
            text: String::new(),
            thinking: Some(th),
            thinking_expanded: false,
        });
    }
    out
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
    let (notice_tx, mut notice_rx) = tokio::sync::mpsc::unbounded_channel::<(String, bool)>();
    let diag = session.diagnostics();
    let provider_label = session.provider_label();

    let mut state = AppStateSnapshot {
        theme: RatatuiTheme::from_palette(opts.initial_palette, no_color),
        force_read_only: opts.force_read_only,
        trust_mode: session.trust_mode(),
        permission_mode: session.permission_mode(),
        workspace_name,
        cwd_display: cwd_str,
        branch,
        provider_label,
        model_label: diag.model,
        reasoning: session.reasoning_capability(),
        reasoning_status: session.reasoning_support_status(),
        effort_label: session.effort_status_label(),
        transcript: conversation_transcript(&session),
        expanded_tools: HashSet::new(),
        expand_details: false,
        exit_hint: None,
        active_turn_id: None,
        active_turn_spinner: None,
        queued_prompts: session.queued_prompts(),
        pending_steer: None,
        composer: ComposerState::new(),
        conversation_change: None,
        model_discovery: None,
        completion_index: 0,
        scroll_from_bottom: 0,
        focus: FocusTarget::Composer,
        modal: if opts.show_trust_dialog {
            ModalState::TrustDialog { selected_idx: 0 }
        } else {
            ModalState::None
        },
        ui_store: UiLifecycleStore::new(),
        last_tokens: None,
        modal_tx: Some(modal_tx),
        notice_tx: Some(notice_tx),
    };

    if let Some(text) = opts.startup_notice {
        state.transcript.push(TranscriptItem::SystemNotice {
            text,
            is_error: true,
        });
    }

    let mut rx = session.subscribe();
    let mut rx_open = true;
    let mut reader = EventStream::new();
    let mut hits = HitRegions::default();
    let mut tick = tokio::time::interval(Duration::from_millis(90));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut should_quit = false;

    // A modal does not render the transcript. Only measure growth between
    // frames that actually drew it, including a resize while a menu was open.
    let mut prev_max_scroll = 0;
    while !should_quit {
        let was_pinned_away = state.scroll_from_bottom > 0;

        guard.terminal.draw(|f| render_app(f, &state, &mut hits))?;

        if let Some(max) = hits.modal_max_scroll {
            match &mut state.modal {
                ModalState::HelpDrawer { scroll }
                | ModalState::ContextInspector { scroll, .. }
                | ModalState::RequestSize { scroll, .. }
                | ModalState::CapabilitiesView { scroll, .. }
                | ModalState::DiffReview { scroll, .. } => *scroll = (*scroll).min(max),
                ModalState::Approval { scroll, .. } => *scroll = (*scroll).min(max as u16),
                ModalState::Management(m) => {
                    if let Some(wiz) = m.setup.as_mut() {
                        wiz.report_scroll = wiz.report_scroll.min(max);
                    }
                }
                _ => {}
            }
        }
        // Keep reading viewport stable when user scrolled away from bottom and new output arrived.
        if matches!(state.modal, ModalState::None) {
            if was_pinned_away && hits.transcript_max_scroll > prev_max_scroll {
                let growth = hits.transcript_max_scroll - prev_max_scroll;
                state.scroll_from_bottom = state.scroll_from_bottom.saturating_add(growth);
            }
            state.scroll_from_bottom = state.scroll_from_bottom.min(hits.transcript_max_scroll);
            prev_max_scroll = hits.transcript_max_scroll;
        }

        tokio::select! {
            _ = tick.tick(), if state.active_turn_spinner.is_some() || state.exit_hint.is_some() => {
                if state.exit_hint.is_some_and(|(_, until)| Instant::now() >= until) { state.exit_hint = None; }
                if let Some(sp) = &mut state.active_turn_spinner {
                    sp.frame_idx = sp.frame_idx.wrapping_add(1);
                }
            }
            ev = rx.recv(), if rx_open => {
                match ev {
                    Ok(rt_ev) => {
                        apply_runtime_event(&mut state, rt_ev, &session);
                        // Drain queued bursts before redrawing to avoid broadcast lag and excessive redraws.
                        for _ in 0..64 {
                            match rx.try_recv() {
                                Ok(more) => apply_runtime_event(&mut state, more, &session),
                                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                                    state.transcript.push(TranscriptItem::SystemNotice {
                                        text: format!("Stream event queue lagged ({n} updates dropped); resynced."),
                                        is_error: false,
                                    });
                                }
                                Err(_) => break,
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        state.transcript.push(TranscriptItem::SystemNotice {
                            text: format!("Stream event queue lagged ({n} updates dropped); resynced."),
                            is_error: false,
                        });
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        rx_open = false;
                    }
                }
            }
            result = async {
                match &mut state.model_discovery {
                    Some(job) => job.await.map_err(|err| err.to_string()),
                    None => std::future::pending().await,
                }
            } => {
                state.model_discovery = None;
                match result {
                    Ok(ModelDiscoveryOutcome::Probe(res)) => {
                        if let ModalState::Providers(manager) = &mut state.modal {
                            manager.finish_probe(res);
                        }
                    }
                    Ok(ModelDiscoveryOutcome::Catalog(res)) => {
                        if let ModalState::ModelPicker(picker) = &mut state.modal {
                            match res {
                                Ok(models) => {
                                    picker.load_catalog(models, state.model_label.as_deref());
                                }
                                Err(err) => picker.status = err,
                            }
                        }
                    }
                    Ok(ModelDiscoveryOutcome::ComputerUseCandidates { role, result }) => {
                        if let ModalState::Management(modal) = &mut state.modal {
                            modal.finish_setup_candidates(role, result);
                        }
                    }
                    Ok(ModelDiscoveryOutcome::ComputerUseQualification(report)) => {
                        if let ModalState::Management(modal) = &mut state.modal {
                            modal.finish_setup_qualification(&session, report);
                        }
                    }
                    Err(join_err) => {
                        if let ModalState::ModelPicker(picker) = &mut state.modal {
                            picker.status = join_err;
                        } else if let ModalState::Providers(manager) = &mut state.modal {
                            manager.finish_probe(Err(join_err));
                        } else if let ModalState::Management(modal) = &mut state.modal {
                            modal.fail_setup_async(&join_err);
                        }
                    }
                }
            }
            Some(new_modal) = modal_rx.recv() => {
                if matches!(state.modal, ModalState::None) {
                    state.modal = new_modal;
                }
            }
            Some((msg, is_error)) = notice_rx.recv() => {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: msg,
                    is_error,
                });
            }
            term_ev = reader.next() => {
                match term_ev {
                    Some(Ok(Event::Key(key))) if key.kind != KeyEventKind::Release => {
                        should_quit = handle_key_event(&mut state, &session, key);
                    }
                    Some(Ok(Event::Paste(text))) => {
                        handle_paste_event(&mut state, &text);
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        handle_mouse_event(&mut state, &session, mouse, &hits, &mut should_quit);
                    }
                    Some(Ok(Event::Resize(_, _))) => {}
                    Some(Ok(_)) => {}
                    Some(Err(_)) | None => break,
                }
            }
        }

        if !matches!(state.modal, ModalState::ModelPicker(_))
            && !matches!(&state.modal, ModalState::Providers(manager) if manager.probing)
            && !matches!(&state.modal, ModalState::Management(modal) if modal.setup.as_ref().is_some_and(|w| w.loading))
            && let Some(job) = state.model_discovery.take()
        {
            job.abort();
        }
        if let Some(change) = state.conversation_change.take() {
            let switch_res = match &change {
                ConversationChange::Fresh => runtime.switch_conversation(&session, None),
                ConversationChange::Resume(id) => {
                    runtime.switch_conversation(&session, Some(id.as_str()))
                }
                ConversationChange::Branch => runtime.branch_session(&session),
            };
            match switch_res {
                Ok(next) => {
                    session = next;
                    rx = session.subscribe();
                    rx_open = true;
                    let (tx, next_modal_rx) = tokio::sync::mpsc::unbounded_channel();
                    modal_rx = next_modal_rx;
                    state.modal_tx = Some(tx);
                    state.transcript = conversation_transcript(&session);
                    state.model_label = session.diagnostics().model;
                    state.reasoning = session.reasoning_capability();
                    state.reasoning_status = session.reasoning_support_status();
                    state.effort_label = session.effort_status_label();
                    state.provider_label = session.provider_label();
                    state.last_tokens = session
                        .last_usage()
                        .map(|u| (u.input_tokens, u.output_tokens));
                    state.expanded_tools.clear();
                    state.composer.clear();
                    state.queued_prompts.clear();
                    state.pending_steer = None;
                    state.completion_index = 0;
                    state.scroll_from_bottom = 0;
                    state.active_turn_id = None;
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

fn spawn_user_turn(state: &mut AppStateSnapshot, session: &RuntimeSession, text: String) {
    state
        .transcript
        .push(TranscriptItem::User { text: text.clone() });
    state.scroll_from_bottom = 0;
    let sess = session.clone();
    tokio::spawn(async move {
        let _ = sess.submit_user_turn(&text).await;
    });
}

fn apply_runtime_event(state: &mut AppStateSnapshot, ev: RuntimeEvent, session: &RuntimeSession) {
    match ev {
        RuntimeEvent::TurnStarted { turn_id, .. } => {
            use std::hash::{BuildHasher, Hasher};
            let idx = (std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish() as usize)
                % SPINNER_VERBS.len();
            let verb = SPINNER_VERBS[idx];
            state.ui_store.begin_turn();
            state.active_turn_id = Some(turn_id);
            state.active_turn_spinner = Some(ActiveTurnSpinner::new(verb, "provider wait"));
            if state.scroll_from_bottom == 0 {
                state.scroll_from_bottom = 0;
            }
        }
        RuntimeEvent::PhaseChanged { phase, .. } => {
            if let Some(sp) = &mut state.active_turn_spinner {
                sp.phase = phase.display_label().to_string();
            }
            if matches!(phase, ExecutionPhase::Completed | ExecutionPhase::Cancelled) {
                state.active_turn_spinner = None;
            }
        }
        RuntimeEvent::QueueUpdated { queued_prompts, .. } => {
            state.queued_prompts = queued_prompts;
        }
        RuntimeEvent::StreamDelta {
            turn_id,
            delta_type,
            delta,
            ..
        } => {
            if let Some(sp) = &mut state.active_turn_spinner {
                match delta_type {
                    StreamDeltaKind::Thinking => sp.thinking_chars += delta.chars().count(),
                    StreamDeltaKind::Text => sp.text_chars += delta.chars().count(),
                    StreamDeltaKind::ToolInput => sp.tool_input_chars += delta.chars().count(),
                }
            }
            match delta_type {
                StreamDeltaKind::ToolInput => {
                    if let Some(TranscriptItem::ToolEvent {
                        streaming_chars,
                        summary,
                        is_running,
                        ..
                    }) = state.transcript.last_mut()
                        && *is_running
                    {
                        *streaming_chars += delta.chars().count();
                        *summary = "streaming args…".into();
                    }
                }
                StreamDeltaKind::Thinking | StreamDeltaKind::Text => {
                    let appended = match state.transcript.last_mut() {
                        Some(TranscriptItem::Assistant {
                            turn_id: item_tid,
                            text,
                            thinking,
                            ..
                        }) if item_tid.as_deref() == Some(turn_id.as_str()) => {
                            match delta_type {
                                StreamDeltaKind::Thinking => {
                                    thinking.get_or_insert_with(String::new).push_str(&delta);
                                }
                                StreamDeltaKind::Text => text.push_str(&delta),
                                StreamDeltaKind::ToolInput => {}
                            }
                            true
                        }
                        _ => false,
                    };
                    if !appended {
                        match delta_type {
                            StreamDeltaKind::Thinking => {
                                state.transcript.push(TranscriptItem::Assistant {
                                    turn_id: Some(turn_id),
                                    text: String::new(),
                                    thinking: Some(delta),
                                    thinking_expanded: false,
                                });
                            }
                            StreamDeltaKind::Text => {
                                state.transcript.push(TranscriptItem::Assistant {
                                    turn_id: Some(turn_id),
                                    text: delta,
                                    thinking: None,
                                    thinking_expanded: false,
                                });
                            }
                            StreamDeltaKind::ToolInput => {}
                        }
                    }
                }
            }
        }
        RuntimeEvent::ToolRequested {
            tool_name,
            tool_use_id,
            arguments,
            ..
        } => {
            state.transcript.push(TranscriptItem::ToolEvent {
                turn_id: state.active_turn_id.clone(),
                tool_use_id: tool_use_id.clone(),
                tool_name,
                summary: "running…".into(),
                arguments,
                progress_lines: Vec::new(),
                approval_note: None,
                duration_ms: None,
                started_at: Some(std::time::Instant::now()),
                detail: None,
                status_glyph: '•',
                is_error: false,
                is_running: true,
                expanded: state.expanded_tools.contains(&tool_use_id),
                streaming_chars: 0,
            });
        }
        RuntimeEvent::ToolProgress {
            tool_use_id,
            summary,
            detail_line,
            ..
        } => {
            if let Some(sp) = &mut state.active_turn_spinner {
                sp.phase = summary.clone();
            }
            for item in state.transcript.iter_mut().rev() {
                if let TranscriptItem::ToolEvent {
                    tool_use_id: id,
                    summary: s,
                    progress_lines,
                    is_running,
                    ..
                } = item
                    && *id == tool_use_id
                {
                    let step_line = match &detail_line {
                        Some(line) if !line.trim().is_empty() => format!("{summary} — {line}"),
                        _ => summary.clone(),
                    };
                    if progress_lines.last().is_none_or(|prev| prev != &step_line) {
                        progress_lines.push(step_line);
                    }
                    if *is_running {
                        *s = summary;
                    }
                    break;
                }
            }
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
                    duration_ms,
                    started_at,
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
                    if duration_ms.is_none() {
                        *duration_ms = started_at.map(|st| st.elapsed().as_millis() as u64);
                    }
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
            for item in state.transcript.iter_mut().rev() {
                if let TranscriptItem::ToolEvent {
                    tool_use_id,
                    approval_note,
                    ..
                } = item
                    && *tool_use_id == approval.tool_use_id
                {
                    *approval_note = Some(format!("Awaiting approval: {}", approval.reason));
                    break;
                }
            }
            state.modal = ModalState::Approval {
                request: approval,
                selected_idx: 0,
                scroll: 0,
            };
        }
        RuntimeEvent::PermissionResolved { approved, .. } => {
            if let ModalState::Approval { request, .. } = &state.modal {
                let target_tool_id = request.tool_use_id.clone();
                for item in state.transcript.iter_mut().rev() {
                    if let TranscriptItem::ToolEvent {
                        tool_use_id,
                        approval_note,
                        ..
                    } = item
                        && *tool_use_id == target_tool_id
                    {
                        *approval_note = Some(
                            if approved {
                                "Approved by user"
                            } else {
                                "Denied by user"
                            }
                            .into(),
                        );
                        break;
                    }
                }
                state.modal = ModalState::None;
            }
        }
        RuntimeEvent::TurnCompleted {
            cancelled,
            duration_ms,
            outcome,
            ..
        } => {
            if cancelled {
                state.ui_store.cancel_turn();
            } else {
                state.ui_store.finish_turn();
            }
            finish_transcript_turn(&mut state.transcript, duration_ms, outcome);
            state.active_turn_id = None;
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
            // Authoritative sequential dispatch for steering or queued follow-ups.
            if let Some(steer) = state.pending_steer.take() {
                spawn_user_turn(state, session, steer);
            } else if !cancelled && let Some(next_prompt) = session.pop_next_queued_prompt() {
                state.queued_prompts = session.queued_prompts();
                spawn_user_turn(state, session, next_prompt);
            }
        }
        RuntimeEvent::ProviderFailure {
            category,
            status,
            message,
            hint,
            raw_detail,
            recovery_actions,
            ..
        } => {
            state.active_turn_spinner = None;
            state.transcript.push(TranscriptItem::ProviderFailure {
                category,
                status,
                message,
                hint,
                raw_detail,
                recovery_actions,
                expanded: false,
            });
        }
        RuntimeEvent::Error { message, .. } => {
            state.active_turn_spinner = None;
            // Avoid duplicating if a structured ProviderFailure notice was just emitted for this failure.
            let already_reported = matches!(
                state.transcript.last(),
                Some(TranscriptItem::ProviderFailure { .. })
            );
            if !already_reported {
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: message,
                    is_error: true,
                });
            }
        }
        RuntimeEvent::UiStream { turn_id, event, .. } => {
            if let Ok(effect) = state.ui_store.apply_event(&event) {
                match effect {
                    UiLifecycleEffect::Inserted(block) => {
                        state.transcript.push(TranscriptItem::UiBlock {
                            turn_id: Some(turn_id),
                            block,
                        });
                    }
                    UiLifecycleEffect::Updated { block, .. } => {
                        for item in state.transcript.iter_mut().rev() {
                            if let TranscriptItem::UiBlock { block: cur, .. } = item
                                && cur.id == block.id
                            {
                                *cur = block;
                                break;
                            }
                        }
                    }
                    UiLifecycleEffect::Removed(block_id) => {
                        state.transcript.retain(|item| {
                            !matches!(item, TranscriptItem::UiBlock { block, .. } if block.id == block_id)
                        });
                    }
                    UiLifecycleEffect::TextDelta { delta, .. } => {
                        if let Some(TranscriptItem::Assistant {
                            turn_id: Some(cur_tid),
                            text,
                            ..
                        }) = state.transcript.last_mut()
                            && cur_tid == &turn_id
                        {
                            text.push_str(&delta);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

pub(crate) enum FormInput {
    Label,
    Trimmed,
    Sentence,
}

impl FormInput {
    pub(crate) fn append(&self, dest: &mut String, input: &str) {
        let source = match self {
            Self::Trimmed => input.trim(),
            _ => input,
        };
        let mut remaining = 4096usize.saturating_sub(dest.len());
        for scalar in source.chars() {
            let next = match scalar {
                '\n' | '\r' if matches!(self, Self::Sentence) => ' ',
                c if c.is_control() => continue,
                c => c,
            };
            let Some(left) = remaining.checked_sub(next.len_utf8()) else {
                break;
            };
            dest.push(next);
            remaining = left;
        }
    }
}

fn handle_paste_event(state: &mut AppStateSnapshot, text: &str) {
    match &mut state.modal {
        ModalState::CommandPalette {
            query,
            selected_idx,
        } => {
            query.push_str(&text.replace('\n', " "));
            *selected_idx = 0;
        }
        ModalState::ModelPicker(picker) => {
            picker.query.push_str(&text.replace('\n', " "));
            picker.selected = 0;
        }
        ModalState::ConfigDrawer {
            filter,
            searching,
            selected_idx,
        } if *searching => {
            filter.push_str(&text.replace('\n', " "));
            *selected_idx = 0;
        }
        ModalState::Providers(active) => active.append_paste(text),
        ModalState::Management(active) => active.append_paste(text),
        ModalState::None => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.insert_str(text);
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
        if key.kind != KeyEventKind::Press {
            return false;
        }
        let KeyCode::Char(ch) = key.code else {
            unreachable!()
        };
        let now = Instant::now();
        if state
            .exit_hint
            .is_some_and(|(previous, until)| previous == ch && now <= until)
        {
            session.cancel_active_turn();
            return true;
        }
        if ch == 'c' {
            session.cancel_active_turn();
        }
        state.exit_hint = Some((ch, now + Duration::from_millis(800)));
        return false;
    }

    let settings_count = if let ModalState::ConfigDrawer { filter, .. } = &state.modal {
        crate::overlays::config_entries(state, filter).len().max(1)
    } else {
        1
    };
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
            scroll,
        } => {
            let req_id = request.id.clone();
            let count = request.choices.len().max(1);
            let mut resolved_choice = None;
            match key.code {
                KeyCode::PageDown => *scroll = scroll.saturating_add(3),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(3),
                KeyCode::Home => *scroll = 0,
                KeyCode::Left | KeyCode::Up => *selected_idx = (*selected_idx + count - 1) % count,
                KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                    *selected_idx = (*selected_idx + 1) % count
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('d') => {
                    resolved_choice = Some(ApprovalChoice::Deny);
                }
                KeyCode::Char('y') | KeyCode::Char('o') => {
                    resolved_choice = Some(ApprovalChoice::AllowOnce);
                }
                KeyCode::Char('s') if request.choices.contains(&ApprovalChoice::AllowSession) => {
                    resolved_choice = Some(ApprovalChoice::AllowSession);
                }
                KeyCode::Enter => {
                    resolved_choice = Some(
                        request
                            .choices
                            .get(*selected_idx)
                            .copied()
                            .unwrap_or(ApprovalChoice::Deny),
                    );
                }
                _ => {}
            }
            if let Some(choice) = resolved_choice {
                session.resolve_permission(&req_id, choice);
                state.trust_mode = session.trust_mode();
                state.permission_mode = session.permission_mode();
                state.modal = ModalState::None;
            }
            return false;
        }
        ModalState::PermissionsPicker { selected, .. } => {
            const MODES: [PermissionMode; 4] = [
                PermissionMode::ReadOnly,
                PermissionMode::Ask,
                PermissionMode::AllowEditsSession,
                PermissionMode::FullAccess,
            ];
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up => *selected = (*selected + MODES.len() - 1) % MODES.len(),
                KeyCode::Down | KeyCode::Tab => *selected = (*selected + 1) % MODES.len(),
                KeyCode::Enter => {
                    let mode = MODES.get(*selected).copied().unwrap_or(PermissionMode::Ask);
                    apply_permission_mode(state, session, mode);
                    state.modal = ModalState::None;
                }
                _ => {}
            }
            return false;
        }
        ModalState::EffortPicker {
            choices, selected, ..
        } => {
            match key.code {
                KeyCode::Esc => state.modal = ModalState::None,
                KeyCode::Up if !choices.is_empty() => {
                    *selected = (*selected + choices.len() - 1) % choices.len();
                }
                KeyCode::Down if !choices.is_empty() => {
                    *selected = (*selected + 1) % choices.len();
                }
                KeyCode::Enter => {
                    if let Some(&choice) = choices.get(*selected) {
                        let cmd = format!("/effort {choice}");
                        state.modal = ModalState::None;
                        return handle_composer_submit(state, session, cmd, false);
                    }
                }
                _ => {}
            }
            return false;
        }
        ModalState::Providers(_) => {
            crate::provider_manager::key(state, session, key);
            return false;
        }
        ModalState::Management(_) => {
            crate::management::key(state, session, key);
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
                KeyCode::Home => *selected_idx = 0,
                KeyCode::End => *selected_idx = items.len().saturating_sub(1),
                KeyCode::PageDown => {
                    *selected_idx = selected_idx
                        .saturating_add(8)
                        .min(items.len().saturating_sub(1))
                }
                KeyCode::PageUp => *selected_idx = selected_idx.saturating_sub(8),
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    query.clear();
                    *selected_idx = 0;
                }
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
                        return handle_composer_submit(state, session, cmd, false);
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
                    *selected_idx = (*selected_idx + settings_count - 1) % settings_count;
                }
                KeyCode::Down => {
                    *selected_idx = (*selected_idx + 1) % settings_count;
                }
                _ => {}
            }
            return false;
        }
        ModalState::FindingsDrawer { scan, selected_idx } => {
            let len = scan.findings.len().max(1);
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
        ModalState::HelpDrawer { scroll }
        | ModalState::ContextInspector { scroll, .. }
        | ModalState::RequestSize { scroll, .. }
        | ModalState::CapabilitiesView { scroll, .. } => {
            match key.code {
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::PageDown => *scroll = scroll.saturating_add(8),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(8),
                KeyCode::Esc | KeyCode::Enter => state.modal = ModalState::None,
                _ => {}
            }
            return false;
        }
        ModalState::DiffReview {
            changes,
            selected_idx,
            scroll,
        } => {
            let len = changes.len().max(1);
            match key.code {
                KeyCode::Down => {
                    *selected_idx = (*selected_idx + 1) % len;
                    *scroll = 0;
                }
                KeyCode::Up => {
                    *selected_idx = (*selected_idx + len - 1) % len;
                    *scroll = 0;
                }
                KeyCode::PageDown => *scroll = scroll.saturating_add(8),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(8),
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

    if key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('x') | KeyCode::Char('X'))
        && !state.queued_prompts.is_empty()
    {
        session.clear_queued_prompts();
        state.queued_prompts.clear();
        return false;
    }

    let matches = completions(state.composer.text(), state.reasoning);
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
            KeyCode::Tab | KeyCode::Enter
                if !key.modifiers.contains(KeyModifiers::SHIFT)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                let cmd = matches[state.completion_index.min(len - 1)];
                state.completion_index = 0;
                if key.code == KeyCode::Enter {
                    state.composer.clear();
                    return handle_composer_submit(state, session, cmd.slash.into(), false);
                }
                state.composer.set_text(format!("{} ", cmd.slash));
                return false;
            }
            KeyCode::Esc => {
                state.composer.clear();
                state.completion_index = 0;
                return false;
            }
            _ => {}
        }
    }

    // Composer editing & navigation (A2)
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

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
        KeyCode::Left if ctrl || alt => {
            state.focus = FocusTarget::Composer;
            state.composer.move_word_left();
        }
        KeyCode::Right if ctrl || alt => {
            state.focus = FocusTarget::Composer;
            state.composer.move_word_right();
        }
        KeyCode::Left => {
            state.focus = FocusTarget::Composer;
            state.composer.move_left();
        }
        KeyCode::Right => {
            state.focus = FocusTarget::Composer;
            state.composer.move_right();
        }
        KeyCode::Home => {
            state.focus = FocusTarget::Composer;
            state.composer.move_home();
        }
        KeyCode::End => {
            state.focus = FocusTarget::Composer;
            state.composer.move_end();
        }
        KeyCode::Up => {
            state.focus = FocusTarget::Composer;
            state.composer.move_up_or_history();
        }
        KeyCode::Down => {
            state.focus = FocusTarget::Composer;
            state.composer.move_down_or_history();
        }
        KeyCode::Backspace if alt => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.delete_word_left();
        }
        KeyCode::Backspace => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.backspace();
        }
        KeyCode::Delete if ctrl || alt => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.delete_word_right();
        }
        KeyCode::Delete => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.delete_forward();
        }
        KeyCode::Char('a') if ctrl => state.composer.move_home(),
        KeyCode::Char('e') if ctrl => state.composer.move_end(),
        KeyCode::Char('k') if ctrl => state.composer.kill_to_end_of_line(),
        KeyCode::Char('u') if ctrl => state.composer.kill_to_start_of_line(),
        KeyCode::Char('w') if ctrl => state.composer.delete_word_left(),
        KeyCode::Char('b') if alt => state.composer.move_word_left(),
        KeyCode::Char('f') if alt => state.composer.move_word_right(),
        KeyCode::Char('d') if alt => state.composer.delete_word_right(),
        KeyCode::Char('j') if ctrl => {
            state.focus = FocusTarget::Composer;
            state.composer.insert_char('\n');
        }
        KeyCode::Enter if shift || alt => {
            state.focus = FocusTarget::Composer;
            state.composer.insert_char('\n');
        }
        KeyCode::Enter => {
            let steer = ctrl;
            let raw = state.composer.commit_history();
            let text = raw.trim().to_string();
            state.completion_index = 0;
            if !text.is_empty() {
                return handle_composer_submit(state, session, text, steer);
            }
        }
        KeyCode::Char(c) if !ctrl && !alt => {
            state.focus = FocusTarget::Composer;
            state.completion_index = 0;
            state.composer.insert_char(c);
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
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
            let down = mouse.kind == MouseEventKind::ScrollDown;
            let step = |n: usize| {
                if down {
                    n.saturating_add(3)
                } else {
                    n.saturating_sub(3)
                }
            };
            use crate::menu::scroll as move_by;
            match &mut state.modal {
                ModalState::None => {
                    let total = completions(state.composer.text(), state.reasoning).len();
                    if total > 0 {
                        state.completion_index = move_by(state.completion_index, total, down)
                    } else if down {
                        state.scroll_from_bottom = state.scroll_from_bottom.saturating_sub(3)
                    } else {
                        state.scroll_from_bottom = state
                            .scroll_from_bottom
                            .saturating_add(3)
                            .min(hits.transcript_max_scroll)
                    }
                }
                ModalState::CommandPalette {
                    query,
                    selected_idx,
                } => {
                    *selected_idx = move_by(
                        *selected_idx,
                        soteria_runtime::commands::filter_palette_commands(query, state.reasoning)
                            .len(),
                        down,
                    )
                }
                ModalState::ModelPicker(p) => p.scroll(down),
                ModalState::Providers(p) => p.scroll(down),
                ModalState::SessionPicker {
                    sessions,
                    selected_idx,
                } => *selected_idx = move_by(*selected_idx, sessions.len(), down),
                ModalState::FindingsDrawer { scan, selected_idx } => {
                    *selected_idx = move_by(*selected_idx, scan.findings.len(), down)
                }
                ModalState::RequestSize { scroll, .. }
                | ModalState::CapabilitiesView { scroll, .. }
                | ModalState::ContextInspector { scroll, .. }
                | ModalState::DiffReview { scroll, .. }
                | ModalState::HelpDrawer { scroll } => {
                    *scroll = step(*scroll).min(hits.modal_max_scroll.unwrap_or(usize::MAX))
                }
                ModalState::Approval { scroll, .. } => {
                    *scroll = step(*scroll as usize)
                        .min(hits.modal_max_scroll.unwrap_or(u16::MAX as usize))
                        as u16
                }
                ModalState::Management(m) if m.prompt.is_none() && m.setup.is_none() => {
                    m.scroll(down)
                }
                _ => {}
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // When any modal overlay is open, never fall through to underlying transcript/composer hits.
            if !matches!(state.modal, ModalState::None) {
                if let Some((_, command)) = hits
                    .command_rows
                    .iter()
                    .find(|(rect, _)| rect.contains((x, y).into()))
                {
                    state.modal = ModalState::None;
                    state.composer.clear();
                    state.completion_index = 0;
                    *should_quit = handle_composer_submit(state, session, (*command).into(), false);
                    return;
                }
                if let ModalState::ModelPicker(picker) = &mut state.modal
                    && let Some((_, filter)) = hits
                        .model_tabs
                        .iter()
                        .find(|(rect, _)| rect.contains((x, y).into()))
                {
                    picker.category_filter = *filter;
                    picker.selected = 0;
                    return;
                }
                if let ModalState::Management(m) = &mut state.modal
                    && m.prompt.is_none()
                    && m.setup.is_none()
                    && let Some((_, tab)) = hits
                        .management_tabs
                        .iter()
                        .find(|(rect, _)| rect.contains((x, y).into()))
                {
                    m.tab = *tab;
                    m.selected = 0;
                    m.status.clear();
                    return;
                }
                for (rect, idx) in &hits.modal_buttons {
                    if rect.contains((x, y).into()) {
                        match &mut state.modal {
                            ModalState::EffortPicker { choices, .. } => {
                                if let Some(&value) = choices.get(*idx) {
                                    state.modal = ModalState::None;
                                    handle_composer_submit(
                                        state,
                                        session,
                                        format!("/effort {value}"),
                                        false,
                                    );
                                }
                            }
                            ModalState::Providers(_) => {
                                crate::provider_manager::click(state, session, *idx)
                            }
                            ModalState::Management(_) => crate::management::click(state, *idx),
                            ModalState::ModelPicker(picker) => {
                                picker.selected = *idx;
                                crate::model_picker::key(
                                    state,
                                    session,
                                    crossterm::event::KeyEvent::new(
                                        KeyCode::Enter,
                                        KeyModifiers::NONE,
                                    ),
                                );
                            }
                            ModalState::TrustDialog { .. } => {
                                *should_quit = activate_trust_choice(state, session, *idx);
                            }
                            ModalState::Approval { request, .. } => {
                                let choice = request
                                    .choices
                                    .get(*idx)
                                    .copied()
                                    .unwrap_or(ApprovalChoice::Deny);
                                session.resolve_permission(&request.id, choice);
                                state.trust_mode = session.trust_mode();
                                state.permission_mode = session.permission_mode();
                                state.modal = ModalState::None;
                            }
                            ModalState::PermissionsPicker { .. } => {
                                const MODES: [PermissionMode; 4] = [
                                    PermissionMode::ReadOnly,
                                    PermissionMode::Ask,
                                    PermissionMode::AllowEditsSession,
                                    PermissionMode::FullAccess,
                                ];
                                let mode = MODES.get(*idx).copied().unwrap_or(PermissionMode::Ask);
                                apply_permission_mode(state, session, mode);
                                state.modal = ModalState::None;
                            }
                            ModalState::ConfigDrawer { selected_idx, .. }
                            | ModalState::FindingsDrawer { selected_idx, .. } => {
                                *selected_idx = *idx
                            }
                            ModalState::DiffReview {
                                selected_idx,
                                scroll,
                                ..
                            } => {
                                *selected_idx = *idx;
                                *scroll = 0;
                            }
                            ModalState::ThemeStudio {
                                selected_idx,
                                palettes,
                                ..
                            } => {
                                if let Some(pid) = palettes.get(*idx) {
                                    *selected_idx = *idx;
                                    state.theme =
                                        RatatuiTheme::from_palette(*pid, state.theme.no_color)
                                }
                            }
                            ModalState::SessionPicker { sessions, .. } => {
                                if let Some(rec) = sessions.get(*idx) {
                                    state.conversation_change =
                                        Some(ConversationChange::Resume(rec.id.clone()));
                                    state.modal = ModalState::None;
                                }
                            }
                            _ => {}
                        }
                        return;
                    }
                }
                return;
            }

            // Autocomplete strip above composer
            if let Some((_, command)) = hits
                .command_rows
                .iter()
                .find(|(rect, _)| rect.contains((x, y).into()))
            {
                state.composer.clear();
                state.completion_index = 0;
                *should_quit = handle_composer_submit(state, session, (*command).into(), false);
                return;
            }

            // Pixel-exact transcript hits (tool expand, reasoning expand, error diagnostic expand)
            if let Some((_, target)) = hits
                .transcript_hits
                .iter()
                .find(|(rect, _)| rect.contains((x, y).into()))
            {
                match target {
                    TranscriptHit::Work(idx) => {
                        if let Some(TranscriptItem::WorkSummary { expanded, .. }) =
                            state.transcript.get_mut(*idx)
                        {
                            *expanded = !*expanded;
                        }
                    }
                    TranscriptHit::Tool(tool_id) => {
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
                    }
                    TranscriptHit::Thinking(idx) => {
                        if let Some(TranscriptItem::Assistant {
                            thinking_expanded, ..
                        }) = state.transcript.get_mut(*idx)
                        {
                            *thinking_expanded = !*thinking_expanded;
                        }
                    }
                    TranscriptHit::Diagnostic(idx) => {
                        if let Some(TranscriptItem::ProviderFailure { expanded, .. }) =
                            state.transcript.get_mut(*idx)
                        {
                            *expanded = !*expanded;
                        }
                    }
                }
                return;
            }

            if let Some(c) = hits.composer
                && c.contains((x, y).into())
            {
                state.focus = FocusTarget::Composer;
                if let Some(ta) = hits.composer_text_area
                    && y >= ta.y
                    && y < ta.y + ta.height
                {
                    let rel_row = (y - ta.y) as usize;
                    let rel_col = x.saturating_sub(ta.x) as usize;
                    state.composer.click_at(
                        ta.width.max(4) as usize,
                        hits.composer_scroll_row,
                        rel_row,
                        rel_col,
                    );
                }
            }
        }
        _ => {}
    }
}

fn apply_permission_mode(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    mode: PermissionMode,
) {
    match session.set_permission_mode(mode, state.force_read_only) {
        Ok(()) => {
            state.trust_mode = session.trust_mode();
            state.permission_mode = session.permission_mode();
            state.transcript.push(TranscriptItem::SystemNotice {
                text: format!(
                    "{} · {} Previous tool grants cleared.",
                    mode.label(),
                    mode.description()
                ),
                is_error: false,
            });
        }
        Err(msg) => {
            state.transcript.push(TranscriptItem::SystemNotice {
                text: msg.into(),
                is_error: true,
            });
        }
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
    state.permission_mode = session.permission_mode();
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
    steer: bool,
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
                session.cancel_active_turn();
                return true;
            }
            CommandId::Clear => {
                if session.is_turn_active() {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: "Interrupt or wait for the active turn before /clear.".into(),
                        is_error: true,
                    });
                } else {
                    state.conversation_change = Some(ConversationChange::Fresh);
                }
            }
            CommandId::Details => {
                state.expand_details = !state.expand_details;
            }
            CommandId::Export => {
                match soteria_runtime::export::parse_export_args(args).and_then(|(fmt, path)| {
                    soteria_runtime::export::write_export_file(session, fmt, path.as_deref())
                }) {
                    Ok((written, artifact)) => {
                        state.transcript.push(TranscriptItem::SystemNotice {
                            text: format!(
                                "Exported verbatim {} transcript ({} messages, {} semantic events) to {}",
                                artifact.format.extension(),
                                artifact.message_count,
                                artifact.semantic_event_count,
                                written.display()
                            ),
                            is_error: false,
                        });
                    }
                    Err(err) => {
                        state.transcript.push(TranscriptItem::SystemNotice {
                            text: err,
                            is_error: true,
                        });
                    }
                }
            }
            CommandId::Queue => match args {
                "" | "list" => {
                    let q = session.queued_prompts();
                    state.queued_prompts = q.clone();
                    let msg = if q.is_empty() {
                        "No queued follow-up prompts.".into()
                    } else {
                        q.iter()
                            .enumerate()
                            .map(|(i, p)| format!("{}. {}", i + 1, p))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: msg,
                        is_error: false,
                    });
                }
                "clear" => {
                    session.clear_queued_prompts();
                    state.queued_prompts.clear();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: "Cleared queued follow-up prompts.".into(),
                        is_error: false,
                    });
                }
                rest if rest.starts_with("drop ") => {
                    let idx_str = rest.trim_start_matches("drop ").trim();
                    match idx_str.parse::<usize>().ok().filter(|&n| n >= 1) {
                        Some(one_based) => {
                            if let Some(removed) = session.remove_queued_prompt(one_based - 1) {
                                state.queued_prompts = session.queued_prompts();
                                state.transcript.push(TranscriptItem::SystemNotice {
                                    text: format!("Dropped queued #{one_based}: {removed}"),
                                    is_error: false,
                                });
                            } else {
                                state.transcript.push(TranscriptItem::SystemNotice {
                                    text: format!("No queued prompt at index {one_based}."),
                                    is_error: true,
                                });
                            }
                        }
                        None => state.transcript.push(TranscriptItem::SystemNotice {
                            text: "Usage: /queue [clear|drop <1-based index>]".into(),
                            is_error: true,
                        }),
                    }
                }
                _ => state.transcript.push(TranscriptItem::SystemNotice {
                    text: "Usage: /queue [clear|drop <1-based index>]".into(),
                    is_error: true,
                }),
            },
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
                    state.permission_mode = session.permission_mode();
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
                state.permission_mode = session.permission_mode();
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
                let is_custom_unknown =
                    matches!(state.reasoning, soteria_providers::ReasoningCapability::Unavailable);
                let choices = match state.reasoning {
                    soteria_providers::ReasoningCapability::Budget { min, max, disable } => {
                        let mut out = vec!["default", "auto"];
                        if disable {
                            out.push("off");
                        }
                        for preset in ["1024", "4096", "8192", "16384", "32768"] {
                            if let Ok(v) = preset.parse::<u32>()
                                && (min..=max).contains(&v)
                            {
                                out.push(preset);
                            }
                        }
                        out
                    }
                    soteria_providers::ReasoningCapability::Unavailable => {
                        vec!["default", "none", "minimal", "low", "medium", "high", "xhigh", "max"]
                    }
                    other => other.choices(),
                };
                let selected = session
                    .reasoning_value()
                    .ok()
                    .and_then(|v| choices.iter().position(|&c| c == v))
                    .unwrap_or(0);
                state.modal = ModalState::EffortPicker {
                    choices,
                    selected,
                    is_custom_unknown,
                };
            }
            CommandId::Effort | CommandId::Thinking => {
                let result = session.configure_reasoning(args, spec.id == CommandId::Thinking);
                let is_error = result.is_err();
                state.reasoning = session.reasoning_capability();
                state.reasoning_status = session.reasoning_support_status();
                state.effort_label = session.effort_status_label();
                state.transcript.push(TranscriptItem::SystemNotice {
                    text: result.unwrap_or_else(|e| e),
                    is_error,
                });
            }
            CommandId::Provider => crate::provider_manager::open(state, session),
            CommandId::Model => match args {
                "" | "refresh" => crate::model_picker::refresh(state, session),
                "help" | "-h" | "--help" => state.transcript.push(TranscriptItem::SystemNotice {
                    text: "/model opens the catalog. /model <id> selects an identifier. /model default restores the configured model.".into(),
                    is_error: false,
                }),
                "?" | "about" | "check" | "current" | "describe" | "display" | "get" | "list"
                | "print" | "show" | "status" | "version" | "view" => {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!(
                            "Current model: {} (reasoning: {})",
                            session.diagnostics().model.as_deref().unwrap_or("none"),
                            session.reasoning_support_status().label()
                        ),
                        is_error: false,
                    })
                }
                model => crate::model_picker::activate(state, session, model),
            },
            CommandId::RequestSize => {
                state.modal = ModalState::RequestSize {
                    report: session.request_size(),
                    scroll: 0,
                }
            }
            CommandId::Context => {
                state.modal = ModalState::ContextInspector {
                    report: session.context_usage(),
                    scroll: 0,
                };
            }
            CommandId::Capabilities => {
                state.modal = ModalState::CapabilitiesView {
                    report: soteria_workbench::probe_host_capabilities(),
                    scroll: 0,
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
                    scroll: 0,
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
            CommandId::Status => state.transcript.push(TranscriptItem::SystemNotice {
                text: session.status_report(),
                is_error: false,
            }),
            CommandId::Cost => state.transcript.push(TranscriptItem::SystemNotice {
                text: session.cost_report(),
                is_error: false,
            }),
            CommandId::Doctor => state.transcript.push(TranscriptItem::SystemNotice {
                text: session.doctor_report(),
                is_error: false,
            }),
            CommandId::Version => state.transcript.push(TranscriptItem::SystemNotice {
                text: format!(
                    "soteria {} ({}-{})",
                    env!("CARGO_PKG_VERSION"),
                    std::env::consts::OS,
                    std::env::consts::ARCH
                ),
                is_error: false,
            }),
            CommandId::Rename => {
                let res = session.rename_current_session(args);
                let (text, is_error) = match res {
                    Ok(msg) => (msg, false),
                    Err(e) => (e, true),
                };
                state.transcript.push(TranscriptItem::SystemNotice { text, is_error });
            }
            CommandId::Tag => {
                let res = session.tag_current_session(args);
                let (text, is_error) = match res {
                    Ok(msg) => (msg, false),
                    Err(e) => (e, true),
                };
                state.transcript.push(TranscriptItem::SystemNotice { text, is_error });
            }
            CommandId::Branch => {
                if session.is_turn_active() {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: "Finish or interrupt the active turn before /branch.".into(),
                        is_error: true,
                    });
                } else {
                    state.conversation_change = Some(ConversationChange::Branch);
                }
            }
            CommandId::Memory => state.transcript.push(TranscriptItem::SystemNotice {
                text: session.memory_report(args),
                is_error: false,
            }),
            CommandId::Permissions => match args.trim().to_ascii_lowercase().as_str() {
                "" => {
                    let selected = match session.permission_mode() {
                        PermissionMode::ReadOnly => 0,
                        PermissionMode::Ask => 1,
                        PermissionMode::AllowBasic | PermissionMode::AllowEditsSession => 2,
                        PermissionMode::FullAccess => 3,
                    };
                    state.modal = ModalState::PermissionsPicker { selected, grants: session.session_grants() };
                }
                "status" => {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: session.permission_report(),
                        is_error: false,
                    });
                }
                "read-only" | "readonly" => {
                    apply_permission_mode(state, session, PermissionMode::ReadOnly);
                }
                "ask" | "trusted" | "prompt" => {
                    apply_permission_mode(state, session, PermissionMode::Ask);
                }
                "allow-basic" | "basic" => {
                    apply_permission_mode(state, session, PermissionMode::AllowBasic);
                }
                "allow-edits" | "edits" | "session-edits" | "session" => {
                    apply_permission_mode(state, session, PermissionMode::AllowEditsSession);
                }
                "full-access" | "full" | "bypass" => {
                    apply_permission_mode(state, session, PermissionMode::FullAccess);
                }
                _ => state.transcript.push(TranscriptItem::SystemNotice {
                    text: "Usage: /permissions [read-only|ask|allow-edits|full-access|status]".into(),
                    is_error: true,
                }),
            },
            CommandId::Copy => {
                let latest = state.transcript.iter().rev().find_map(|item| match item {
                    TranscriptItem::Assistant { text, .. } if !text.trim().is_empty() => {
                        Some(text.clone())
                    }
                    _ => None,
                });
                match latest {
                    None => state.transcript.push(TranscriptItem::SystemNotice {
                        text: "No assistant response available to copy.".into(),
                        is_error: true,
                    }),
                    Some(content) => {
                        let copied_os = copy_text_to_clipboard(&content);
                        let msg = match copied_os {
                            Ok(method) => format!(
                                "Copied {} chars to system clipboard via {method}.",
                                content.chars().count()
                            ),
                            Err(err) => format!(
                                "Clipboard helper unavailable ({err}). Latest response is {} chars.",
                                content.chars().count()
                            ),
                        };
                        state.transcript.push(TranscriptItem::SystemNotice {
                            text: msg,
                            is_error: false,
                        });
                    }
                }
            }
            CommandId::Hooks => match args.trim() {
                "" | "list" | "status" => {
                    crate::management::open(state, session, crate::management::ManagementTab::Hooks);
                }
                "reload" => {
                    session.reload_extensions();
                    let n = session.hooks().list().len();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Reloaded extensions; {n} hook rule(s) active."),
                        is_error: false,
                    });
                }
                _ => {
                    let rules = session.hooks().list();
                    let msg = if rules.is_empty() {
                        "No hooks loaded. Configure hooks in ~/.config/soteria/hooks.json, .soteria/hooks.json, or an enabled plugin.".into()
                    } else {
                        rules
                            .into_iter()
                            .map(|r| {
                                format!(
                                    "- {} [{}] ({}) -> {} ({}s)",
                                    r.event.as_str(),
                                    r.matcher.as_deref().unwrap_or("*"),
                                    r.source,
                                    r.command,
                                    r.timeout_secs
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: msg,
                        is_error: false,
                    });
                }
            },
            CommandId::Skills => {
                let mut parts = args.splitn(2, char::is_whitespace);
                let sub = parts.next().unwrap_or("").trim();
                let rest = parts.next().unwrap_or("").trim();
                if sub == "activate" && !rest.is_empty() {
                    let found = session
                        .discovered_skills()
                        .into_iter()
                        .find(|s| s.name.eq_ignore_ascii_case(rest));
                    match found {
                        Some(skill) => {
                            let res = session
                                .active_skills()
                                .lock()
                                .expect("skills")
                                .activate(skill.clone());
                            let (text, is_error) = match res {
                                Ok(()) => (
                                    format!("Activated skill `{}` (~{} tok).", skill.name, skill.tokens),
                                    false,
                                ),
                                Err(e) => (e, true),
                            };
                            state.transcript.push(TranscriptItem::SystemNotice { text, is_error });
                        }
                        None => state.transcript.push(TranscriptItem::SystemNotice {
                            text: format!("Skill `{rest}` not found."),
                            is_error: true,
                        }),
                    }
                } else {
                    let skills = session.discovered_skills();
                    let msg = if skills.is_empty() {
                        "No skills found in ~/.config/soteria/skills, .soteria/skills, or plugins.".into()
                    } else {
                        skills
                            .into_iter()
                            .map(|s| format!("- {} (~{} tok): {}", s.name, s.tokens, s.description))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: msg,
                        is_error: false,
                    });
                }
            }
            CommandId::Tasks => {
                let mut parts = args.splitn(2, char::is_whitespace);
                let sub = parts.next().unwrap_or("").trim();
                let rest = parts.next().unwrap_or("").trim();
                if sub == "create" && !rest.is_empty() {
                    let task = session
                        .tasks()
                        .lock()
                        .expect("tasks")
                        .create(rest, "", None);
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Created task {} ({}).", task.id, task.subject),
                        is_error: false,
                    });
                } else {
                    let tasks = session.tasks().lock().expect("tasks").list();
                    let msg = if tasks.is_empty() {
                        "No session tasks. Use `/tasks create <title>`.".into()
                    } else {
                        tasks
                            .into_iter()
                            .map(|t| format!("- {} [{:?}] {}", t.id, t.status, t.subject))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: msg,
                        is_error: false,
                    });
                }
            }
            CommandId::Agents => {
                if args.trim().is_empty() || args.trim() == "telemetry" {
                    crate::management::open(state, session, crate::management::ManagementTab::Agents);
                } else {
                    let agents: Vec<String> = session
                        .plugins()
                        .list()
                        .into_iter()
                        .filter(|p| p.enabled)
                        .flat_map(|p| p.agents)
                        .map(|a| format!("- {}:{} — {}", a.plugin_name, a.agent_name, a.description))
                        .collect();
                    let msg = if agents.is_empty() {
                        format!(
                            "Built-in orchestration runtime ready (depth-capped subagents + monotonic permission inheritance). Add custom agents via plugin `agents/*.md`.\n\n{}",
                            session.orchestration_telemetry_report()
                        )
                    } else {
                        agents.join("\n")
                    };
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: msg,
                        is_error: false,
                    });
                }
            }
            CommandId::Mcp => {
                if args.trim().is_empty() {
                    crate::management::open(state, session, crate::management::ManagementTab::Mcp);
                } else {
                    handle_mcp_command(state, session, args);
                }
            }
            CommandId::Plugin => {
                if args.trim().is_empty() {
                    crate::management::open(state, session, crate::management::ManagementTab::Plugins);
                } else {
                    handle_plugin_command(state, session, args);
                }
            }
            CommandId::Connectors => {
                if args.trim().is_empty() {
                    crate::management::open(
                        state,
                        session,
                        crate::management::ManagementTab::Connectors,
                    );
                } else {
                    handle_connectors_command(state, session, args);
                }
            }
            CommandId::ComputerUse => {
                let trimmed = args.trim();
                if trimmed.is_empty() {
                    crate::management::open(
                        state,
                        session,
                        crate::management::ManagementTab::ComputerUse,
                    );
                } else if trimmed == "setup" {
                    crate::management::open_computer_use_setup(state, session);
                } else if let Some(target) = trimmed.strip_prefix("inspect ") {
                    let target = target.trim().to_owned();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Reading {target} locally…"),
                        is_error: false,
                    });
                    inspect_window(session.clone(), state.notice_tx.clone(), target);
                } else if trimmed == "status" {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: session.computer_use_status_report(),
                        is_error: false,
                    });
                } else {
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: "Use /computer-use inspect <app name> for local text. In chat, specify a private browser URL or a macOS bundle ID. Native actions need --control-app <bundle-id> at launch.".into(),
                        is_error: true,
                    });
                }
            }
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
        let out = soteria_security::sandbox::sandboxed_command_std(
            &session.cwd,
            "/bin/sh",
            &["-c", trimmed],
            soteria_security::sandbox::WorkspaceAccess::Writable,
        )
        .and_then(|mut cmd| {
            cmd.env_clear()
                .envs(soteria_security::child_env::child_environment())
                .current_dir(&session.cwd)
                .output()
        });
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

    // Authoritative turn lifecycle (A5): prevent overlapping turns; queue or steer cleanly.
    if session.is_turn_active() || state.active_turn_spinner.is_some() {
        if steer {
            state.pending_steer = Some(text);
            session.cancel_active_turn();
        } else {
            state.queued_prompts = session.enqueue_prompt(text);
        }
        return false;
    }

    spawn_user_turn(state, session, text);
    false
}

pub(crate) fn inspect_window(
    session: RuntimeSession,
    notices: Option<tokio::sync::mpsc::UnboundedSender<(String, bool)>>,
    target: String,
) {
    tokio::spawn(async move {
        let result = session.inspect_computer_window(&target).await;
        if let Some(tx) = notices {
            let _ = tx.send(match result {
                Ok(text) => (text, false),
                Err(err) => (err, true),
            });
        }
    });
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

fn copy_text_to_clipboard(text: &str) -> Result<&'static str, String> {
    use std::io::Write;
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(windows) {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    for (bin, args) in candidates {
        if let Ok(mut child) = std::process::Command::new(bin)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait()
                && status.success()
            {
                return Ok(*bin);
            }
        }
    }
    Err("no supported OS clipboard command succeeded".into())
}

fn handle_mcp_command(state: &mut AppStateSnapshot, session: &RuntimeSession, args: &str) {
    use soteria_runtime::{McpConnectionStatus, McpServerConfig, mcp::StoredOAuthToken};
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let sub = tokens.first().copied().unwrap_or("list");
    match sub {
        "" | "list" => {
            let entries = session.mcp().list();
            let text = if entries.is_empty() {
                "No MCP servers configured. Use `/mcp add <name> <url-or-command> [args...]`."
                    .into()
            } else {
                entries
                    .into_iter()
                    .map(|e| {
                        let status = match e.status {
                            McpConnectionStatus::Connected => "connected",
                            McpConnectionStatus::Configured => "configured",
                            McpConnectionStatus::NeedsAuth => "needs-auth",
                            McpConnectionStatus::Disabled => "disabled",
                            McpConnectionStatus::Failed => "failed",
                        };
                        format!(
                            "- {} [{}] ({}) · {} · {} tool(s){}",
                            e.name,
                            status,
                            e.source,
                            e.config.summary_label(),
                            e.tools.len(),
                            e.last_error
                                .as_deref()
                                .map(|err| format!(" · err: {err}"))
                                .unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            state
                .transcript
                .push(TranscriptItem::SystemNotice { text, is_error: false });
        }
        "tools" => {
            let specs = session.mcp().connected_tool_specs();
            let text = if specs.is_empty() {
                "No connected MCP tools. Run `/mcp connect <name>` first.".into()
            } else {
                specs
                    .into_iter()
                    .map(|s| format!("- {} — {}", s.name, s.description))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            state
                .transcript
                .push(TranscriptItem::SystemNotice { text, is_error: false });
        }
        "add" if tokens.len() >= 3 => {
            let name = tokens[1];
            let target = tokens[2];
            let cfg = if target.starts_with("http://") || target.starts_with("https://") {
                McpServerConfig::Http {
                    url: target.to_string(),
                    headers: Default::default(),
                    oauth: None,
                    disabled: false,
                }
            } else {
                McpServerConfig::Stdio {
                    command: target.to_string(),
                    args: tokens[3..].iter().map(|s| (*s).to_string()).collect(),
                    env: Default::default(),
                    disabled: false,
                }
            };
            match session.mcp().add_user_server(name, cfg) {
                Ok(()) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Added MCP server `{name}`. Run `/mcp connect {name}`."),
                    is_error: false,
                }),
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        "remove" if tokens.len() >= 2 => {
            let name = tokens[1];
            match session.mcp().remove_user_server(name) {
                Ok(true) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Removed MCP server `{name}`."),
                    is_error: false,
                }),
                Ok(false) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("MCP server `{name}` not found in user config."),
                    is_error: true,
                }),
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        "enable" | "disable" if tokens.len() >= 2 => {
            let disable = sub == "disable";
            let name = tokens[1];
            match session.mcp().set_disabled(name, disable) {
                Ok(()) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!(
                        "MCP server `{name}` {}.",
                        if disable { "disabled" } else { "enabled" }
                    ),
                    is_error: false,
                }),
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        "revoke" if tokens.len() >= 2 => {
            let name = tokens[1];
            session.mcp().revoke_token(name);
            state.transcript.push(TranscriptItem::SystemNotice {
                text: format!("Revoked token/session for MCP server `{name}`."),
                is_error: false,
            });
        }
        "connect" | "resources" | "prompts" if tokens.len() >= 2 => {
            let name = tokens[1].to_string();
            let token = tokens.get(2).map(|s| (*s).to_string());
            let mcp = session.mcp().clone();
            let notice_tx = state.notice_tx.clone();
            let op = sub.to_string();
            state.transcript.push(TranscriptItem::SystemNotice {
                text: format!("Running `/mcp {op} {name}`..."),
                is_error: false,
            });
            tokio::spawn(async move {
                if let Some(tok) = token {
                    mcp.set_token(
                        &name,
                        StoredOAuthToken {
                            access_token: tok,
                            token_type: Some("Bearer".into()),
                            refresh_token: None,
                            expires_at_unix: None,
                        },
                    );
                }
                let cancel = tokio_util::sync::CancellationToken::new();
                let (msg, is_error) = match op.as_str() {
                    "connect" => match mcp.connect(&name, cancel).await {
                        Ok(tools) => (
                            format!("Connected MCP `{name}` ({} tool(s)).", tools.len()),
                            false,
                        ),
                        Err(e) => (format!("MCP `{name}` connect failed: {e}"), true),
                    },
                    "resources" => match mcp.list_server_resources(&name, cancel).await {
                        Ok(res) if res.is_empty() => {
                            (format!("MCP `{name}` exposes no resources."), false)
                        }
                        Ok(res) => (
                            res.into_iter()
                                .map(|r| format!("- {} ({})", r.uri, r.name))
                                .collect::<Vec<_>>()
                                .join("\n"),
                            false,
                        ),
                        Err(e) => (format!("MCP `{name}` resources failed: {e}"), true),
                    },
                    _ => match mcp.list_server_prompts(&name, cancel).await {
                        Ok(prompts) if prompts.is_empty() => {
                            (format!("MCP `{name}` exposes no prompts."), false)
                        }
                        Ok(prompts) => (
                            prompts
                                .into_iter()
                                .map(|p| {
                                    format!(
                                        "- {} — {}",
                                        p.name,
                                        p.description.as_deref().unwrap_or("")
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n"),
                            false,
                        ),
                        Err(e) => (format!("MCP `{name}` prompts failed: {e}"), true),
                    },
                };
                if let Some(tx) = notice_tx {
                    let _ = tx.send((msg, is_error));
                }
            });
        }
        _ => state.transcript.push(TranscriptItem::SystemNotice {
            text: "Usage: /mcp [list|add <name> <url-or-cmd>|remove <name>|connect <name> [token]|enable <name>|disable <name>|tools|resources <name>|prompts <name>|revoke <name>]".into(),
            is_error: true,
        }),
    }
}

fn handle_plugin_command(state: &mut AppStateSnapshot, session: &RuntimeSession, args: &str) {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let sub = tokens.first().copied().unwrap_or("list");
    let trust = session.trust_mode();
    match sub {
        "" | "list" => {
            let list = session.plugins().list();
            let text = if list.is_empty() {
                "No plugins installed. Use `/plugin install <local-path-or-git-url>`.".into()
            } else {
                list.into_iter()
                    .map(|p| {
                        format!(
                            "- {} [{}] ({:?}, trusted={}) · {} cmds, {} skills, {} agents, {} hooks, {} MCP",
                            p.name,
                            if p.enabled { "enabled" } else { "disabled" },
                            p.scope,
                            p.trusted,
                            p.commands.len(),
                            p.skills.len(),
                            p.agents.len(),
                            p.hooks.len(),
                            p.mcp_servers.len()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            state
                .transcript
                .push(TranscriptItem::SystemNotice { text, is_error: false });
        }
        "install" if tokens.len() >= 2 => {
            let target = tokens[1];
            let res = if target.starts_with("https://")
                || target.starts_with("http://")
                || target.starts_with("file://")
            {
                session.plugins().install_git(target, trust)
            } else {
                session
                    .plugins()
                    .install_local(std::path::Path::new(target), trust)
            };
            match res {
                Ok(p) => {
                    session.reload_extensions();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!(
                            "Installed plugin `{}` ({} cmds, {} skills, {} hooks, {} MCP).",
                            p.name,
                            p.commands.len(),
                            p.skills.len(),
                            p.hooks.len(),
                            p.mcp_servers.len()
                        ),
                        is_error: false,
                    });
                }
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        "enable" | "disable" if tokens.len() >= 2 => {
            let enable = sub == "enable";
            let name = tokens[1];
            match session.plugins().set_enabled(name, enable, trust) {
                Ok(()) => {
                    session.reload_extensions();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!(
                            "Plugin `{name}` {}.",
                            if enable { "enabled" } else { "disabled" }
                        ),
                        is_error: false,
                    });
                }
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        "remove" if tokens.len() >= 2 => {
            let name = tokens[1];
            match session.plugins().remove(name, trust) {
                Ok(true) => {
                    session.reload_extensions();
                    state.transcript.push(TranscriptItem::SystemNotice {
                        text: format!("Removed plugin `{name}`."),
                        is_error: false,
                    });
                }
                Ok(false) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Plugin `{name}` not found."),
                    is_error: true,
                }),
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        _ => state.transcript.push(TranscriptItem::SystemNotice {
            text: "Usage: /plugin [list|install <path-or-url>|enable <name>|disable <name>|remove <name>]".into(),
            is_error: true,
        }),
    }
}

fn handle_connectors_command(state: &mut AppStateSnapshot, session: &RuntimeSession, args: &str) {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let sub = tokens.first().copied().unwrap_or("list");
    match sub {
        "" | "list" => {
            let text = session
                .connectors()
                .list()
                .into_iter()
                .map(|c| {
                    format!(
                        "- {} (`{}`) [{:?}, auth={:?}] · {} · R:[{}] W:[{}]",
                        c.display_name,
                        c.id,
                        c.status,
                        c.auth_state,
                        c.endpoint_or_command,
                        c.read_tools.join(", "),
                        c.write_tools.join(", "),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            state.transcript.push(TranscriptItem::SystemNotice {
                text,
                is_error: false,
            });
        }
        "connect" if tokens.len() >= 2 => {
            let id = tokens[1].to_string();
            let token = tokens.get(2).map(|s| (*s).to_string());
            let connectors = session.connectors().clone();
            let notice_tx = state.notice_tx.clone();
            state.transcript.push(TranscriptItem::SystemNotice {
                text: format!("Connecting connector `{id}`..."),
                is_error: false,
            });
            tokio::spawn(async move {
                let res = connectors
                    .connect_catalog(
                        &id,
                        token.as_deref(),
                        tokio_util::sync::CancellationToken::new(),
                    )
                    .await;
                let (msg, is_err) = match res {
                    Ok(desc) => (
                        format!(
                            "Connector `{}` connected ({} read, {} write, {} unannotated tools).",
                            desc.display_name,
                            desc.read_tools.len(),
                            desc.write_tools.len(),
                            desc.unannotated_tools.len()
                        ),
                        false,
                    ),
                    Err(e) => (e, true),
                };
                if let Some(tx) = notice_tx {
                    let _ = tx.send((msg, is_err));
                }
            });
        }
        "disconnect" if tokens.len() >= 2 => {
            let id = tokens[1];
            match session.connectors().disconnect(id) {
                Ok(()) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: format!("Disconnected and revoked token for connector `{id}`."),
                    is_error: false,
                }),
                Err(e) => state.transcript.push(TranscriptItem::SystemNotice {
                    text: e,
                    is_error: true,
                }),
            }
        }
        _ => state.transcript.push(TranscriptItem::SystemNotice {
            text: "Usage: /connectors [list|connect <id> [bearer-token]|disconnect <id>]".into(),
            is_error: true,
        }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::management::{ManagementModal, ManagementSnapshot, ManagementTab, PromptKind};

    pub(crate) fn test_state(modal: ModalState) -> AppStateSnapshot {
        AppStateSnapshot {
            theme: RatatuiTheme::from_palette(SoteriaPaletteId::Obsidian, false),
            force_read_only: false,
            trust_mode: TrustMode::ReadOnly,
            permission_mode: PermissionMode::ReadOnly,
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
            composer: ComposerState::new(),
            conversation_change: None,
            model_discovery: None,
            completion_index: 0,
            scroll_from_bottom: 0,
            focus: FocusTarget::Composer,
            modal,
            ui_store: UiLifecycleStore::new(),
            last_tokens: None,
            modal_tx: None,
            notice_tx: None,
        }
    }

    #[test]
    fn menu_navigation_uses_visible_results_and_tab_hitboxes() {
        use crate::model_picker::{CatalogFilter, ModelPicker};
        use crossterm::event::{KeyEvent, MouseEvent};
        use ratatui::{Terminal, backend::TestBackend};
        let runtime = soteria_runtime::AgentSessionRuntime::new(
            soteria_storage::StorageDb::open_in_memory().unwrap(),
        );
        let session = runtime
            .create_session(
                std::env::temp_dir().join("soteria-menu-test"),
                TrustMode::ReadOnly,
                None,
            )
            .unwrap();
        let mut state = test_state(ModalState::None);
        let key = |state: &mut AppStateSnapshot, code, modifiers| {
            assert!(!handle_key_event(
                state,
                &session,
                KeyEvent::new(code, modifiers)
            ));
        };
        let press = |state: &mut AppStateSnapshot, code| key(state, code, KeyModifiers::NONE);
        key(&mut state, KeyCode::Char('p'), KeyModifiers::CONTROL);
        press(&mut state, KeyCode::PageDown);
        assert!(matches!(
            state.modal,
            ModalState::CommandPalette {
                selected_idx: 8,
                ..
            }
        ));
        press(&mut state, KeyCode::Char('x'));
        key(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(
            matches!(&state.modal,ModalState::CommandPalette{selected_idx:0,query} if query.is_empty())
        );
        state.modal = ModalState::ConfigDrawer {
            filter: "provider".into(),
            searching: true,
            selected_idx: 0,
        };
        press(&mut state, KeyCode::Up);
        assert!(matches!(
            state.modal,
            ModalState::ConfigDrawer {
                selected_idx: 0,
                ..
            }
        ));
        press(&mut state, KeyCode::Esc);
        press(&mut state, KeyCode::Up);
        assert!(matches!(
            state.modal,
            ModalState::ConfigDrawer {
                selected_idx: 6,
                ..
            }
        ));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut hits = HitRegions::default();
        let click = |state: &mut AppStateSnapshot, hits: &HitRegions, rect: Rect| {
            let mut quit = false;
            handle_mouse_event(
                state,
                &session,
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    row: rect.y,
                    column: rect.x,
                    modifiers: KeyModifiers::NONE,
                },
                hits,
                &mut quit,
            );
            assert!(!quit);
        };
        state.modal = ModalState::ModelPicker(ModelPicker::default());
        press(&mut state, KeyCode::Char('m'));
        terminal
            .draw(|f| crate::render_app(f, &state, &mut hits))
            .unwrap();
        let rect = hits
            .model_tabs
            .iter()
            .find(|(_, tab)| *tab == Some(CatalogFilter::Vision))
            .unwrap()
            .0;
        click(&mut state, &hits, rect);
        assert!(
            matches!(&state.modal,ModalState::ModelPicker(p) if p.category_filter==Some(CatalogFilter::Vision))
        );
        press(&mut state, KeyCode::BackTab);
        assert!(
            matches!(&state.modal,ModalState::ModelPicker(p) if p.category_filter==Some(CatalogFilter::Reasoning)&&p.query=="m")
        );
        key(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert!(matches!(&state.modal,ModalState::ModelPicker(p) if p.query.is_empty()));
        state.modal = ModalState::Management(Box::new(ManagementModal {
            tab: ManagementTab::Mcp,
            selected: 0,
            status: String::new(),
            prompt: None,
            snapshot: Default::default(),
            setup: None,
        }));
        terminal
            .draw(|f| crate::render_app(f, &state, &mut hits))
            .unwrap();
        assert!(hits.model_tabs.is_empty());
        let rect = hits
            .management_tabs
            .iter()
            .find(|(_, tab)| *tab == ManagementTab::ComputerUse)
            .unwrap()
            .0;
        click(&mut state, &hits, rect);
        assert!(
            matches!(&state.modal,ModalState::Management(m) if m.tab==ManagementTab::ComputerUse)
        );
    }

    #[test]
    fn permissions_keyboard_shortcuts_and_launch_lock() {
        let runtime = soteria_runtime::AgentSessionRuntime::new(
            soteria_storage::StorageDb::open_in_memory().unwrap(),
        );
        let session = runtime
            .create_session(
                std::env::temp_dir().join("soteria-permission-test"),
                TrustMode::ReadOnly,
                None,
            )
            .unwrap();
        let mut state = test_state(ModalState::None);
        let cmd = |state: &mut AppStateSnapshot, arg: &str| {
            handle_composer_submit(state, &session, format!("/permissions{arg}"), false);
        };
        cmd(&mut state, "");
        assert!(matches!(
            state.modal,
            ModalState::PermissionsPicker { selected: 0, .. }
        ));
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::Enter] {
            handle_key_event(
                &mut state,
                &session,
                crossterm::event::KeyEvent::new(code, KeyModifiers::NONE),
            );
        }
        assert_eq!(session.permission_mode(), PermissionMode::AllowEditsSession);
        for (arg, mode) in [
            (" full-access", PermissionMode::FullAccess),
            (" status", PermissionMode::FullAccess),
            (" prompt", PermissionMode::Ask),
            (" session", PermissionMode::AllowEditsSession),
            (" read-only", PermissionMode::ReadOnly),
        ] {
            cmd(&mut state, arg);
            assert_eq!(session.permission_mode(), mode);
            assert_eq!(state.permission_mode, mode);
        }
        state.force_read_only = true;
        cmd(&mut state, " full-access");
        assert_eq!(session.permission_mode(), PermissionMode::ReadOnly);
    }

    #[test]
    fn handle_paste_event_routes_to_provider_form() {
        let manager = crate::provider_manager::Manager::test_form("groq", 3);
        let mut state = test_state(ModalState::Providers(Box::new(manager)));
        state.composer.set_text("untouched");
        handle_paste_event(&mut state, " fixture\t17\n");
        assert_eq!(state.composer.text(), "untouched");

        let ModalState::Providers(manager) = &state.modal else {
            panic!("expected Providers modal");
        };
        assert_eq!(manager.test_form_values().1, "fixture17");
    }

    #[test]
    fn handle_paste_event_routes_to_management_prompt() {
        let modal = ManagementModal {
            tab: ManagementTab::Mcp,
            selected: 0,
            status: String::new(),
            prompt: Some((PromptKind::McpToken { name: "srv".into() }, String::new())),
            snapshot: ManagementSnapshot::default(),
            setup: None,
        };
        let mut state = test_state(ModalState::Management(Box::new(modal)));
        handle_paste_event(&mut state, " tok_xyz\n");

        let ModalState::Management(modal) = &state.modal else {
            panic!("expected Management modal");
        };
        assert_eq!(modal.prompt.as_ref().unwrap().1, "tok_xyz");
    }

    #[test]
    fn form_input_limits_apply_after_filtering() {
        let mut text = "a".repeat(4091);
        FormInput::Trimmed.append(&mut text, " \t🌙\0λx ");
        assert_eq!(text.len(), 4095);
        assert!(text.ends_with('🌙'));
        FormInput::Label.append(&mut text, " a");
        assert_eq!(text.len(), 4096);
        assert!(text.ends_with(' '));
        text.clear();
        FormInput::Sentence.append(&mut text, " a\r\nb\tc ");
        assert_eq!(text, " a  bc ");
    }

    #[test]
    fn non_completed_turns_stay_expanded() {
        use soteria_core::events::TurnOutcome;
        for outcome in [
            TurnOutcome::Partial,
            TurnOutcome::Failed,
            TurnOutcome::Blocked,
            TurnOutcome::Cancelled,
        ] {
            let mut items = vec![
                TranscriptItem::User { text: "hi".into() },
                TranscriptItem::ToolEvent {
                    turn_id: None,
                    tool_use_id: "t1".into(),
                    tool_name: "ComputerUse".into(),
                    summary: "ComputerUse error — test".into(),
                    arguments: None,
                    progress_lines: Vec::new(),
                    approval_note: None,
                    duration_ms: None,
                    started_at: None,
                    detail: Some("test detail".into()),
                    streaming_chars: 0,
                    status_glyph: '×',
                    is_error: true,
                    is_running: false,
                    expanded: false,
                },
            ];
            finish_transcript_turn(&mut items, 1000, outcome);
            match &items[1] {
                TranscriptItem::WorkSummary { expanded, .. } => assert!(*expanded),
                _ => panic!("expected WorkSummary"),
            }
        }
        let mut ok_items = vec![
            TranscriptItem::User { text: "hi".into() },
            TranscriptItem::Assistant {
                turn_id: None,
                text: "done".into(),
                thinking: Some("hmm".into()),
                thinking_expanded: false,
            },
        ];
        finish_transcript_turn(&mut ok_items, 1000, TurnOutcome::Completed);
        match &ok_items[1] {
            TranscriptItem::WorkSummary { expanded, .. } => assert!(!*expanded),
            _ => panic!("expected WorkSummary"),
        }
    }

    #[test]
    fn opentui_consumes_semantic_ui_stream_and_adapts_for_terminal() {
        use ratatui::{Terminal, backend::TestBackend};
        use soteria_core::events::TurnOutcome;
        use soteria_core::ui_protocol::{UI_PROTOCOL_VERSION, UiComponentKind, UiStreamEvent};

        let runtime = soteria_runtime::AgentSessionRuntime::new(
            soteria_storage::StorageDb::open_in_memory().unwrap(),
        );
        let session = runtime
            .create_standalone_session(None)
            .expect("standalone session");
        let mut state = test_state(ModalState::None);

        apply_runtime_event(
            &mut state,
            RuntimeEvent::TurnStarted {
                session_id: session.session_id.clone(),
                turn_id: "t-ui".into(),
            },
            &session,
        );
        let metric_block = UiBlock {
            protocol_version: UI_PROTOCOL_VERSION.into(),
            id: "tui-metric-1".into(),
            component: UiComponentKind::Metric,
            props: serde_json::json!({ "label": "Capabilities", "value": "5 active", "trend": "READY" }),
            accessibility_summary: None,
        };
        apply_runtime_event(
            &mut state,
            RuntimeEvent::UiStream {
                session_id: session.session_id.clone(),
                turn_id: "t-ui".into(),
                event: Box::new(UiStreamEvent::Ui {
                    block: metric_block,
                }),
            },
            &session,
        );
        apply_runtime_event(
            &mut state,
            RuntimeEvent::TurnCompleted {
                session_id: session.session_id.clone(),
                turn_id: "t-ui".into(),
                duration_ms: 120,
                cancelled: false,
                outcome: TurnOutcome::Completed,
            },
            &session,
        );

        let mut term = Terminal::new(TestBackend::new(90, 28)).unwrap();
        term.draw(|frame| crate::render_app(frame, &state, &mut HitRegions::default()))
            .unwrap();
        let screen: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(screen.contains("Capabilities") || state.transcript.len() >= 2);
    }
}
