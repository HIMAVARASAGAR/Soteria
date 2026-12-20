//! Built-in interactive command metadata and parsing shared by terminal clients.

use soteria_providers::ReasoningCapability;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandId {
    Effort,
    Thinking,
    Provider,
    Model,
    Context,
    RequestSize,
    Compact,
    Theme,
    Diff,
    Capabilities,
    Audit,
    Config,
    Help,
    Commands,
    Resume,
    ReadOnly,
    Security,
    Details,
    Export,
    Queue,
    Mcp,
    Plugin,
    Connectors,
    Hooks,
    Skills,
    Permissions,
    Status,
    Cost,
    Copy,
    Rename,
    Tag,
    Branch,
    Memory,
    Doctor,
    Version,
    Tasks,
    Agents,
    ComputerUse,
    Clear,
    Exit,
}

#[derive(Debug)]
pub struct CommandSpec {
    pub id: CommandId,
    pub slash: &'static str,
    pub aliases: &'static [&'static str],
    pub arguments: &'static str,
    pub label: &'static str,
    pub category: &'static str,
}

impl CommandSpec {
    pub fn available(&self, capability: ReasoningCapability) -> bool {
        match self.id {
            CommandId::Thinking => matches!(capability, ReasoningCapability::Budget { .. }),
            _ => true,
        }
    }
}

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: CommandId::Effort,
        slash: "/effort",
        aliases: &[],
        arguments: "[level|auto|status]",
        label: "Choose reasoning effort for the active model",
        category: "Providers",
    },
    CommandSpec {
        id: CommandId::Thinking,
        slash: "/thinking",
        aliases: &["/think"],
        arguments: "[budget|auto|status]",
        label: "Configure the model’s thinking token budget",
        category: "Providers",
    },
    CommandSpec {
        id: CommandId::Provider,
        slash: "/provider",
        aliases: &[],
        arguments: "",
        label: "Add, edit, authenticate or activate provider profiles",
        category: "Providers",
    },
    CommandSpec {
        id: CommandId::Model,
        slash: "/model",
        aliases: &[],
        arguments: "[model|default|refresh]",
        label: "Discover models or select a model for the active provider",
        category: "Providers",
    },
    CommandSpec {
        id: CommandId::Security,
        slash: "/security",
        aliases: &[],
        arguments: "[trust|revoke]",
        label: "Inspect or change workspace trust",
        category: "Security",
    },
    CommandSpec {
        id: CommandId::RequestSize,
        slash: "/request-size",
        aliases: &[],
        arguments: "",
        label: "See which parts of the request use the most tokens",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Context,
        slash: "/context",
        aliases: &[],
        arguments: "",
        label: "Inspect the context budget and token usage",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Compact,
        slash: "/compact",
        aliases: &[],
        arguments: "",
        label: "Compact older messages into conversation memory",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Theme,
        slash: "/theme",
        aliases: &["/themes"],
        arguments: "[palette]",
        label: "Change the terminal theme",
        category: "Appearance",
    },
    CommandSpec {
        id: CommandId::Diff,
        slash: "/diff",
        aliases: &[],
        arguments: "",
        label: "Review session file changes",
        category: "Workspace",
    },
    CommandSpec {
        id: CommandId::Capabilities,
        slash: "/capabilities",
        aliases: &[],
        arguments: "",
        label: "Inspect host capabilities",
        category: "Security",
    },
    CommandSpec {
        id: CommandId::Audit,
        slash: "/audit",
        aliases: &["/scan"],
        arguments: "",
        label: "Scan workspace files and inspect findings",
        category: "Security",
    },
    CommandSpec {
        id: CommandId::Config,
        slash: "/config",
        aliases: &["/settings"],
        arguments: "",
        label: "Inspect configuration",
        category: "Settings",
    },
    CommandSpec {
        id: CommandId::Help,
        slash: "/help",
        aliases: &[],
        arguments: "",
        label: "Show keybindings and available commands",
        category: "Help",
    },
    CommandSpec {
        id: CommandId::Commands,
        slash: "/commands",
        aliases: &[],
        arguments: "[filter]",
        label: "Search available commands",
        category: "View",
    },
    CommandSpec {
        id: CommandId::Resume,
        slash: "/resume",
        aliases: &["/continue"],
        arguments: "[session]",
        label: "Resume a saved workspace conversation",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::ReadOnly,
        slash: "/read-only",
        aliases: &[],
        arguments: "",
        label: "Restrict the current session to read-only access",
        category: "Security",
    },
    CommandSpec {
        id: CommandId::Details,
        slash: "/details",
        aliases: &[],
        arguments: "",
        label: "Expand or collapse tool output",
        category: "View",
    },
    CommandSpec {
        id: CommandId::Export,
        slash: "/export",
        aliases: &[],
        arguments: "[md|json|jsonl] [filename]",
        label: "Export deterministic conversation transcript without LLM",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Queue,
        slash: "/queue",
        aliases: &[],
        arguments: "[clear|drop <index>]",
        label: "Inspect or manage queued follow-up prompts",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Mcp,
        slash: "/mcp",
        aliases: &[],
        arguments: "[list|add|remove|connect|enable|disable|tools|resources|prompts]",
        label: "Inspect, configure, authenticate, and manage MCP servers",
        category: "Extensions",
    },
    CommandSpec {
        id: CommandId::Plugin,
        slash: "/plugin",
        aliases: &["/plugins"],
        arguments: "[list|install|enable|disable|remove]",
        label: "Install, enable, disable, or inspect Soteria plugins",
        category: "Extensions",
    },
    CommandSpec {
        id: CommandId::Connectors,
        slash: "/connectors",
        aliases: &["/integrations"],
        arguments: "[list|connect|disconnect]",
        label: "Inspect available vs connected external integrations & auth state",
        category: "Extensions",
    },
    CommandSpec {
        id: CommandId::Hooks,
        slash: "/hooks",
        aliases: &[],
        arguments: "[list|reload]",
        label: "Inspect active PreToolUse / PostToolUse / UserPromptSubmit hooks",
        category: "Extensions",
    },
    CommandSpec {
        id: CommandId::Skills,
        slash: "/skills",
        aliases: &[],
        arguments: "[list|activate <name>]",
        label: "Discover and activate workspace or plugin skills",
        category: "Extensions",
    },
    CommandSpec {
        id: CommandId::Permissions,
        slash: "/permissions",
        aliases: &["/perms"],
        arguments: "[read-only|ask|allow-edits|full-access]",
        label: "Choose session permission mode (read-only, ask, allow-edits, full-access)",
        category: "Security",
    },
    CommandSpec {
        id: CommandId::Status,
        slash: "/status",
        aliases: &[],
        arguments: "",
        label: "Show session, workspace, provider, MCP, and trust summary",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Cost,
        slash: "/cost",
        aliases: &["/usage"],
        arguments: "",
        label: "Show token consumption and active context breakdown",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Copy,
        slash: "/copy",
        aliases: &[],
        arguments: "",
        label: "Copy the latest assistant response to the system clipboard",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Rename,
        slash: "/rename",
        aliases: &[],
        arguments: "<title>",
        label: "Set a new title for this session",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Tag,
        slash: "/tag",
        aliases: &[],
        arguments: "[label|clear]",
        label: "Set or clear a tag on the current conversation",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Branch,
        slash: "/branch",
        aliases: &["/fork"],
        arguments: "",
        label: "Fork the current conversation history into a new session branch",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Memory,
        slash: "/memory",
        aliases: &[],
        arguments: "[query]",
        label: "Search or inspect archived FTS5 conversation memory",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Doctor,
        slash: "/doctor",
        aliases: &[],
        arguments: "",
        label: "Run local runtime, sandbox, capability, and extension diagnostics",
        category: "Telemetry",
    },
    CommandSpec {
        id: CommandId::Version,
        slash: "/version",
        aliases: &[],
        arguments: "",
        label: "Show Soteria version and build information",
        category: "Help",
    },
    CommandSpec {
        id: CommandId::Tasks,
        slash: "/tasks",
        aliases: &[],
        arguments: "[list|create <title>]",
        label: "Inspect or manage background & DAG session tasks",
        category: "Orchestration",
    },
    CommandSpec {
        id: CommandId::Agents,
        slash: "/agents",
        aliases: &[],
        arguments: "[list|telemetry]",
        label: "List built-in/plugin agents or inspect orchestration telemetry",
        category: "Orchestration",
    },
    CommandSpec {
        id: CommandId::ComputerUse,
        slash: "/computer-use",
        aliases: &["/agent-s"],
        arguments: "[status|run <instruction>]",
        label: "Inspect computer-use readiness or run Agent-S3 GUI/code task",
        category: "Orchestration",
    },
    CommandSpec {
        id: CommandId::Clear,
        slash: "/clear",
        aliases: &["/reset", "/new"],
        arguments: "",
        label: "Start a fresh conversation",
        category: "Sessions",
    },
    CommandSpec {
        id: CommandId::Exit,
        slash: "/exit",
        aliases: &["/quit"],
        arguments: "",
        label: "Exit Soteria",
        category: "Sessions",
    },
];

