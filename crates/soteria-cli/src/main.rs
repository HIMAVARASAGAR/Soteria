use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "soteria",
    version,
    about = "Soteria: native Rust agentic coding terminal and deterministic cybersecurity workbench"
)]
struct Cli {
    /// Non-interactive print mode query
    #[arg(short = 'p', long = "print")]
    print: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if let Some(prompt) = cli.print {
        println!(
            "{} v{} (scaffold): received -p query ({} chars)",
            soteria_core::APP_NAME,
            env!("CARGO_PKG_VERSION"),
            prompt.len()
        );
    } else {
        println!(
            "{} v{} — {}",
            soteria_core::APP_NAME,
            env!("CARGO_PKG_VERSION"),
            soteria_core::APP_TAGLINE
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_version_and_print() {
        let parsed = Cli::try_parse_from(["soteria", "-p", "hello"]).expect("parse");
        assert_eq!(parsed.print.as_deref(), Some("hello"));
    }
}
