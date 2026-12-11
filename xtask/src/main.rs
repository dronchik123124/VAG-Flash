use clap::{Parser, Subcommand};

mod catalog;
mod lint_ui;
mod logos;
mod notes;
mod poi;
mod writer;

#[derive(Parser)]
#[command(name = "xtask", about = "Repository maintenance tasks for VAG Flash")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate, build and sign the catalog.
    Catalog {
        #[command(subcommand)]
        command: catalog::Command,
    },
    /// Check UI sources and messages against the product rules.
    LintUi(lint_ui::Args),
    /// Check and package the station logo image pack.
    Logos {
        #[command(subcommand)]
        command: logos::Command,
    },
    /// Draft catalog notes from community pages with the AI model.
    Notes {
        #[command(subcommand)]
        command: notes::Command,
    },
    /// Build the monthly POI packages.
    Poi {
        #[command(subcommand)]
        command: poi::Command,
    },
    /// Build vagflash-writer.exe as a Tauri sidecar for a Windows bundle.
    Writer(writer::Args),
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Catalog { command } => catalog::run(command),
        Command::LintUi(args) => lint_ui::run(args),
        Command::Logos { command } => logos::run(command, &repo_root()),
        Command::Notes { command } => notes::run(command, &repo_root()),
        Command::Poi { command } => poi::run(command, &repo_root()),
        Command::Writer(args) => writer::run(args, &repo_root()),
    }
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