pub fn parse_command(
    input: &str,
    capability: ReasoningCapability,
) -> Result<(&'static CommandSpec, &str), String> {
    let (name, args) = input
        .trim()
        .split_once(char::is_whitespace)
        .unwrap_or((input.trim(), ""));
    let spec = COMMANDS
        .iter()
        .find(|cmd| cmd.slash == name || cmd.aliases.contains(&name))
        .ok_or_else(|| "Unknown command. Use /commands to search.".to_string())?;
    if !spec.available(capability) {
        return Err(format!(
            "{} is unavailable for the selected provider and model.",
            spec.slash
        ));
    }
    if spec.arguments.is_empty() && !args.trim().is_empty() {
        return Err(format!("{} takes no arguments", spec.slash));
    }
    Ok((spec, args.trim()))
}

/// Resolve local print-mode commands before any provider turn is submitted.
pub fn print_command(session: &crate::RuntimeSession, input: &str) -> Result<String, String> {
    use std::fmt::Write;
    let (spec, args) = parse_command(input, session.reasoning_capability())?;
    match spec.id {
        CommandId::RequestSize => Ok(session.request_size().to_string()),
        CommandId::Export => {
            let (fmt, path) = crate::export::parse_export_args(args)?;
            if let Some(p) = path {
                let (written, artifact) = crate::export::write_export_file(session, fmt, Some(&p))?;
                Ok(format!(
                    "Exported verbatim {} transcript ({} messages, {} events) to {}",
                    artifact.format.extension(),
                    artifact.message_count,
                    artifact.semantic_event_count,
                    written.display()
                ))
            } else {
                Ok(crate::export::export_session_transcript(session, fmt)?.content)
            }
        }
        CommandId::Context => {
            let report = session.context_usage();
            let mut output = format!(
                "Context usage\n\
Model: {}\n\
Metadata source: {}\n\
Published context window: {}\n\
Effective context window: {} (input budget: {})\n\
Output reservation: {}\n\
Estimated tokens: {}\n",
                session
                    .diagnostics()
                    .model
                    .as_deref()
                    .unwrap_or("unconfigured"),
                report.metadata_source,
                report
                    .published_context_window
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "unknown".into()),
                report.budget.context_window,
                report.budget.input_budget,
                report.budget.output_reservation,
                report.estimated_total_tokens,
            );
            if let Some(cap) = report.user_context_cap {
                writeln!(output, "User context cap: {cap} tokens").unwrap();
            }
            if let Some(measured) = report.provider_measured_input_tokens {
                writeln!(
                    output,
                    "Provider measured usage: {measured} in / {} out tokens",
                    report.provider_measured_output_tokens.unwrap_or(0)
                )
                .unwrap();
            }
            for c in &report.conflicts {
                writeln!(output, "Conflict: {c}").unwrap();
            }
            for row in report
                .categories
                .iter()
                .filter(|c| c.tokens > 0 && !c.is_deferred)
            {
                writeln!(output, "{}: {} tokens", row.name, row.tokens).unwrap();
            }
            Ok(output)
        }
        CommandId::Status => Ok(session.status_report()),
        CommandId::Cost => Ok(session.cost_report()),
        CommandId::Doctor => Ok(session.doctor_report()),
        CommandId::Version => Ok(format!(
            "soteria {} ({}-{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
        CommandId::Rename => session.rename_current_session(args),
        CommandId::Tag => session.tag_current_session(args),
        CommandId::Memory => Ok(session.memory_report(args)),
        CommandId::Permissions => {
            if args.is_empty() {
                Ok(format!(
                    "Trust mode: {:?}\nPermission mode: {:?}\nWorkspace: {}",
                    session.trust_mode(),
                    session.permission_mode(),
                    session.cwd.display()
                ))
            } else {
                Err("/permissions changes require interactive confirmation in the TUI.".into())
            }
        }
        CommandId::Mcp if args.is_empty() || args == "list" => {
            let entries = session.mcp().list();
            if entries.is_empty() {
                Ok("No MCP servers configured. Add one in ~/.config/soteria/mcp.json, .mcp.json, or /mcp add <name> <url-or-cmd>.".into())
            } else {
                Ok(entries
                    .into_iter()
                    .map(|e| {
                        format!(
                            "- {} [{:?}] ({}) · {} · {} tool(s)",
                            e.name,
                            e.status,
                            e.source,
                            e.config.summary_label(),
                            e.tools.len()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        CommandId::Plugin if args.is_empty() || args == "list" => {
            let list = session.plugins().list();
            if list.is_empty() {
                Ok("No plugins installed. Use /plugin install <path-or-git-url>.".into())
            } else {
                Ok(list
                    .into_iter()
                    .map(|p| {
                        format!(
                            "- {} [{}] ({:?}, trusted={}) · {} cmds, {} skills, {} hooks, {} MCP",
                            p.name,
                            if p.enabled { "enabled" } else { "disabled" },
                            p.scope,
                            p.trusted,
                            p.commands.len(),
                            p.skills.len(),
                            p.hooks.len(),
                            p.mcp_servers.len()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        CommandId::Connectors if args.is_empty() || args == "list" => Ok(session
            .connectors()
            .list()
            .into_iter()
            .map(|c| {
                format!(
                    "- {} ({}) [{:?}, auth={:?}] · {} · R:[{}] W:[{}]",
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
            .join("\n")),
        CommandId::Hooks if args.is_empty() || args == "list" => {
            let rules = session.hooks().list();
            if rules.is_empty() {
                Ok("No hooks registered.".into())
            } else {
                Ok(rules
                    .into_iter()
                    .map(|h| {
                        format!(
                            "- {} matcher={} ({}) -> {} ({}s)",
                            h.event.as_str(),
                            h.matcher.as_deref().unwrap_or("*"),
                            h.source,
                            h.command,
                            h.timeout_secs
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        CommandId::Skills if args.is_empty() || args == "list" => {
            let skills = session.discovered_skills();
            if skills.is_empty() {
                Ok("No skills discovered in ~/.config/soteria/skills, .soteria/skills, or active plugins.".into())
            } else {
                Ok(skills
                    .into_iter()
                    .map(|s| format!("- {} (~{} tok): {}", s.name, s.tokens, s.description))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        CommandId::Tasks if args.is_empty() || args == "list" => {
            let tasks = session.tasks().lock().expect("tasks").list();
            if tasks.is_empty() {
                Ok("No session tasks tracked.".into())
            } else {
                Ok(tasks
                    .into_iter()
                    .map(|t| format!("- {} [{:?}] {}", t.id, t.status, t.subject))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        CommandId::Agents => {
            if args.trim() == "telemetry" {
                return Ok(session.orchestration_telemetry_report());
            }
            let agents = session.plugins().list();
            let plugin_agents: Vec<String> = agents
                .into_iter()
                .filter(|p| p.enabled)
                .flat_map(|p| p.agents)
                .map(|a| format!("- {}:{} — {}", a.plugin_name, a.agent_name, a.description))
                .collect();
            if plugin_agents.is_empty() {
                Ok(format!(
                    "Built-in orchestration agents active (depth-guarded subagents). No plugin agent markdown definitions loaded.\n\n{}",
                    session.orchestration_telemetry_report()
                ))
            } else {
                Ok(plugin_agents.join("\n"))
            }
        }
        CommandId::ComputerUse if args.is_empty() || args == "status" => {
            Ok(session.computer_use_status_report())
        }
        _ => Err(format!("{} requires an interactive session.", spec.slash)),
    }
}

pub fn completions(input: &str, capability: ReasoningCapability) -> Vec<&'static CommandSpec> {
    let Some(prefix) = input.strip_prefix('/') else {
        return vec![];
    };
    if prefix.contains(char::is_whitespace) {
        return vec![];
    }
    let mut found: Vec<_> = COMMANDS
        .iter()
        .filter(|cmd| cmd.available(capability))
        .filter(|cmd| {
            cmd.slash.starts_with(input) || cmd.aliases.iter().any(|a| a.starts_with(input))
        })
        .collect();
    found.sort_by_key(|cmd| !(cmd.slash == input || cmd.aliases.contains(&input)));
    found
}

pub fn filter_palette_commands(
    query: &str,
    capability: ReasoningCapability,
) -> Vec<&'static CommandSpec> {
    let q = query.trim().trim_start_matches('/').to_ascii_lowercase();
    COMMANDS
        .iter()
        .filter(|cmd| cmd.available(capability))
        .filter(|cmd| {
            cmd.id != CommandId::Commands
                && (cmd.slash.contains(&q)
                    || cmd.aliases.iter().any(|alias| alias.contains(&q))
                    || cmd.label.to_ascii_lowercase().contains(&q)
                    || cmd.category.to_ascii_lowercase().contains(&q))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_unique_and_round_trips() {
        let mut names = std::collections::HashSet::new();
        let default = ReasoningCapability::Unavailable;
        for cmd in COMMANDS {
            let cap = match cmd.id {
                CommandId::Thinking => ReasoningCapability::Budget {
                    min: 1,
                    max: 64,
                    disable: true,
                },
                CommandId::Effort => ReasoningCapability::Effort(&["low"]),
                _ => default,
            };
            for name in std::iter::once(cmd.slash).chain(cmd.aliases.iter().copied()) {
                assert!(names.insert(name));
                assert_eq!(parse_command(name, cap).unwrap().0.id, cmd.id);
                assert_eq!(completions(name, cap)[0].id, cmd.id);
            }
        }
        assert!(parse_command("/quit accidental", default).is_err());
        assert!(parse_command("/unregistered", default).is_err());
        assert_eq!(
            parse_command("/commands  a filter ", default).unwrap().1,
            "a filter"
        );
        assert!(completions("/theme paper", default).is_empty());
    }
}
