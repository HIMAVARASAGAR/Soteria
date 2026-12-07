//! Interactive management UI for MCP servers, plugins, connectors, hooks, ComputerUse, and agents.

use crate::app::{AppStateSnapshot, HitRegions, ModalState, TranscriptItem};
use crate::overlays::overlay_frame;
use crate::render::truncate_chars;
use crate::theme::RatatuiTheme;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Paragraph, Wrap},
};
use soteria_runtime::{
    ConnectorDescriptor, HookRule, LoadedPlugin, McpConnectionStatus, McpServerConfig,
    McpServerEntryState, PluginAgentDef, RuntimeSession, mcp::StoredOAuthToken,
};
use soteria_security::trust::TrustMode;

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
    ComputerUseRun,
    TaskCreate,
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
}

impl ManagementModal {
    pub fn new(tab: ManagementTab, session: &RuntimeSession) -> Self {
        let mut modal = Self {
            tab,
            selected: 0,
            status: String::new(),
            prompt: None,
            snapshot: ManagementSnapshot::default(),
        };
        modal.refresh(session);
        modal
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
            ManagementTab::Agents => self.snapshot.plugin_agents.len() + 1,
        }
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

pub fn key(state: &mut AppStateSnapshot, session: &RuntimeSession, event: KeyEvent) {
    let mut close_modal = false;
    let mut spawn_notice: Option<(String, bool)> = None;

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
                    PromptKind::ComputerUseRun if !value.is_empty() => {
                        let s = session.clone();
                        let notice_tx = state.notice_tx.clone();
                        spawn_notice = Some((format!("Starting Agent-S3 task: {value}"), false));
                        close_modal = true;
                        tokio::spawn(async move {
                            let res = s
                                .run_computer_use_task(
                                    &value,
                                    12,
                                    true,
                                    tokio_util::sync::CancellationToken::new(),
                                )
                                .await;
                            let msg = match res {
                                Ok(rep) => (
                                    format!(
                                        "Agent-S3 completed ({}) in {} step(s).",
                                        rep.completion_status,
                                        rep.steps.len()
                                    ),
                                    false,
                                ),
                                Err(e) => (format!("Agent-S3 failed: {e}"), true),
                            };
                            if let Some(tx) = notice_tx {
                                let _ = tx.send(msg);
                            }
                        });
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
        return;
    }

    match event.code {
        KeyCode::Esc => {
            state.modal = ModalState::None;
            return;
        }
        KeyCode::Left => {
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
                modal.prompt = Some((PromptKind::ComputerUseRun, String::new()));
            }
            ManagementTab::Agents => {
                modal.prompt = Some((PromptKind::TaskCreate, String::new()));
            }
            _ => {}
        },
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
                modal.prompt = Some((PromptKind::ComputerUseRun, String::new()));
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

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    modal: &ManagementModal,
    state: &AppStateSnapshot,
    theme: &RatatuiTheme,
    hits: &mut HitRegions,
) {
    let inner = overlay_frame(
        frame,
        area,
        "Soteria Control Center · ←→/Tab switch section · Esc close",
        104,
        30,
        theme,
    );
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(6),
            Constraint::Length(5),
            Constraint::Length(1),
        ])
        .split(inner);

    // Tab strip
    let mut tab_spans = Vec::new();
    for tab in ManagementTab::ALL {
        let active = *tab == modal.tab;
        tab_spans.push(Span::styled(
            format!(" {} ", tab.title()),
            if active {
                Style::default()
                    .bg(theme.selection)
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(theme.surface).fg(theme.muted)
            },
        ));
        tab_spans.push(Span::styled(" ", theme.surface_style()));
    }
    let header_lines = vec![
        Line::from(tab_spans),
        Line::from(Span::styled(
            "─".repeat(sections[0].width as usize),
            Style::default().bg(theme.surface).fg(theme.border),
        )),
    ];
    frame.render_widget(
        Paragraph::new(Text::from(header_lines)).style(theme.surface_style()),
        sections[0],
    );

    // Body list
    let mut rows = Vec::new();
    let mut detail_lines = Vec::new();
    let max_w = sections[1].width.saturating_sub(2) as usize;

    match modal.tab {
        ManagementTab::Mcp => {
            let entries = &modal.snapshot.mcp_servers;
            if entries.is_empty() {
                rows.push(Line::from(Span::styled(
                    "No MCP servers configured. Press `a` to add one.",
                    theme.muted_style(),
                )));
            } else {
                for (i, e) in entries.iter().enumerate() {
                    let sel = i == modal.selected;
                    let status_str = match e.status {
                        McpConnectionStatus::Connected => "connected",
                        McpConnectionStatus::Configured => "configured",
                        McpConnectionStatus::NeedsAuth => "needs-auth",
                        McpConnectionStatus::Disabled => "disabled",
                        McpConnectionStatus::Failed => "failed",
                    };
                    let row_y = sections[1].y + i as u16;
                    if row_y < sections[1].y + sections[1].height {
                        hits.modal_buttons
                            .push((Rect::new(sections[1].x, row_y, sections[1].width, 1), i));
                    }
                    let txt = truncate_chars(
                        &format!(
                            "{} {} [{}] ({}) · {} tools · {}",
                            if sel { "›" } else { " " },
                            e.name,
                            status_str,
                            e.source,
                            e.tools.len(),
                            e.config.summary_label()
                        ),
                        max_w,
                    );
                    rows.push(Line::from(txt).style(if sel {
                        Style::default().bg(theme.selection).fg(theme.fg)
                    } else {
                        theme.surface_style()
                    }));
                }
                if let Some(sel_srv) = entries.get(modal.selected) {
                    detail_lines.push(Line::from(format!(
                        "Selected: {} · Tools: {}",
                        sel_srv.name,
                        if sel_srv.tools.is_empty() {
                            "(none connected)".into()
                        } else {
                            sel_srv
                                .tools
                                .iter()
                                .map(|t| t.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        }
                    )));
                    if let Some(err) = &sel_srv.last_error {
                        detail_lines.push(Line::from(Span::styled(
                            format!("Last error: {err}"),
                            Style::default().bg(theme.surface).fg(theme.error),
                        )));
                    }
                }
            }
        }
        ManagementTab::Plugins => {
            let plugins = &modal.snapshot.plugins;
            if plugins.is_empty() {
                rows.push(Line::from(Span::styled(
                    "No plugins installed. Press `a` to install local path or git URL.",
                    theme.muted_style(),
                )));
            } else {
                for (i, p) in plugins.iter().enumerate() {
                    let sel = i == modal.selected;
                    let row_y = sections[1].y + i as u16;
                    if row_y < sections[1].y + sections[1].height {
                        hits.modal_buttons
                            .push((Rect::new(sections[1].x, row_y, sections[1].width, 1), i));
                    }
                    let txt = truncate_chars(
                        &format!(
                            "{} {} [{}] ({:?}, trusted={}) · {} cmds, {} skills, {} agents, {} hooks, {} MCP",
                            if sel { "›" } else { " " },
                            p.name,
                            if p.enabled { "enabled" } else { "disabled" },
                            p.scope,
                            p.trusted,
                            p.commands.len(),
                            p.skills.len(),
                            p.agents.len(),
                            p.hooks.len(),
                            p.mcp_servers.len(),
                        ),
                        max_w,
                    );
                    rows.push(Line::from(txt).style(if sel {
                        Style::default().bg(theme.selection).fg(theme.fg)
                    } else {
                        theme.surface_style()
                    }));
                }
            }
        }
        ManagementTab::Connectors => {
            let conns = &modal.snapshot.connectors;
            for (i, c) in conns.iter().enumerate() {
                let sel = i == modal.selected;
                let row_y = sections[1].y + i as u16;
                if row_y < sections[1].y + sections[1].height {
                    hits.modal_buttons
                        .push((Rect::new(sections[1].x, row_y, sections[1].width, 1), i));
                }
                let txt = truncate_chars(
                    &format!(
                        "{} {} (`{}`) [{:?}, auth={:?}] · {}",
                        if sel { "›" } else { " " },
                        c.display_name,
                        c.id,
                        c.status,
                        c.auth_state,
                        c.endpoint_or_command
                    ),
                    max_w,
                );
                rows.push(Line::from(txt).style(if sel {
                    Style::default().bg(theme.selection).fg(theme.fg)
                } else {
                    theme.surface_style()
                }));
            }
            if let Some(c) = conns.get(modal.selected) {
                detail_lines.push(Line::from(format!(
                    "Read tools: [{}] | Write tools: [{}]",
                    c.read_tools.join(", "),
                    c.write_tools.join(", ")
                )));
            }
        }
        ManagementTab::Hooks => {
            let rules = &modal.snapshot.hooks;
            if rules.is_empty() {
                rows.push(Line::from(Span::styled(
                    "No hooks loaded. Configure ~/.config/soteria/hooks.json, .soteria/hooks.json, or plugins.",
                    theme.muted_style(),
                )));
            } else {
                for (i, r) in rules.iter().enumerate() {
                    let sel = i == modal.selected;
                    let row_y = sections[1].y + i as u16;
                    if row_y < sections[1].y + sections[1].height {
                        hits.modal_buttons
                            .push((Rect::new(sections[1].x, row_y, sections[1].width, 1), i));
                    }
                    let txt = truncate_chars(
                        &format!(
                            "{} [{}] {} [{}] ({}) -> {} ({}s)",
                            if sel { "›" } else { " " },
                            if r.enabled { "on" } else { "off" },
                            r.event.as_str(),
                            r.matcher.as_deref().unwrap_or("*"),
                            r.source,
                            r.command,
                            r.timeout_secs
                        ),
                        max_w,
                    );
                    rows.push(Line::from(txt).style(if sel {
                        Style::default().bg(theme.selection).fg(theme.fg)
                    } else {
                        theme.surface_style()
                    }));
                }
            }
            detail_lines.push(Line::from(format!(
                "Workspace hooks execute only in Trusted mode (current: {:?}).",
                state.trust_mode
            )));
        }
        ManagementTab::ComputerUse => {
            for (i, line) in modal.snapshot.computer_use_lines.iter().enumerate() {
                let sel = i == modal.selected;
                rows.push(Line::from(truncate_chars(line, max_w)).style(if sel {
                    Style::default().bg(theme.selection).fg(theme.fg)
                } else {
                    theme.surface_style()
                }));
            }
        }
        ManagementTab::Agents => {
            for line in &modal.snapshot.agent_telemetry_lines {
                rows.push(Line::from(truncate_chars(line, max_w)));
            }
            rows.push(Line::from(""));
            if modal.snapshot.plugin_agents.is_empty() {
                rows.push(Line::from(Span::styled(
                    "No plugin-defined agents installed. Built-in depth-capped subagent runtime active.",
                    theme.muted_style(),
                )));
            } else {
                for a in &modal.snapshot.plugin_agents {
                    rows.push(Line::from(format!(
                        "  {}:{} — {}",
                        a.plugin_name, a.agent_name, a.description
                    )));
                }
            }
            detail_lines.push(Line::from(format!(
                "Session DAG tasks: {}",
                modal.snapshot.task_count
            )));
        }
    }

    frame.render_widget(
        Paragraph::new(Text::from(rows))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        sections[1],
    );

    if let Some((kind, buf)) = &modal.prompt {
        let label = match kind {
            PromptKind::McpToken { name } => {
                format!("Bearer token for `{name}` (Enter to submit): ")
            }
            PromptKind::ConnectorToken { id } => {
                format!("Token for `{id}` (optional, Enter to connect): ")
            }
            PromptKind::McpAdd => "Add MCP (`<name> <url-or-cmd> [args]`): ".into(),
            PromptKind::PluginInstall => "Install plugin (`<local-path-or-git-url>`): ".into(),
            PromptKind::ComputerUseRun => "Agent-S3 task instruction: ".into(),
            PromptKind::TaskCreate => "New DAG task subject: ".into(),
        };
        detail_lines.insert(
            0,
            Line::from(vec![
                Span::styled(label, Style::default().bg(theme.surface).fg(theme.accent)),
                Span::styled(
                    format!("{buf}_"),
                    Style::default()
                        .bg(theme.surface)
                        .fg(theme.fg)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
        );
    } else if !modal.status.is_empty() {
        detail_lines.insert(
            0,
            Line::from(Span::styled(
                modal.status.clone(),
                Style::default().bg(theme.surface).fg(theme.warning),
            )),
        );
    }

    frame.render_widget(
        Paragraph::new(Text::from(detail_lines))
            .style(theme.surface_style())
            .wrap(Wrap { trim: false }),
        sections[2],
    );

    let hint = match modal.tab {
        ManagementTab::Mcp => {
            "Enter/c connect · e enable/disable · a add · d revoke · x remove · r reload"
        }
        ManagementTab::Plugins => "Enter/e enable/disable · a install · x remove · r reload",
        ManagementTab::Connectors => "Enter/c connect · d disconnect · r reload",
        ManagementTab::Hooks => "Enter/e toggle enabled · r reload",
        ManagementTab::ComputerUse => {
            "Enter/a run Agent-S3 task · p toggle Trust · r refresh probes"
        }
        ManagementTab::Agents => "a create DAG task · r refresh telemetry",
    };
    frame.render_widget(
        Paragraph::new(truncate_chars(hint, sections[3].width as usize))
            .style(Style::default().bg(theme.surface).fg(theme.muted)),
        sections[3],
    );
}
