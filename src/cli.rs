//! Top-level CLI definitions and command dispatch.

use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser)]
#[command(
    name = "llamacpp-manager",
    version,
    about = "Swiss-army knife CLI for llama.cpp",
    long_about = "Manage llama.cpp builds, presets, and the running server. \
                  Auto-creates and edits the launchd plist (macOS) or \
                  systemd --user unit (Linux), plus presets.ini.",
    propagate_version = true
)]
pub struct Cli {
    /// Increase verbosity (-v, -vv).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Suppress non-essential output.
    #[arg(short, long, global = true)]
    pub quiet: bool,

    /// Override the home directory (default: $LLAMA_HOME or platform default).
    #[arg(long, global = true, env = "LLAMA_HOME")]
    pub home: Option<String>,

    /// Skip confirmation prompts (assume yes).
    #[arg(short = 'y', long, global = true)]
    pub yes: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Start the service.
    Start,
    /// Stop the service.
    Stop,
    /// Restart the service.
    Restart,
    /// Reload the unit and restart the service.
    Reload,
    /// Show status, memory, loaded models.
    Status,
    /// Tail stdout+stderr logs.
    Logs(LogsArgs),
    /// Fetch and install the latest build, switch, and restart.
    Update,
    /// Browse and pick a release to install.
    Builds(BuildsArgs),
    /// Manage installed builds.
    #[command(subcommand)]
    Build(BuildCmd),
    /// Manage presets.ini.
    #[command(subcommand)]
    Preset(PresetCmd),
    /// Show or edit configuration.
    #[command(subcommand)]
    Config(ConfigCmd),
    /// Verify the installation is healthy.
    Doctor,
    /// Launch the interactive TUI dashboard.
    #[cfg(feature = "tui")]
    Tui,
    /// Generate shell completions.
    Completions(CompletionsCmd),
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// Follow the log (default).
    #[arg(short, long, default_value_t = true)]
    pub follow: bool,
    /// Number of lines to show first.
    #[arg(short = 'n', long, default_value_t = 50)]
    pub lines: usize,
}

#[derive(Debug, Args, Default)]
pub struct BuildsArgs {
    /// Number of releases to fetch.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Skip the interactive picker and pick the first non-installed release.
    #[arg(long)]
    pub latest: bool,
}

#[derive(Debug, Subcommand)]
pub enum BuildCmd {
    /// List installed builds (newest first).
    List,
    /// Switch the active build to <tag>.
    Use {
        /// Build tag (e.g. b9484).
        tag: String,
    },
    /// Remove an installed build. If no tag is given, opens a picker.
    Remove {
        /// Build tag (e.g. b9484). Omit to pick from a list.
        tag: Option<String>,
        /// Allow removing the active build (auto-switches to the newest
        /// remaining build first and restarts the service).
        #[arg(long)]
        force: bool,
    },
    /// Remove old builds, keeping the N most recent (and the active one).
    Clean {
        /// Number of recent builds to keep. Defaults to `keep_builds` in
        /// config.toml.
        #[arg(long)]
        keep: Option<usize>,
    },
    /// Path to a build's llama-server binary.
    Path {
        /// Build tag (defaults to active).
        tag: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum PresetCmd {
    /// List all presets with model status and size.
    List,
    /// Show a single preset in detail.
    Show { name: String },
    /// Add a new preset with the interactive wizard.
    Add,
    /// Edit an existing preset (interactive wizard).
    Edit {
        /// Preset name; opens picker if omitted.
        name: Option<String>,
    },
    /// Remove a preset.
    Remove { name: String },
    /// Print the path to presets.ini.
    Path,
    /// Reveal the presets file in Finder (macOS) / xdg-open.
    Reveal,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print the resolved config.
    Show,
    /// Print the path to config.toml.
    Path,
    /// Open config.toml in $EDITOR.
    Edit,
    /// Set a single config value.
    Set { key: String, value: String },
    /// Get a single config value.
    Get { key: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
    Elvish,
}

#[derive(Debug, Args)]
pub struct CompletionsCmd {
    pub shell: Shell,
}
