//! `cargo xtask`: the repository's single command surface (AGENTS.md). The gates, the agent guard, and the generator
//! come from rust-base by version (ADR-0025).

mod modules;
mod msix;

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "cargo xtask",
    about = "The repository's single command surface: gates, guard, and tools."
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    #[command(flatten)]
    Gates(gates::Command),
    /// Download the pinned `PawnIO` modules, check their hashes, and copy them next to the debug and release builds.
    Modules,
    /// Pack the release build and its modules into the Microsoft Store package, or register it to try it here.
    Msix {
        /// The executable to pack; the release build when left out. Its `modules` folder goes with it.
        #[arg(long)]
        exe: Option<PathBuf>,
        /// Register the staged package with Windows (Developer Mode) instead of packing it.
        #[arg(long)]
        register: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // xtask lives one level below the repository root; this holds wherever the command is run from.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut out = io::stdout().lock();
    let result = match cli.command {
        Cmd::Gates(command) => return command.run(env!("CARGO_MANIFEST_DIR")),
        Cmd::Modules => modules::run(&root, &mut out),
        Cmd::Msix { exe, register } => msix::run(&root, exe.as_deref(), register, &mut out),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            writeln!(io::stderr(), "xtask: {e:#}").ok();
            ExitCode::FAILURE
        }
    }
}
