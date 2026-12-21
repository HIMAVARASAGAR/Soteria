//! Interactive management UI for MCP servers, plugins, connectors, hooks, ComputerUse, and agents.

use crate::app::{AppStateSnapshot, HitRegions, ModalState, ModelDiscoveryOutcome, TranscriptItem};
use crate::menu;
use crate::render::truncate_chars;
use crate::theme::RatatuiTheme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use soteria_runtime::{
    ConnectorDescriptor, HookRule, LoadedPlugin, McpConnectionStatus, McpServerConfig,
    McpServerEntryState, PluginAgentDef, RuntimeSession,
    computer_use::{
        ComputerUseQualificationReport, ComputerUseRole, RankedRoleCandidate, RoleCompatibilityTier,
    },
    mcp::StoredOAuthToken,
};
use soteria_security::trust::TrustMode;
use soteria_storage::{
    ComputerUseConfig, ComputerUseQualificationRecord, ComputerUseQualificationStatus,
    ComputerUseRoleConfig, CoordinateConvention,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagementTab {
    Mcp,
    Plugins,
    Connectors,
    Hooks,
    ComputerUse,
    Agents,
}

impl ManagementTab {
    pub const ALL: &'static [Self] = &[
        Self::Mcp,
        Self::Plugins,
        Self::Connectors,
        Self::Hooks,
        Self::ComputerUse,
        Self::Agents,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Mcp => "MCP",
            Self::Plugins => "Plugins",
            Self::Connectors => "Connectors",
            Self::Hooks => "Hooks",
            Self::ComputerUse => "ComputerUse",
            Self::Agents => "Agents",
        }
    }
}

