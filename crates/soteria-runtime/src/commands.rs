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
            CommandId::Effort => matches!(capability, ReasoningCapability::Effort(_)),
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
        label: "Show estimated request context load and top contributors",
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
                "Context usage
Model: {}
Estimated tokens: {}
Context window: {}
Output reservation: {}
",
                session
                    .diagnostics()
                    .model
                    .as_deref()
                    .unwrap_or("unconfigured"),
                report.estimated_total_tokens,
                report.budget.context_window,
                report.budget.output_reservation
            );
            if let Some(measured) = report.provider_measured_input_tokens {
                writeln!(output, "Last measured input: {measured} tokens").unwrap();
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
