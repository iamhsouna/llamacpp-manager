//! `llamacpp-manager` CLI entry point.

// Public methods on a CLI binary are part of the API surface; silence the
// "never used" warnings for items that are wired through traits or kept for
// future use.
#![allow(dead_code)]

mod build;
mod cli;
mod commands;
mod config;
mod download;
mod editor;
mod error;
mod github;
mod output;
mod presets;
mod server;
mod service;
mod state;
#[cfg(feature = "tui")]
mod tui;

use clap::Parser;

use crate::cli::{BuildCmd, Cli, Command, CompletionsCmd, ConfigCmd, PresetCmd};
use crate::commands as cmd;
use crate::error::Result;

fn main() {
    let cli = Cli::parse();
    if let Err(e) = real_main(&cli) {
        eprintln!("\n  \x1b[1;31m✖\x1b[0m  {e}");
        if cli.verbose > 0 {
            eprintln!("\n{:#?}", e);
        }
        std::process::exit(1);
    }
}

fn real_main(cli: &Cli) -> Result<()> {
    if let Some(home) = &cli.home {
        std::env::set_var("LLAMA_HOME", home);
    }

    if !cli.quiet {
        // Optional banner for human-facing commands; suppress for "list" commands.
        let show_banner = matches!(
            cli.command,
            Command::Status | Command::Update | Command::Builds(_) | Command::Doctor
        );
        if show_banner {
            for line in crate::output::banner() {
                println!("{line}");
            }
        }
    }

    match &cli.command {
        Command::Start => cmd::cmd_start(),
        Command::Stop => cmd::cmd_stop(),
        Command::Restart => cmd::cmd_restart(),
        Command::Reload => cmd::cmd_reload(),
        Command::Status => cmd::cmd_status(),
        Command::Logs(a) => cmd::cmd_logs(a),
        Command::Update => cmd::cmd_update(),
        Command::Builds(a) => cmd::cmd_builds(a),
        Command::Build(b) => match b {
            BuildCmd::List => cmd::cmd_build_list(),
            BuildCmd::Use { tag } => cmd::cmd_build_use(tag),
            BuildCmd::Remove { tag, force } => {
                cmd::cmd_build_remove(tag.as_deref(), *force, cli.yes)
            }
            BuildCmd::Clean { keep } => cmd::cmd_build_clean(*keep, cli.yes),
            BuildCmd::Path { tag } => cmd::cmd_build_path(tag.as_deref()),
        },
        Command::Preset(p) => match p {
            PresetCmd::List => cmd::cmd_preset_list(),
            PresetCmd::Show { name } => cmd::cmd_preset_show(name),
            PresetCmd::Add => cmd::cmd_preset_add(),
            PresetCmd::Edit { name } => cmd::cmd_preset_edit(name.as_deref()),
            PresetCmd::Remove { name } => cmd::cmd_preset_remove(name, cli.yes),
            PresetCmd::Path => cmd::cmd_preset_path(),
            PresetCmd::Reveal => cmd::cmd_preset_reveal(),
        },
        Command::Config(c) => match c {
            ConfigCmd::Show => cmd::cmd_config_show(),
            ConfigCmd::Path => cmd::cmd_config_path(),
            ConfigCmd::Edit => cmd::cmd_config_edit(),
            ConfigCmd::Set { key, value } => cmd::cmd_config_set(key, value),
            ConfigCmd::Get { key } => cmd::cmd_config_get(key),
        },
        Command::Doctor => cmd::cmd_doctor(),
        #[cfg(feature = "tui")]
        Command::Tui => cmd::cmd_tui(),
        Command::Completions(CompletionsCmd { shell }) => cmd::cmd_completions(*shell),
    }
}