#[derive(Clone, Debug)]
pub enum PromptKind {
    McpToken { name: String },
    ConnectorToken { id: String },
    McpAdd,
    PluginInstall,
    ComputerUseInspect,
    TaskCreate,
    SetupCustomEndpoint { role: SetupRoleTarget },
    SetupCustomModel { role: SetupRoleTarget },
    SetupReflectionModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupRoleTarget {
    Worker,
    Grounder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStep {
    WorkerSource,
    WorkerModel,
    GroundingSource,
    GroundingModel,
    ReflectionAndCoords,
    QualifyAndSave,
}

#[derive(Clone, Debug)]
pub struct SourceOption {
    pub label: String,
    pub profile_id: Option<String>,
    pub provider_kind: Option<String>,
    pub endpoint: Option<String>,
    pub is_custom_endpoint: bool,
    pub is_reuse_worker: bool,
    pub is_follow_chat_model: bool,
    pub is_same_as_worker_model: bool,
}

#[derive(Clone, Debug)]
pub struct ComputerUseSetupWizard {
    pub step: SetupStep,
    pub draft: ComputerUseConfig,
    pub sources: Vec<SourceOption>,
    pub source_idx: usize,
    pub worker_candidates: Vec<RankedRoleCandidate>,
    pub grounding_candidates: Vec<RankedRoleCandidate>,
    pub model_idx: usize,
    pub option_idx: usize,
    pub loading: bool,
    pub qual_report: Option<ComputerUseQualificationReport>,
    pub report_scroll: usize,
    pub status: String,
}

enum WizardAsyncAction {
    Discover {
        role: ComputerUseRole,
        role_cfg: Option<ComputerUseRoleConfig>,
    },
    Qualify(Box<ComputerUseConfig>),
}

impl ComputerUseSetupWizard {
    pub fn new(session: &RuntimeSession) -> Self {
        let mut draft = session.computer_use_config();
        draft.qualification = None;
        let sources = Self::build_sources(session, false);
        Self {
            step: SetupStep::WorkerSource,
            draft,
            sources,
            source_idx: 0,
            worker_candidates: Vec::new(),
            grounding_candidates: Vec::new(),
            model_idx: 0,
            option_idx: 0,
            loading: false,
            qual_report: None,
            report_scroll: 0,
            status: "Step 1/6: Follow your active chat model, or pick a dedicated vision provider."
                .into(),
        }
    }

    fn build_sources(session: &RuntimeSession, include_reuse_worker: bool) -> Vec<SourceOption> {
        let mut out = Vec::new();
        if include_reuse_worker {
            out.push(SourceOption {
                label: "Same model as planner (recommended — skip extra setup)".into(),
                profile_id: None,
                provider_kind: None,
                endpoint: None,
                is_custom_endpoint: false,
                is_reuse_worker: false,
                is_follow_chat_model: false,
                is_same_as_worker_model: true,
            });
            out.push(SourceOption {
                label: "Same provider, pick a different click model".into(),
                profile_id: None,
                provider_kind: None,
                endpoint: None,
                is_custom_endpoint: false,
                is_reuse_worker: true,
                is_follow_chat_model: false,
                is_same_as_worker_model: false,
            });
        } else {
            out.push(SourceOption {
                label: "Follow active chat model (recommended — updates with /model)".into(),
                profile_id: None,
                provider_kind: None,
                endpoint: None,
                is_custom_endpoint: false,
                is_reuse_worker: false,
                is_follow_chat_model: true,
                is_same_as_worker_model: false,
            });
        }
        let diag = session.diagnostics();
        let active_label = match (session.provider_label(), diag.model.as_deref()) {
            (Some(p), Some(m)) => format!("Pick a model on active provider ({p} · current={m})"),
            (Some(p), None) => format!("Pick a model on active provider ({p})"),
            _ => "Pick a model on active provider (none configured)".into(),
        };
        out.push(SourceOption {
            label: active_label,
            profile_id: None,
            provider_kind: None,
            endpoint: None,
            is_custom_endpoint: false,
            is_reuse_worker: false,
            is_follow_chat_model: false,
            is_same_as_worker_model: false,
        });
        if let Ok(profiles) = session.storage().profiles() {
            for p in profiles {
                out.push(SourceOption {
                    label: format!("Profile: {} ({} · {})", p.name, p.provider, p.endpoint),
                    profile_id: Some(p.id),
                    provider_kind: Some(p.provider),
                    endpoint: Some(p.endpoint),
                    is_custom_endpoint: false,
                    is_reuse_worker: false,
                    is_follow_chat_model: false,
                    is_same_as_worker_model: false,
                });
            }
        }
        out.push(SourceOption {
            label: "Local Ollama OpenAI-compatible (http://localhost:11434/v1)".into(),
            profile_id: None,
            provider_kind: Some("ollama".into()),
            endpoint: Some("http://localhost:11434/v1".into()),
            is_custom_endpoint: false,
            is_reuse_worker: false,
            is_follow_chat_model: false,
            is_same_as_worker_model: false,
        });
        out.push(SourceOption {
            label: "Local OpenAI-compatible VLM / GUI endpoint (http://127.0.0.1:8000/v1)".into(),
            profile_id: None,
            provider_kind: Some("openai".into()),
            endpoint: Some("http://127.0.0.1:8000/v1".into()),
            is_custom_endpoint: false,
            is_reuse_worker: false,
            is_follow_chat_model: false,
            is_same_as_worker_model: false,
        });
        out.push(SourceOption {
            label: "Custom OpenAI-compatible local/cloud endpoint URL...".into(),
            profile_id: None,
            provider_kind: Some("openai".into()),
            endpoint: None,
            is_custom_endpoint: true,
            is_reuse_worker: false,
            is_follow_chat_model: false,
            is_same_as_worker_model: false,
        });
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct ManagementSnapshot {
    pub mcp_servers: Vec<McpServerEntryState>,
    pub plugins: Vec<LoadedPlugin>,
    pub connectors: Vec<ConnectorDescriptor>,
    pub hooks: Vec<HookRule>,
    pub computer_use_lines: Vec<String>,
    pub agent_telemetry_lines: Vec<String>,
    pub plugin_agents: Vec<PluginAgentDef>,
    pub task_count: usize,
}

#[derive(Clone, Debug)]
pub struct ManagementModal {
    pub tab: ManagementTab,
    pub selected: usize,
    pub status: String,
    pub prompt: Option<(PromptKind, String)>,
    pub snapshot: ManagementSnapshot,
    pub setup: Option<ComputerUseSetupWizard>,
}

impl ManagementModal {
    pub fn new(tab: ManagementTab, session: &RuntimeSession) -> Self {
        let mut modal = Self {
            tab,
            selected: 0,
            status: String::new(),
            prompt: None,
            snapshot: ManagementSnapshot::default(),
            setup: None,
        };
        modal.refresh(session);
        modal
    }

    pub fn start_setup(&mut self, session: &RuntimeSession) {
        self.tab = ManagementTab::ComputerUse;
        self.prompt = None;
        self.setup = Some(ComputerUseSetupWizard::new(session));
    }

    pub fn finish_setup_candidates(
        &mut self,
        role: ComputerUseRole,
        result: Result<Vec<RankedRoleCandidate>, String>,
    ) {
        let Some(wiz) = &mut self.setup else {
            return;
        };
        wiz.loading = false;
        match result {
            Ok(candidates) => {
                let count = candidates.len();
                match role {
                    ComputerUseRole::Worker => {
                        wiz.worker_candidates = candidates;
                        wiz.model_idx = 0;
                        wiz.status = if count == 0 {
                            "Provider returned 0 catalog models. Press [c] to type model ID manually.".into()
                        } else {
                            format!(
                                "Step 2/6: Discovered & ranked {count} Worker candidate(s). Press [c] for custom ID."
                            )
                        };
                    }
                    ComputerUseRole::Grounder | ComputerUseRole::Reflection => {
                        wiz.grounding_candidates = candidates;
                        wiz.model_idx = 0;
                        wiz.status = if count == 0 {
                            "Provider returned 0 catalog models. Press [c] to type model ID manually.".into()
                        } else {
                            format!(
                                "Step 4/6: Discovered & ranked {count} Grounding candidate(s). Press [c] for custom ID."
                            )
                        };
                    }
                }
            }
            Err(err) => {
                wiz.status = format!(
                    "Discovery failed ({err}). Press [c] to enter a model ID manually or [b] to pick another source."
                );
            }
        }
    }

    pub fn finish_setup_qualification(
        &mut self,
        session: &RuntimeSession,
        report: ComputerUseQualificationReport,
    ) {
        let Some(wiz) = &mut self.setup else {
            return;
        };
        if wiz.step != SetupStep::QualifyAndSave {
            return;
        }
        if report.record.configuration_key.is_some()
            && report.record.configuration_key != session.computer_use_qualification_key(&wiz.draft)
        {
            return;
        }
        wiz.loading = false;
        wiz.report_scroll = 0;
        wiz.draft.qualification = Some(report.record.clone());
        wiz.status = format!(
            "Qualification status: {} (coords={}, px_err={}). Review and press [s] or Enter on Save.",
            report.record.status.label(),
            report.record.detected_convention.label(),
            report
                .record
                .grounding_accuracy_px
                .map(|p| format!("{p:.1}px"))
                .unwrap_or_else(|| "n/a".into()),
        );
        wiz.qual_report = Some(report);
    }

    pub fn fail_setup_async(&mut self, err: &str) {
        if let Some(wiz) = &mut self.setup {
            wiz.loading = false;
            wiz.status = format!("Async operation failed: {err}");
        }
    }

    pub fn refresh(&mut self, session: &RuntimeSession) {
        let plugins = session.plugins().list();
        let plugin_agents = plugins
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.agents.clone())
            .collect();
        self.snapshot = ManagementSnapshot {
            mcp_servers: session.mcp().list(),
            plugins,
            connectors: session.connectors().list(),
            hooks: session.hooks().list(),
            computer_use_lines: session
                .computer_use_status_report()
                .lines()
                .map(str::to_string)
                .collect(),
            agent_telemetry_lines: session
                .orchestration_telemetry_report()
                .lines()
                .map(str::to_string)
                .collect(),
            plugin_agents,
            task_count: session.tasks().lock().expect("tasks").list().len(),
        };
        self.clamp_selected();
    }

    fn item_count(&self) -> usize {
        match self.tab {
            ManagementTab::Mcp => self.snapshot.mcp_servers.len(),
            ManagementTab::Plugins => self.snapshot.plugins.len(),
            ManagementTab::Connectors => self.snapshot.connectors.len(),
            ManagementTab::Hooks => self.snapshot.hooks.len(),
            ManagementTab::ComputerUse => self.snapshot.computer_use_lines.len().max(1),
            ManagementTab::Agents => {
                self.snapshot.plugin_agents.len() + 1 + self.snapshot.agent_telemetry_lines.len()
            }
        }
    }

    pub(crate) fn scroll(&mut self, down: bool) {
        self.selected = crate::menu::scroll(self.selected, self.item_count(), down);
    }

    fn clamp_selected(&mut self) {
        let len = self.item_count();
        if len == 0 {
            self.selected = 0;
        } else if self.selected >= len {
            self.selected = len - 1;
        }
    }
}

pub fn open_computer_use_setup(state: &mut AppStateSnapshot, session: &RuntimeSession) {
    let mut m = ManagementModal::new(ManagementTab::ComputerUse, session);
    m.start_setup(session);
    state.modal = ModalState::Management(Box::new(m));
}

pub fn open(state: &mut AppStateSnapshot, session: &RuntimeSession, tab: ManagementTab) {
    let m = ManagementModal::new(tab, session);
    state.modal = ModalState::Management(Box::new(m));
}

pub fn click(state: &mut AppStateSnapshot, index: usize) {
    if let ModalState::Management(m) = &mut state.modal {
        m.selected = index;
        m.clamp_selected();
    }
}

pub fn paste(state: &mut AppStateSnapshot, text: &str) {
    let ModalState::Management(modal) = &mut state.modal else {
        return;
    };
    modal.append_paste(text);
}

impl ManagementModal {
    pub(crate) fn append_paste(&mut self, text: &str) {
        let Some((kind, buf)) = &mut self.prompt else {
            return;
        };
        use crate::app::FormInput::{Sentence, Trimmed};
        let policy = match kind {
            PromptKind::TaskCreate
            | PromptKind::ComputerUseInspect
            | PromptKind::PluginInstall
            | PromptKind::McpAdd => Sentence,
            PromptKind::SetupReflectionModel
            | PromptKind::SetupCustomModel { .. }
            | PromptKind::SetupCustomEndpoint { .. }
            | PromptKind::ConnectorToken { .. }
            | PromptKind::McpToken { .. } => Trimmed,
        };
        policy.append(buf, text);
    }
}

pub fn key(state: &mut AppStateSnapshot, session: &RuntimeSession, event: KeyEvent) {
    let mut close_modal = false;
    let mut spawn_notice: Option<(String, bool)> = None;
    let mut wizard_async: Option<WizardAsyncAction> = None;

    let ModalState::Management(modal) = &mut state.modal else {
        return;
    };
    modal.clamp_selected();

    if let Some((kind, buf)) = &mut modal.prompt {
        match event.code {
            KeyCode::Esc => {
                modal.prompt = None;
                modal.status = "Cancelled inline input.".into();
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) if !event.modifiers.contains(KeyModifiers::CONTROL) => {
                buf.push(c);
            }
            KeyCode::Enter => {
                let value = buf.trim().to_string();
                let kind = kind.clone();
                modal.prompt = None;
                match kind {
                    PromptKind::SetupCustomEndpoint { role } if !value.is_empty() => {
                        if let Some(wiz) = &mut modal.setup {
                            let rc = ComputerUseRoleConfig {
                                profile_id: None,
                                provider_kind: Some("openai".into()),
                                endpoint: Some(value),
                                model: String::new(),
                            };
                            match role {
                                SetupRoleTarget::Worker => {
                                    wiz.draft.worker = Some(rc.clone());
                                    wiz.step = SetupStep::WorkerModel;
                                    wiz.worker_candidates.clear();
                                    wiz.loading = true;
                                    wiz.status =
                                        "Discovering models from custom Worker endpoint…".into();
                                    wizard_async = Some(WizardAsyncAction::Discover {
                                        role: ComputerUseRole::Worker,
                                        role_cfg: Some(rc),
                                    });
                                }
                                SetupRoleTarget::Grounder => {
                                    wiz.draft.grounding = Some(rc.clone());
                                    wiz.step = SetupStep::GroundingModel;
                                    wiz.grounding_candidates.clear();
                                    wiz.loading = true;
                                    wiz.status =
                                        "Discovering models from custom Grounding endpoint…".into();
                                    wizard_async = Some(WizardAsyncAction::Discover {
                                        role: ComputerUseRole::Grounder,
                                        role_cfg: Some(rc),
                                    });
                                }
                            }
                        }
                    }
                    PromptKind::SetupCustomModel { role } if !value.is_empty() => {
                        if let Some(wiz) = &mut modal.setup {
                            match role {
                                SetupRoleTarget::Worker => {
                                    let entry =
                                        wiz.draft.worker.get_or_insert_with(Default::default);
                                    entry.model = value;
                                    wiz.sources =
                                        ComputerUseSetupWizard::build_sources(session, true);
                                    wiz.source_idx = 0;
                                    wiz.step = SetupStep::GroundingSource;
                                    wiz.status = "Step 3/6: Choose Grounding source (independent provider/model supported).".into();
                                }
                                SetupRoleTarget::Grounder => {
                                    let entry =
                                        wiz.draft.grounding.get_or_insert_with(Default::default);
                                    entry.model = value;
                                    wiz.option_idx = 0;
                                    wiz.step = SetupStep::ReflectionAndCoords;
                                    wiz.status =
                                        "Step 5/6: Configure reflection, coordinates & limits."
                                            .into();
                                }
                            }
                        }
                    }
                    PromptKind::SetupReflectionModel => {
                        if let Some(wiz) = &mut modal.setup {
                            if value.is_empty() {
                                wiz.draft.reflection = None;
                                wiz.status = "Reflection model reset to share Worker.".into();
                            } else {
                                let base = wiz.draft.worker.clone().unwrap_or_default();
                                wiz.draft.reflection = Some(ComputerUseRoleConfig {
                                    model: value,
                                    ..base
                                });
                                wiz.status = "Updated independent Reflection model.".into();
                            }
                        }
                    }
                    PromptKind::McpToken { name } => {
                        let mcp = session.mcp().clone();
                        let notice_tx = state.notice_tx.clone();
                        modal.status = format!("Connecting MCP `{name}`…");
                        tokio::spawn(async move {
                            if !value.is_empty() {
                                mcp.set_token(
                                    &name,
                                    StoredOAuthToken {
                                        access_token: value,
                                        token_type: Some("Bearer".into()),
                                        refresh_token: None,
                                        expires_at_unix: None,
                                    },
                                );
                            }
                            let msg = match mcp
                                .connect(&name, tokio_util::sync::CancellationToken::new())
                                .await
                            {
                                Ok(tools) => (
                                    format!("Connected MCP `{name}` ({} tool(s)).", tools.len()),
                                    false,
                                ),
                                Err(e) => (format!("MCP `{name}` connect failed: {e}"), true),
                            };
                            if let Some(tx) = notice_tx {
                                let _ = tx.send(msg);
                            }
                        });
                    }
                    PromptKind::ConnectorToken { id } => {
                        let connectors = session.connectors().clone();
                        let notice_tx = state.notice_tx.clone();
                        modal.status = format!("Connecting `{id}`…");
                        tokio::spawn(async move {
                            let tok = (!value.is_empty()).then_some(value);
                            let res = connectors
                                .connect_catalog(
                                    &id,
                                    tok.as_deref(),
                                    tokio_util::sync::CancellationToken::new(),
                                )
                                .await;
                            let msg = match res {
                                Ok(d) => (
                                    format!(
                                        "Connector `{}` connected ({} read, {} write).",
                                        d.display_name,
                                        d.read_tools.len(),
                                        d.write_tools.len()
                                    ),
                                    false,
                                ),
                                Err(e) => (e, true),
                            };
                            if let Some(tx) = notice_tx {
                                let _ = tx.send(msg);
                            }
                        });
                    }
                    PromptKind::McpAdd if !value.is_empty() => {
                        let mut parts = value.split_whitespace();
                        if let (Some(name), Some(target)) = (parts.next(), parts.next()) {
                            let cfg = if target.starts_with("http://")
                                || target.starts_with("https://")
                            {
                                McpServerConfig::Http {
                                    url: target.to_string(),
                                    headers: Default::default(),
                                    oauth: None,
                                    disabled: false,
                                }
                            } else {
                                McpServerConfig::Stdio {
                                    command: target.to_string(),
                                    args: parts.map(str::to_string).collect(),
                                    env: Default::default(),
                                    disabled: false,
                                }
                            };
                            modal.status = match session.mcp().add_user_server(name, cfg) {
                                Ok(()) => format!("Added MCP `{name}`. Press Enter/c to connect."),
                                Err(e) => e,
                            };
                        } else {
                            modal.status = "Format: <name> <url-or-command> [args…]".into();
                        }
                    }
                    PromptKind::PluginInstall if !value.is_empty() => {
                        let trust = session.trust_mode();
                        let res = if value.starts_with("https://")
                            || value.starts_with("http://")
                            || value.starts_with("file://")
                        {
                            session.plugins().install_git(&value, trust)
                        } else {
                            session
                                .plugins()
                                .install_local(std::path::Path::new(&value), trust)
                        };
                        match res {
                            Ok(p) => {
                                session.reload_extensions();
                                modal.status = format!("Installed plugin `{}`.", p.name);
                            }
                            Err(e) => modal.status = e,
                        }
                    }
                    PromptKind::ComputerUseInspect if !value.is_empty() => {
                        spawn_notice = Some((format!("Reading {value} locally…"), false));
                        close_modal = true;
                        crate::app::inspect_window(session.clone(), state.notice_tx.clone(), value);
                    }
                    PromptKind::TaskCreate if !value.is_empty() => {
                        let task = session
                            .tasks()
                            .lock()
                            .expect("tasks")
                            .create(&value, "", None);
                        modal.status = format!("Created task {} ({}).", task.id, task.subject);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if let Some((text, is_error)) = spawn_notice {
            state
                .transcript
                .push(TranscriptItem::SystemNotice { text, is_error });
        }
        if close_modal {
            state.modal = ModalState::None;
        } else {
            modal.refresh(session);
        }
        if let Some(action) = wizard_async {
            dispatch_wizard_async(state, session, action);
        }
        return;
    }

    if modal.tab == ManagementTab::ComputerUse
        && let Some(wiz) = &mut modal.setup
    {
        let mut exit_wizard = false;
        let mut save_and_exit = false;
        match wiz.step {
            SetupStep::WorkerSource | SetupStep::GroundingSource => {
                let is_grounder = wiz.step == SetupStep::GroundingSource;
                let len = wiz.sources.len().max(1);
                match event.code {
                    KeyCode::Esc => exit_wizard = true,
                    KeyCode::Char('b') | KeyCode::Left if is_grounder => {
                        wiz.step = SetupStep::WorkerModel;
                        wiz.status = "Step 2/6: Select Worker model.".into();
                    }
                    KeyCode::Up => wiz.source_idx = (wiz.source_idx + len - 1) % len,
                    KeyCode::Down => wiz.source_idx = (wiz.source_idx + 1) % len,
                    KeyCode::PageUp => {
                        wiz.source_idx = wiz.source_idx.saturating_sub(8);
                    }
                    KeyCode::PageDown => {
                        wiz.source_idx = (wiz.source_idx + 8).min(len.saturating_sub(1));
                    }
                    KeyCode::Home => wiz.source_idx = 0,
                    KeyCode::End => wiz.source_idx = len.saturating_sub(1),
                    KeyCode::Enter => {
                        if let Some(opt) = wiz.sources.get(wiz.source_idx).cloned() {
                            if opt.is_follow_chat_model {
                                wiz.draft.worker = None;
                                wiz.draft.grounding = None;
                                wiz.draft.reflection = None;
                                wiz.draft.qualification = Some(ComputerUseQualificationRecord {
                                    status: ComputerUseQualificationStatus::Configured,
                                    ..Default::default()
                                });
                                save_and_exit = true;
                            } else if opt.is_same_as_worker_model {
                                wiz.draft.grounding = wiz.draft.worker.clone();
                                wiz.step = SetupStep::QualifyAndSave;
                                wiz.option_idx = 0;
                                wiz.loading = true;
                                wiz.draft.qualification = None;
                                wiz.qual_report = None;
                                wiz.status = "Step 6/6: Checking model (press [s] to save now or [b] to cancel)…".into();
                                wizard_async =
                                    Some(WizardAsyncAction::Qualify(Box::new(wiz.draft.clone())));
                            } else if opt.is_custom_endpoint {
                                modal.prompt = Some((
                                    PromptKind::SetupCustomEndpoint {
                                        role: if is_grounder {
                                            SetupRoleTarget::Grounder
                                        } else {
                                            SetupRoleTarget::Worker
                                        },
                                    },
                                    "http://127.0.0.1:8000/v1".into(),
                                ));
                            } else {
                                let rc = if opt.is_reuse_worker {
                                    wiz.draft.worker.clone().unwrap_or_default()
                                } else {
                                    ComputerUseRoleConfig {
                                        profile_id: opt.profile_id,
                                        provider_kind: opt.provider_kind,
                                        endpoint: opt.endpoint,
                                        model: String::new(),
                                    }
                                };
                                let role = if is_grounder {
                                    wiz.draft.grounding = Some(rc.clone());
                                    wiz.step = SetupStep::GroundingModel;
                                    wiz.grounding_candidates.clear();
                                    wiz.status =
                                        "Discovering & ranking click-model candidates…".into();
                                    ComputerUseRole::Grounder
                                } else {
                                    wiz.draft.worker = Some(rc.clone());
                                    wiz.step = SetupStep::WorkerModel;
                                    wiz.worker_candidates.clear();
                                    wiz.status =
                                        "Discovering & ranking planner-model candidates…".into();
                                    ComputerUseRole::Worker
                                };
                                wiz.loading = true;
                                wiz.model_idx = 0;
                                wizard_async = Some(WizardAsyncAction::Discover {
                                    role,
                                    role_cfg: Some(rc),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            SetupStep::WorkerModel | SetupStep::GroundingModel => {
                let is_grounder = wiz.step == SetupStep::GroundingModel;
                let list_len = if is_grounder {
                    wiz.grounding_candidates.len()
                } else {
                    wiz.worker_candidates.len()
                };
                match event.code {
                    KeyCode::Esc => exit_wizard = true,
                    KeyCode::Char('b') | KeyCode::Left => {
                        wiz.loading = false;
                        wiz.step = if is_grounder {
                            SetupStep::GroundingSource
                        } else {
                            SetupStep::WorkerSource
                        };
                    }
                    KeyCode::Up if list_len > 0 => {
                        wiz.model_idx = (wiz.model_idx + list_len - 1) % list_len;
                    }
                    KeyCode::Down if list_len > 0 => {
                        wiz.model_idx = (wiz.model_idx + 1) % list_len;
                    }
                    KeyCode::PageUp if list_len > 0 => {
                        wiz.model_idx = wiz.model_idx.saturating_sub(8);
                    }
                    KeyCode::PageDown if list_len > 0 => {
                        wiz.model_idx = (wiz.model_idx + 8).min(list_len.saturating_sub(1));
                    }
                    KeyCode::Home if list_len > 0 => {
                        wiz.model_idx = 0;
                    }
                    KeyCode::End if list_len > 0 => {
                        wiz.model_idx = list_len.saturating_sub(1);
                    }
                    KeyCode::Char('c') => {
                        modal.prompt = Some((
                            PromptKind::SetupCustomModel {
                                role: if is_grounder {
                                    SetupRoleTarget::Grounder
                                } else {
                                    SetupRoleTarget::Worker
                                },
                            },
                            String::new(),
                        ));
                    }
                    KeyCode::Enter => {
                        let chosen = if is_grounder {
                            wiz.grounding_candidates
                                .get(wiz.model_idx)
                                .map(|c| c.id.clone())
                        } else {
                            wiz.worker_candidates
                                .get(wiz.model_idx)
                                .map(|c| c.id.clone())
                        };
                        if let Some(model_id) = chosen {
                            if is_grounder {
                                let entry =
                                    wiz.draft.grounding.get_or_insert_with(Default::default);
                                entry.model = model_id;
                                wiz.option_idx = 0;
                                wiz.step = SetupStep::ReflectionAndCoords;
                                wiz.status =
                                    "Step 5/6: Configure reflection, coordinates & limits.".into();
                            } else {
                                let entry = wiz.draft.worker.get_or_insert_with(Default::default);
                                entry.model = model_id;
                                wiz.sources = ComputerUseSetupWizard::build_sources(session, true);
                                wiz.source_idx = 0;
                                wiz.step = SetupStep::GroundingSource;
                                wiz.status = "Step 3/6: Choose Grounding provider/source (separate from Worker if desired).".into();
                            }
                        } else {
                            modal.prompt = Some((
                                PromptKind::SetupCustomModel {
                                    role: if is_grounder {
                                        SetupRoleTarget::Grounder
                                    } else {
                                        SetupRoleTarget::Worker
                                    },
                                },
                                String::new(),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            SetupStep::ReflectionAndCoords => match event.code {
                KeyCode::Esc => {
                    if let Some(job) = state.model_discovery.take() {
                        job.abort();
                    }
                    exit_wizard = true;
                }
                KeyCode::Char('b') => {
                    wiz.step = SetupStep::GroundingModel;
                }
                KeyCode::Up => wiz.option_idx = (wiz.option_idx + 4) % 5,
                KeyCode::Down => wiz.option_idx = (wiz.option_idx + 1) % 5,
                KeyCode::Char('c') if wiz.option_idx == 1 => {
                    modal.prompt = Some((PromptKind::SetupReflectionModel, String::new()));
                }
                KeyCode::Left if wiz.option_idx == 3 => {
                    wiz.draft.max_trajectory_length =
                        wiz.draft.max_trajectory_length.saturating_sub(1).max(1);
                }
                KeyCode::Right if wiz.option_idx == 3 => {
                    wiz.draft.max_trajectory_length = (wiz.draft.max_trajectory_length + 1).min(8);
                }
                KeyCode::Enter | KeyCode::Char(' ') => match wiz.option_idx {
                    0 => wiz.draft.enable_reflection = !wiz.draft.enable_reflection,
                    1 => {
                        if wiz.draft.reflection.is_none() {
                            if let Some(first) = wiz.worker_candidates.first() {
                                let base = wiz.draft.worker.clone().unwrap_or_default();
                                wiz.draft.reflection = Some(ComputerUseRoleConfig {
                                    model: first.id.clone(),
                                    ..base
                                });
                            }
                        } else {
                            wiz.draft.reflection = None;
                        }
                    }
                    2 => {
                        let cur = CoordinateConvention::ALL
                            .iter()
                            .position(|c| *c == wiz.draft.coordinate_convention)
                            .unwrap_or(0);
                        wiz.draft.coordinate_convention =
                            CoordinateConvention::ALL[(cur + 1) % CoordinateConvention::ALL.len()];
                    }
                    3 => {
                        wiz.draft.max_steps = match wiz.draft.max_steps {
                            ..=10 => 15,
                            11..=15 => 20,
                            16..=20 => 25,
                            _ => 10,
                        };
                    }
                    _ => {
                        wiz.step = SetupStep::QualifyAndSave;
                        wiz.option_idx = 0;
                        wiz.loading = true;
                        wiz.status =
                            "Step 6/6: Running non-mutating Read-Only Qualification…".into();
                        wiz.draft.qualification = None;
                        wiz.qual_report = None;
                        wizard_async =
                            Some(WizardAsyncAction::Qualify(Box::new(wiz.draft.clone())));
                    }
                },
                _ => {}
            },
            SetupStep::QualifyAndSave => match event.code {
                KeyCode::PageUp => wiz.report_scroll = wiz.report_scroll.saturating_sub(3),
                KeyCode::PageDown => wiz.report_scroll = wiz.report_scroll.saturating_add(3),
                KeyCode::Home => wiz.report_scroll = 0,
                KeyCode::Esc => {
                    if let Some(job) = state.model_discovery.take() {
                        job.abort();
                    }
                    exit_wizard = true;
                }
                KeyCode::Char('b') | KeyCode::Left => {
                    if let Some(job) = state.model_discovery.take() {
                        job.abort();
                    }
                    wiz.loading = false;
                    wiz.step = SetupStep::ReflectionAndCoords;
                    wiz.draft.qualification = None;
                    wiz.qual_report = None;
                    wiz.status =
                        "Cancelled check. Press [s] anytime to save without waiting.".into();
                }
                KeyCode::Up => wiz.option_idx = (wiz.option_idx + 2) % 3,
                KeyCode::Down => wiz.option_idx = (wiz.option_idx + 1) % 3,
                KeyCode::Char('q') => {
                    wiz.loading = true;
                    wiz.status =
                        "Checking model (up to 15s/20s)… press [s] to save now or [b] to cancel."
                            .into();
                    wizard_async = Some(WizardAsyncAction::Qualify(Box::new(wiz.draft.clone())));
                }
                KeyCode::Char('s') => save_and_exit = true,
                KeyCode::Enter => match wiz.option_idx {
                    0 => {
                        wiz.loading = true;
                        wiz.status = "Checking model (up to 15s/20s)… press [s] to save now or [b] to cancel.".into();
                        wizard_async =
                            Some(WizardAsyncAction::Qualify(Box::new(wiz.draft.clone())));
                    }
                    1 => save_and_exit = true,
                    _ => {
                        if let Some(job) = state.model_discovery.take() {
                            job.abort();
                        }
                        wiz.loading = false;
                        wiz.step = SetupStep::ReflectionAndCoords;
                    }
                },
                _ => {}
            },
        }
        if save_and_exit {
            if let Some(job) = state.model_discovery.take() {
                job.abort();
            }
            wiz.loading = false;
            let mut cfg = wiz.draft.clone();
            if cfg.qualification.is_none() {
                cfg.qualification = Some(ComputerUseQualificationRecord {
                    status: ComputerUseQualificationStatus::Configured,
                    ..Default::default()
                });
            }
            match session.save_computer_use_config(&cfg) {
                Ok(()) => {
                    modal.status = format!(
                        "Saved ComputerUse config (Worker={}, Grounder={}, status={}).",
                        cfg.worker
                            .as_ref()
                            .map(|w| w.model.as_str())
                            .unwrap_or("follows /model"),
                        cfg.grounding
                            .as_ref()
                            .map(|g| g.model.as_str())
                            .unwrap_or("follows /model"),
                        cfg.qualification
                            .as_ref()
                            .map(|q| q.status.label())
                            .unwrap_or("configured"),
                    );
                    exit_wizard = true;
                }
                Err(e) => wiz.status = format!("Save failed: {e}"),
            }
        }
        if exit_wizard {
            if let Some(job) = state.model_discovery.take() {
                job.abort();
            }
            modal.setup = None;
            modal.refresh(session);
        }
        if let Some(action) = wizard_async {
            dispatch_wizard_async(state, session, action);
        }
        return;
    }

    match event.code {
        KeyCode::Esc => {
            state.modal = ModalState::None;
            return;
        }
        KeyCode::BackTab | KeyCode::Left => {
            let idx = ManagementTab::ALL
                .iter()
                .position(|&t| t == modal.tab)
                .unwrap_or(0);
            modal.tab =
                ManagementTab::ALL[(idx + ManagementTab::ALL.len() - 1) % ManagementTab::ALL.len()];
            modal.selected = 0;
            modal.status.clear();
        }
        KeyCode::Right | KeyCode::Tab => {
            let idx = ManagementTab::ALL
                .iter()
                .position(|&t| t == modal.tab)
                .unwrap_or(0);
            modal.tab = ManagementTab::ALL[(idx + 1) % ManagementTab::ALL.len()];
            modal.selected = 0;
            modal.status.clear();
        }
        KeyCode::Up => {
            let count = modal.item_count();
            if count > 0 {
                modal.selected = (modal.selected + count - 1) % count;
            }
        }
        KeyCode::Down => {
            let count = modal.item_count();
            if count > 0 {
                modal.selected = (modal.selected + 1) % count;
            }
        }
        KeyCode::Char('r') => {
            session.reload_extensions();
            modal.status = "Reloaded extensions, MCP configs, hooks, and runtime state.".into();
        }
        KeyCode::Char('a') => match modal.tab {
            ManagementTab::Mcp => {
                modal.prompt = Some((PromptKind::McpAdd, String::new()));
            }
            ManagementTab::Plugins => {
                modal.prompt = Some((PromptKind::PluginInstall, String::new()));
            }
            ManagementTab::ComputerUse => {
                modal.prompt = Some((PromptKind::ComputerUseInspect, String::new()));
            }
            ManagementTab::Agents => {
                modal.prompt = Some((PromptKind::TaskCreate, String::new()));
            }
            _ => {}
        },
        KeyCode::Char('s') if modal.tab == ManagementTab::ComputerUse => {
            modal.start_setup(session);
        }
        KeyCode::Char('p') if modal.tab == ManagementTab::ComputerUse => {
            if state.force_read_only {
                modal.status = "Blocked: launched with --trust-read-only.".into();
            } else {
                let next = if session.trust_mode() == TrustMode::Trusted {
                    TrustMode::ReadOnly
                } else {
                    TrustMode::Trusted
                };
                session.set_trust_mode(next);
                state.trust_mode = next;
                state.permission_mode = session.permission_mode();
                modal.status = format!("Workspace trust switched to {next:?}.");
            }
        }
        KeyCode::Char('e') => match modal.tab {
            ManagementTab::Mcp => {
                if let Some(srv) = session.mcp().list().get(modal.selected) {
                    let disable = !matches!(srv.status, McpConnectionStatus::Disabled);
                    modal.status = match session.mcp().set_disabled(&srv.name, disable) {
                        Ok(()) => format!(
                            "MCP `{}` {}.",
                            srv.name,
                            if disable { "disabled" } else { "enabled" }
                        ),
                        Err(e) => e,
                    };
                }
            }
            ManagementTab::Plugins => {
                if let Some(p) = session.plugins().list().get(modal.selected) {
                    let next = !p.enabled;
                    modal.status =
                        match session
                            .plugins()
                            .set_enabled(&p.name, next, session.trust_mode())
                        {
                            Ok(()) => {
                                session.reload_extensions();
                                format!(
                                    "Plugin `{}` {}.",
                                    p.name,
                                    if next { "enabled" } else { "disabled" }
                                )
                            }
                            Err(e) => e,
                        };
                }
            }
            ManagementTab::Hooks => {
                let rules = session.hooks().list();
                if let Some(rule) = rules.get(modal.selected) {
                    let next = !rule.enabled;
                    if session.hooks().set_enabled(modal.selected, next) {
                        modal.status = format!(
                            "Hook {} [{}] {}.",
                            rule.event.as_str(),
                            rule.matcher.as_deref().unwrap_or("*"),
                            if next { "enabled" } else { "disabled" }
                        );
                    }
                }
            }
            _ => {}
        },
        KeyCode::Char('d') => match modal.tab {
            ManagementTab::Mcp => {
                if let Some(srv) = session.mcp().list().get(modal.selected) {
                    session.mcp().revoke_token(&srv.name);
                    modal.status = format!("Revoked token/session for MCP `{}`.", srv.name);
                }
            }
            ManagementTab::Connectors => {
                if let Some(c) = session.connectors().list().get(modal.selected) {
                    modal.status = match session.connectors().disconnect(&c.id) {
                        Ok(()) => format!("Disconnected connector `{}`.", c.display_name),
                        Err(e) => e,
                    };
                }
            }
            _ => {}
        },
        KeyCode::Char('x') => match modal.tab {
            ManagementTab::Mcp => {
                if let Some(srv) = session.mcp().list().get(modal.selected) {
                    modal.status = match session.mcp().remove_user_server(&srv.name) {
                        Ok(true) => format!("Removed MCP `{}`.", srv.name),
                        Ok(false) => format!("MCP `{}` is not in user config.", srv.name),
                        Err(e) => e,
                    };
                }
            }
            ManagementTab::Plugins => {
                if let Some(p) = session.plugins().list().get(modal.selected) {
                    modal.status = match session.plugins().remove(&p.name, session.trust_mode()) {
                        Ok(true) => {
                            session.reload_extensions();
                            format!("Removed plugin `{}`.", p.name)
                        }
                        Ok(false) => format!("Plugin `{}` not found.", p.name),
                        Err(e) => e,
                    };
                }
            }
            _ => {}
        },
        KeyCode::Char('c') | KeyCode::Enter => match modal.tab {
            ManagementTab::Mcp => {
                if let Some(srv) = session.mcp().list().get(modal.selected) {
                    if matches!(srv.status, McpConnectionStatus::NeedsAuth) {
                        modal.prompt = Some((
                            PromptKind::McpToken {
                                name: srv.name.clone(),
                            },
                            String::new(),
                        ));
                    } else {
                        let name = srv.name.clone();
                        let mcp = session.mcp().clone();
                        let notice_tx = state.notice_tx.clone();
                        modal.status = format!("Connecting MCP `{name}`…");
                        tokio::spawn(async move {
                            let msg = match mcp
                                .connect(&name, tokio_util::sync::CancellationToken::new())
                                .await
                            {
                                Ok(tools) => (
                                    format!("Connected MCP `{name}` ({} tool(s)).", tools.len()),
                                    false,
                                ),
                                Err(e) => (format!("MCP `{name}` connect failed: {e}"), true),
                            };
                            if let Some(tx) = notice_tx {
                                let _ = tx.send(msg);
                            }
                        });
                    }
                }
            }
            ManagementTab::Plugins => {
                if let Some(p) = session.plugins().list().get(modal.selected) {
                    let next = !p.enabled;
                    modal.status =
                        match session
                            .plugins()
                            .set_enabled(&p.name, next, session.trust_mode())
                        {
                            Ok(()) => {
                                session.reload_extensions();
                                format!(
                                    "Plugin `{}` {}.",
                                    p.name,
                                    if next { "enabled" } else { "disabled" }
                                )
                            }
                            Err(e) => e,
                        };
                }
            }
            ManagementTab::Connectors => {
                if let Some(c) = session.connectors().list().get(modal.selected) {
                    modal.prompt = Some((
                        PromptKind::ConnectorToken { id: c.id.clone() },
                        String::new(),
                    ));
                }
            }
            ManagementTab::Hooks => {
                let rules = session.hooks().list();
                if let Some(rule) = rules.get(modal.selected) {
                    let next = !rule.enabled;
                    if session.hooks().set_enabled(modal.selected, next) {
                        modal.status = format!("Hook {} toggled.", rule.event.as_str());
                    }
                }
            }
            ManagementTab::ComputerUse => {
                modal.prompt = Some((PromptKind::ComputerUseInspect, String::new()));
            }
            ManagementTab::Agents => {
                session.reload_extensions();
                modal.status = "Refreshed orchestration telemetry and plugin agents.".into();
            }
        },
        _ => {}
    }

    if let ModalState::Management(modal) = &mut state.modal {
        modal.refresh(session);
    }
}

fn shortcuts(modal: &ManagementModal) -> menu::Keys<'static> {
    if modal.prompt.is_some() {
        return &[("Enter", "Submit"), ("Esc", "Cancel")];
    }
    if let Some(wiz) = &modal.setup {
        return match wiz.step {
            SetupStep::WorkerSource => &[
                ("↑↓", "Move"),
                ("Enter", "Choose"),
                ("PgUp/PgDn", "Page"),
                ("Esc", "Exit"),
            ],
            SetupStep::GroundingSource => &[
                ("↑↓", "Move"),
                ("Enter", "Choose"),
                ("b", "Back"),
                ("Esc", "Exit"),
            ],
            SetupStep::WorkerModel | SetupStep::GroundingModel => &[
                ("↑↓", "Move"),
                ("Enter", "Choose"),
                ("c", "Custom"),
                ("b", "Back"),
                ("Esc", "Exit"),
            ],
            SetupStep::ReflectionAndCoords if wiz.option_idx == 3 => &[
                ("↑↓", "Move"),
                ("Enter", "Steps"),
                ("← →", "Length"),
                ("Esc", "Exit"),
            ],
            SetupStep::ReflectionAndCoords if wiz.option_idx == 1 => &[
                ("↑↓", "Move"),
                ("Enter", "Change"),
                ("c", "Custom"),
                ("b", "Back"),
                ("Esc", "Exit"),
            ],
            SetupStep::ReflectionAndCoords => &[
                ("↑↓", "Move"),
                ("Enter", "Choose"),
                ("b", "Back"),
                ("Esc", "Exit"),
            ],
            SetupStep::QualifyAndSave => &[
                ("↑↓", "Move"),
                ("Enter", "Choose"),
                ("PgUp/PgDn", "Report"),
                ("q", "Check"),
                ("s", "Save"),
                ("b", "Back"),
                ("Esc", "Exit"),
            ],
        };
    }
    match modal.tab {
        ManagementTab::Mcp => &[
            ("a", "Add"),
            ("Enter", "Connect"),
            ("e", "Toggle"),
            ("d", "Revoke"),
            ("x", "Remove"),
            ("r", "Reload"),
            ("Esc", "Close"),
        ],
        ManagementTab::Plugins => &[
            ("a", "Install"),
            ("Enter", "Toggle"),
            ("x", "Remove"),
            ("r", "Reload"),
            ("Esc", "Close"),
        ],
        ManagementTab::Connectors => &[
            ("Enter", "Connect"),
            ("d", "Disconnect"),
            ("r", "Reload"),
            ("Esc", "Close"),
        ],
        ManagementTab::Hooks => &[("Enter", "Toggle"), ("r", "Reload"), ("Esc", "Close")],
        ManagementTab::ComputerUse => &[
            ("s", "Setup"),
            ("Enter", "Inspect"),
            ("p", "Trust"),
            ("r", "Refresh"),
            ("Esc", "Close"),
        ],
        ManagementTab::Agents => &[("a", "New task"), ("r", "Refresh"), ("Esc", "Close")],
    }
}

fn input_lines(kind: &PromptKind, buf: &str, width: usize, t: &RatatuiTheme) -> Vec<Line<'static>> {
    let label = match kind {
        PromptKind::McpToken { name } => format!("Bearer token for {name}"),
        PromptKind::ConnectorToken { id } => format!("Token for {id} (optional)"),
        PromptKind::McpAdd => "New server   <name> <url-or-command> [args]".into(),
        PromptKind::PluginInstall => "Plugin   <local path or Git URL>".into(),
        PromptKind::ComputerUseInspect => "Inspect locally   <exact app name>".into(),
        PromptKind::TaskCreate => "New task   <subject>".into(),
        PromptKind::SetupCustomEndpoint { role } => format!("{role:?} endpoint URL"),
        PromptKind::SetupCustomModel { role } => format!("{role:?} model ID"),
        PromptKind::SetupReflectionModel => {
            "Reflection model ID   Leave blank to share the worker".into()
        }
    };
    let value = if !buf.is_empty()
        && matches!(
            kind,
            PromptKind::McpToken { .. } | PromptKind::ConnectorToken { .. }
        ) {
        "••••••••".to_owned()
    } else {
        menu::tail(buf, width.saturating_sub(4))
    };
    vec![
        Line::from(Span::styled(truncate_chars(&label, width), menu::accent(t))),
        Line::from(vec![
            Span::styled(" › ", menu::accent(t)),
            Span::raw(value),
            Span::styled("▏", menu::accent(t)),
        ]),
    ]
}

fn tabs(
    frame: &mut Frame<'_>,
    area: Rect,
    modal: &ManagementModal,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let small = area.width < 62;
    let mut left = area.x;
    for (index, tab) in ManagementTab::ALL.iter().enumerate() {
        let title = if area.width < 42 {
            if *tab == modal.tab {
                tab.title()
            } else {
                continue;
            }
        } else if small {
            ["MCP", "Plug", "Apps", "Hooks", "CU", "Agents"][index]
        } else {
            tab.title()
        };
        let label = format!(" {title} ");
        let w = label.len() as u16;
        if left + w > area.right() {
            break;
        }
        let rect = Rect::new(left, area.y, w, area.height.min(1));
        let style = if *tab == modal.tab {
            t.selection_style()
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            menu::dim(t)
        };
        frame.render_widget(Line::from(label).style(style), rect);
        if modal.prompt.is_none() && modal.setup.is_none() {
            hits.management_tabs.push((rect, *tab))
        }
        left += w + u16::from(area.width >= 72);
    }
}

/// Render a name, state and flexible summary. Keep the same layout for every
/// service type so a status change never moves the name or the cursor.
fn service(
    name: &str,
    status: &str,
    summary: String,
    w: usize,
    t: &RatatuiTheme,
) -> Vec<Span<'static>> {
    let a = (w / 3).clamp(12, 27);
    let b = if w < 40 { w.saturating_sub(a) } else { 17 };
    let color = match status.to_lowercase().as_str() {
        "connected" | "enabled" => t.success,
        "failed" | "needs-auth" | "error" => t.warning,
        _ => t.muted,
    };
    vec![
        Span::raw(menu::fit(name, a)),
        Span::styled(menu::fit(status, b), Style::default().fg(color)),
        Span::styled(
            truncate_chars(&summary, w.saturating_sub(a + b)),
            menu::dim(t),
        ),
    ]
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    modal: &ManagementModal,
    state: &AppStateSnapshot,
    t: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let total = modal.item_count();
    let wizard = modal.setup.as_ref();
    let info = if wizard.is_some() {
        "ComputerUse setup"
    } else if modal.prompt.is_some() {
        "Input"
    } else {
        "← →  Sections"
    };
    let height = if wizard.is_some() {
        36
    } else {
        (total.clamp(5, 18) + 12) as u16
    };
    let inner = menu::panel(
        frame,
        area,
        "Control Center",
        info,
        (112, height),
        shortcuts(modal),
        t,
    );
    let [tabs_area, divider, body, rule, detail] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(2),
        Constraint::Length(1),
        Constraint::Length(
            if inner.height < 11 || (wizard.is_some() && inner.height < 15) {
                2
            } else {
                4
            },
        ),
    ])
    .areas(inner);
    tabs(frame, tabs_area, modal, t, hits);
    menu::rule(frame, divider, t);
    menu::rule(frame, rule, t);
    let snap = &modal.snapshot;
    let w = body.width.saturating_sub(3) as usize;
    let mut notes = Vec::new();
    if let Some(wiz) = wizard {
        let mut rows = Vec::new();
        render_setup_wizard(
            wiz,
            body.width as usize,
            body.height as usize,
            &mut rows,
            &mut notes,
            t,
        );
        if wiz.step == SetupStep::QualifyAndSave {
            let [report, actions] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).areas(body);
            menu::document(frame, report, rows, wiz.report_scroll, t, hits);
            let labels = [
                "Run read-only qualification",
                "Save ComputerUse configuration",
                "Back to reflection and coordinates",
            ];
            for (row, idx) in menu::window(labels.len(), wiz.option_idx, actions.height).enumerate()
            {
                menu::entry(
                    frame,
                    menu::at(actions, row),
                    idx == wiz.option_idx,
                    vec![Span::raw(labels[idx])],
                    t,
                );
            }
        } else {
            frame.render_widget(Paragraph::new(rows).style(t.surface_style()), body);
        }
    } else if total == 0 {
        let (title, tip) = match modal.tab {
            ManagementTab::Mcp => (
                "No MCP servers",
                "Press a to add a local command or a server URL.",
            ),
            ManagementTab::Plugins => (
                "No installed plugins",
                "Press a to install a trusted plugin.",
            ),
            ManagementTab::Connectors => {
                ("No connectors available", "Press r to reload the catalog.")
            }
            ManagementTab::Hooks => (
                "No workspace hooks",
                "Press r to reload the workspace configuration.",
            ),
            _ => ("No entries", "Press r to refresh."),
        };
        menu::empty(frame, body, title, tip, t);
        notes.push(Line::from(Span::styled(
            "Use Tab or the arrow keys to switch sections.",
            menu::dim(t),
        )));
    } else {
        let range = menu::window(total, modal.selected, body.height);
        for (row, i) in range.enumerate() {
            let rect = menu::at(body, row);
            let sel = i == modal.selected;
            let parts = match modal.tab {
                ManagementTab::Mcp => {
                    let e = &snap.mcp_servers[i];
                    let status = match e.status {
                        McpConnectionStatus::Connected => "Connected",
                        McpConnectionStatus::Configured => "Configured",
                        McpConnectionStatus::NeedsAuth => "Needs-auth",
                        McpConnectionStatus::Failed => "Failed",
                        McpConnectionStatus::Disabled => "Disabled",
                    };
                    if sel {
                        notes.push(Line::from(format!(
                            "{}   ·   {}",
                            e.name,
                            e.config.summary_label()
                        )));
                        if let Some(err) = &e.last_error {
                            notes.push(Line::from(Span::styled(
                                err.clone(),
                                Style::default().fg(t.error),
                            )))
                        }
                        notes.push(Line::from(Span::styled(
                            if e.tools.is_empty() {
                                "No tools connected".into()
                            } else {
                                e.tools
                                    .iter()
                                    .map(|tool| tool.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            },
                            menu::dim(t),
                        )));
                    }
                    service(
                        &e.name,
                        status,
                        format!("{} tools   ·   {}", e.tools.len(), e.source),
                        w,
                        t,
                    )
                }
                ManagementTab::Plugins => {
                    let p = &snap.plugins[i];
                    if sel {
                        notes.push(Line::from(format!(
                            "{}   ·   {:?} scope   ·   {}",
                            p.name,
                            p.scope,
                            if p.trusted { "Trusted" } else { "Untrusted" }
                        )));
                        notes.push(Line::from(format!(
                            "{} commands   {} skills   {} agents   {} hooks   {} MCP",
                            p.commands.len(),
                            p.skills.len(),
                            p.agents.len(),
                            p.hooks.len(),
                            p.mcp_servers.len()
                        )));
                    }
                    service(
                        &p.name,
                        if p.enabled { "Enabled" } else { "Disabled" },
                        format!("{:?}   ·   {} commands", p.scope, p.commands.len()),
                        w,
                        t,
                    )
                }
                ManagementTab::Connectors => {
                    let c = &snap.connectors[i];
                    if sel {
                        notes.push(Line::from(format!(
                            "{}   ·   {}   ·   {:?}",
                            c.id, c.endpoint_or_command, c.auth_state
                        )));
                        notes.push(Line::from(format!(
                            "Read tools   {}",
                            c.read_tools.join(", ")
                        )));
                        notes.push(Line::from(format!(
                            "Write tools  {}",
                            c.write_tools.join(", ")
                        )));
                    }
                    service(
                        &c.display_name,
                        &format!("{:?}", c.status),
                        format!("{:?}   ·   {}", c.auth_state, c.endpoint_or_command),
                        w,
                        t,
                    )
                }
                ManagementTab::Hooks => {
                    let r = &snap.hooks[i];
                    if sel {
                        notes.push(Line::from(format!(
                            "{}   ·   {}s   ·   Workspace access {:?}",
                            r.source, r.timeout_secs, state.trust_mode
                        )));
                        notes.push(Line::from(r.command.clone()));
                    }
                    service(
                        r.event.as_str(),
                        if r.enabled { "Enabled" } else { "Disabled" },
                        format!(
                            "{}   ·   {}",
                            r.matcher.as_deref().unwrap_or("*"),
                            r.command
                        ),
                        w,
                        t,
                    )
                }
                ManagementTab::ComputerUse => {
                    let line = snap
                        .computer_use_lines
                        .get(i)
                        .map(String::as_str)
                        .unwrap_or("No status available");
                    if sel {
                        notes.push(Line::from(line.to_owned()))
                    }
                    vec![Span::raw(truncate_chars(line, w))]
                }
                ManagementTab::Agents if i == 0 => {
                    if sel {
                        notes.push(Line::from(
                            "Press a to create a task or r to refresh activity.",
                        ));
                    }
                    vec![
                        Span::styled("Session activity", menu::accent(t)),
                        Span::raw(format!(
                            "    {} tasks   ·   {} plugin agents",
                            snap.task_count,
                            snap.plugin_agents.len()
                        )),
                    ]
                }
                ManagementTab::Agents if i <= snap.agent_telemetry_lines.len() => {
                    let line = &snap.agent_telemetry_lines[i - 1];
                    if sel {
                        notes.push(Line::from(line.clone()))
                    }
                    vec![Span::styled(truncate_chars(line, w), menu::dim(t))]
                }
                ManagementTab::Agents => {
                    let a = &snap.plugin_agents[i - 1 - snap.agent_telemetry_lines.len()];
                    if sel {
                        notes.push(Line::from(a.description.clone()))
                    }
                    service(&a.agent_name, &a.plugin_name, a.description.clone(), w, t)
                }
            };
            menu::entry(frame, rect, sel, parts, t);
            if modal.prompt.is_none() {
                hits.modal_buttons.push((rect, i))
            }
        }
        if total > body.height as usize {
            notes.insert(
                0,
                Line::from(Span::styled(
                    menu::position(modal.selected, total),
                    menu::dim(t),
                )),
            );
        }
    }
    if let Some((kind, buf)) = &modal.prompt {
        notes = input_lines(kind, buf, detail.width as usize, t);
    } else if !modal.status.is_empty() {
        notes.insert(
            0,
            Line::from(Span::styled(
                modal.status.clone(),
                Style::default().fg(t.warning),
            )),
        );
    }
    frame.render_widget(
        Paragraph::new(notes)
            .style(t.surface_style())
            .wrap(Wrap { trim: false }),
        detail,
    );
}

fn dispatch_wizard_async(
    state: &mut AppStateSnapshot,
    session: &RuntimeSession,
    action: WizardAsyncAction,
) {
    if let Some(job) = state.model_discovery.take() {
        job.abort();
    }
    let s = session.clone();
    match action {
        WizardAsyncAction::Discover { role, role_cfg } => {
            state.model_discovery = Some(tokio::spawn(async move {
                let result = s
                    .discover_computer_use_candidates(role, role_cfg.as_ref())
                    .await;
                ModelDiscoveryOutcome::ComputerUseCandidates { role, result }
            }));
        }
        WizardAsyncAction::Qualify(cfg) => {
            state.model_discovery = Some(tokio::spawn(async move {
                let rep = s
                    .qualify_computer_use(&cfg, tokio_util::sync::CancellationToken::new())
                    .await;
                ModelDiscoveryOutcome::ComputerUseQualification(rep)
            }));
        }
    }
}

fn viewport_window(total: usize, selected: usize, body_h: usize) -> (usize, usize) {
    if total == 0 {
        return (0, 0);
    }
    if total <= body_h {
        return (0, total);
    }
    // Reserve 1 row for the scroll indicator footer when overflowing.
    let slots = body_h.saturating_sub(1).max(1);
    let sel = selected.min(total - 1);
    let start = (sel + 1)
        .saturating_sub(slots)
        .min(total.saturating_sub(slots));
    let end = (start + slots).min(total);
    (start, end)
}

fn pad_truncated_row(text: &str, max_w: usize, pad: bool) -> String {
    let clipped = truncate_chars(text, max_w);
    if !pad {
        return clipped;
    }
    let w = unicode_width::UnicodeWidthStr::width(clipped.as_str());
    if w >= max_w {
        clipped
    } else {
        format!("{clipped}{}", " ".repeat(max_w - w))
    }
}

fn scroll_footer_line(
    start: usize,
    end: usize,
    total: usize,
    theme: &RatatuiTheme,
) -> Line<'static> {
    let above = start;
    let below = total.saturating_sub(end);
    Line::from(Span::styled(
        format!(
            "  Showing {}-{} of {}  (↑ {} above · ↓ {} below · PgUp/PgDn scroll)",
            start + 1,
            end,
            total,
            above,
            below
        ),
        menu::dim(theme),
    ))
}

fn format_ctx_compact(ctx: Option<u64>) -> String {
    match ctx {
        Some(c) if c >= 1_000_000 => format!("{:.1}M", c as f64 / 1_000_000.0),
        Some(c) if c >= 1_000 => format!("{}k", c / 1_000),
        Some(c) => format!("{c}"),
        None => "-".into(),
    }
}

fn render_setup_wizard(
    wiz: &ComputerUseSetupWizard,
    max_w: usize,
    body_h: usize,
    rows: &mut Vec<Line<'static>>,
    detail_lines: &mut Vec<Line<'static>>,
    theme: &RatatuiTheme,
) {
    let worker_desc = wiz
        .draft
        .worker
        .as_ref()
        .map(|w| {
            if w.model.is_empty() {
                w.endpoint.as_deref().unwrap_or("active").to_string()
            } else {
                w.model.clone()
            }
        })
        .unwrap_or_else(|| "unset".into());
    let grounder_desc = wiz
        .draft
        .grounding
        .as_ref()
        .map(|g| {
            if g.model.is_empty() {
                g.endpoint.as_deref().unwrap_or("active").to_string()
            } else {
                g.model.clone()
            }
        })
        .unwrap_or_else(|| "unset".into());

    let steps = [
        (SetupStep::WorkerSource, "Planner"),
        (SetupStep::WorkerModel, "Model"),
        (SetupStep::GroundingSource, "Clicker"),
        (SetupStep::GroundingModel, "Model"),
        (SetupStep::ReflectionAndCoords, "Options"),
        (SetupStep::QualifyAndSave, "Test/Save"),
    ];
    let mut breadcrumb_spans = Vec::new();
    for (index, (step, name)) in steps.iter().enumerate() {
        let active = *step == wiz.step;
        let label = if !active && max_w < 72 {
            format!(" {} ", index + 1)
        } else {
            format!(" {} {name} ", index + 1)
        };
        breadcrumb_spans.push(Span::styled(
            label,
            if active {
                theme
                    .selection_style()
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                menu::dim(theme)
            },
        ));
    }
    if body_h >= 8 {
        rows.push(Line::from(breadcrumb_spans));

        rows.push(Line::from(Span::styled(
            truncate_chars(
                &format!(
                    "Agent-S3 Setup · Worker=[{}] · Grounder=[{}] · Coords=[{}]",
                    worker_desc,
                    grounder_desc,
                    wiz.draft.coordinate_convention.label(),
                ),
                max_w,
            ),
            Style::default()
                .bg(theme.surface)
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
    }
    // Reserve one heading row below the optional breadcrumb and summary.
    let list_body_h = body_h.saturating_sub(rows.len() + 1).max(1);

    match wiz.step {
        SetupStep::WorkerSource | SetupStep::GroundingSource => {
            let heading = if wiz.step == SetupStep::GroundingSource {
                "Step 3/6 — Choose Grounding Provider Source (supports independent local or cloud VLM):"
            } else {
                "Step 1/6 — Choose Worker Provider Source:"
            };
            rows.push(Line::from(Span::styled(heading, menu::dim(theme))));
            let (start, end) = viewport_window(wiz.sources.len(), wiz.source_idx, list_body_h);
            for (i, opt) in wiz.sources.iter().enumerate().skip(start).take(end - start) {
                let sel = i == wiz.source_idx;
                let line = pad_truncated_row(
                    &format!("{} {}", if sel { "›" } else { " " }, opt.label),
                    max_w,
                    sel,
                );
                rows.push(Line::from(line).style(if sel {
                    theme.selection_style()
                } else {
                    theme.surface_style()
                }));
            }
            if wiz.sources.len() > (end - start) {
                rows.push(scroll_footer_line(start, end, wiz.sources.len(), theme));
            }
        }
        SetupStep::WorkerModel | SetupStep::GroundingModel => {
            let is_grounder = wiz.step == SetupStep::GroundingModel;
            let list = if is_grounder {
                &wiz.grounding_candidates
            } else {
                &wiz.worker_candidates
            };
            rows.push(Line::from(Span::styled(
                if is_grounder {
                    "Step 4/6 — Ranked Grounding Candidates (Enter select · [c] custom model ID):"
                } else {
                    "Step 2/6 — Ranked Worker Candidates (Enter select · [c] custom model ID):"
                },
                menu::dim(theme),
            )));
            if wiz.loading {
                rows.push(Line::from(Span::styled(
                    "  ⠋ Discovering & ranking candidate models from provider…",
                    Style::default().bg(theme.surface).fg(theme.warning),
                )));
            } else if list.is_empty() {
                rows.push(Line::from(Span::styled(
                    "  No discovered models. Press [c] or Enter to enter a custom model ID.",
                    menu::dim(theme),
                )));
            } else {
                let (start, end) = viewport_window(list.len(), wiz.model_idx, list_body_h);
                for (i, cand) in list.iter().enumerate().skip(start).take(end - start) {
                    let sel = i == wiz.model_idx;
                    let ctx = format_ctx_compact(cand.context_window);
                    let line = pad_truncated_row(
                        &format!(
                            "{} [{:<3}] {} {:>5} · {}",
                            if sel { "›" } else { " " },
                            cand.tier.badge(),
                            cand.id,
                            ctx,
                            cand.reason
                        ),
                        max_w,
                        sel,
                    );
                    let fg = match cand.tier {
                        RoleCompatibilityTier::KnownGroundingModel
                        | RoleCompatibilityTier::KnownWorkerCandidate => theme.success,
                        RoleCompatibilityTier::ExperimentalCandidate => theme.warning,
                        RoleCompatibilityTier::IncompatibleNoVision => theme.error,
                        _ => theme.fg,
                    };
                    rows.push(Line::from(line).style(if sel {
                        theme.selection_style()
                    } else {
                        Style::default().bg(theme.surface).fg(fg)
                    }));
                }
                if list.len() > (end - start) {
                    rows.push(scroll_footer_line(start, end, list.len(), theme));
                }
            }
        }
        SetupStep::ReflectionAndCoords => {
            rows.push(Line::from(Span::styled(
                "Step 5/6 — Reflection, Coordinate Calibration & Step Limits:",
                menu::dim(theme),
            )));
            let items = [
                format!(
                    "Check after actions: {}",
                    if wiz.draft.enable_reflection {
                        "yes"
                    } else {
                        "no"
                    }
                ),
                format!(
                    "Extra checker model: {} (Enter toggle · c custom)",
                    wiz.draft
                        .reflection
                        .as_ref()
                        .map(|r| r.model.as_str())
                        .unwrap_or("same as planner")
                ),
                format!(
                    "Coordinate style: {} (Enter cycle)",
                    wiz.draft.coordinate_convention.label()
                ),
                format!(
                    "Limits: max steps={} (Enter cycle) · history={} (←/→ adjust)",
                    wiz.draft.max_steps, wiz.draft.max_trajectory_length
                ),
                "[Continue -> Test & Save]".into(),
            ];
            for (i, item) in items.iter().enumerate() {
                let sel = i == wiz.option_idx;
                rows.push(
                    Line::from(truncate_chars(
                        &format!("{} {}", if sel { "›" } else { " " }, item),
                        max_w,
                    ))
                    .style(if sel {
                        theme.selection_style()
                    } else {
                        theme.surface_style()
                    }),
                );
            }
        }
        SetupStep::QualifyAndSave => {
            let status_badge = wiz
                .draft
                .qualification
                .as_ref()
                .map(|q| q.status.label())
                .unwrap_or("configured");
            rows.push(Line::from(Span::styled(
                format!("Step 6/6 — Read-Only Qualification & Save (state: {status_badge})"),
                Style::default()
                    .bg(theme.surface)
                    .fg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            )));
            if wiz.loading {
                rows.push(Line::from(Span::styled(
                    "  ⠋ Testing model (up to 15s/20s)… press [s] to save now or [b] to cancel",
                    Style::default().bg(theme.surface).fg(theme.warning),
                )));
            } else if let Some(rep) = &wiz.qual_report {
                for l in &rep.lines {
                    rows.push(Line::from(format!("  {l}")));
                }
            }
        }
    }
    detail_lines.push(Line::from(Span::styled(
        truncate_chars(&wiz.status, max_w),
        Style::default().bg(theme.surface).fg(theme.warning),
    )));
}
