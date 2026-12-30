<div align="center">

# llamacpp-manager

**The swiss-army knife CLI for llama.cpp — with a live TUI dashboard.**

A single self-contained Rust binary that installs `llama.cpp` builds,
manages your presets, runs the `launchd` (macOS) or `systemd --user`
(Linux) service, and shows you what's happening at a glance.

No Python runtime, no extra daemons, no juggling of shell scripts.

---

[![CI](https://github.com/iamhsouna/llamacpp-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/iamhsouna/llamacpp-manager/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/iamhsouna/llamacpp-manager)](https://github.com/iamhsouna/llamacpp-manager/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux-lightgrey)](#install)

</div>

---

## Why?

Running `llama-server` by hand means remembering where the binary lives,
which preset to use, what port it's on, and how to keep it running
across reboots. `llamacpp-manager` takes all of that off your plate:

- One command installs the latest `llama.cpp` release and starts the
  service.
- One command switches to a different build (handy when you need to
  test a regression or downgrade).
- One command opens the right file in your `$EDITOR` and the right
  log file in your pager.
- One command tells you *right now* whether the server is running,
  which model is loaded, and how much RAM it's eating.

If you prefer a keyboard-driven dashboard over a stream of `llamacpp-manager
status` invocations, `llamacpp-manager tui` is built in.

## At a glance

```
$ llamacpp-manager builds
────────────────────────────────────────────────
  llama.cpp Releases
────────────────────────────────────────────────
  Fetching release list from GitHub…

  Available releases (newest first):

   1  b9484  llama.cpp b9484                [installed]
 ▶ 2  b9483  llama.cpp b9483
   3  b9481  llama.cpp b9481                [installed]
```

```
$ llamacpp-manager tui
┌──────────────────────────────────────────────────────────────┐
│ llamacpp-manager │ build: b9484 │ ● running │ 0.0.0.0:8080   │
├──────────┬───────────────────────────────────────────────────┤
│ ▸ Builds │  ▶ b9484  (12.4 M)                                │
│   Presets│    b9483  (12.4 M)                                │
│   Server │    b9481  (12.4 M)                                │
│   Logs   │                                                   │
├──────────┴───────────────────────────────────────────────────┤
│ [Enter] switch · [d] remove · [r] refresh · [?] help · [q]   │
└──────────────────────────────────────────────────────────────┘
```

## Features

### Build management

- Install any upstream `llama.cpp` release with one command
- Switch between installed builds; multiple builds coexist under
  `builds/`
- `build clean --keep N` trims old builds while preserving the
  active one
- Extracts zip/tar.gz archives, flattens the layout, sets
  executable permissions, and verifies `llama-server` is present

### Service lifecycle

- Generates the `launchd` plist (macOS) or `systemd --user` unit
  (Linux) on first run — no manual service file editing
- Auto-restarts the service when you switch builds
- `start` / `stop` / `restart` / `reload` map directly to the
  underlying service manager
- PID, RSS, CPU, and `/health` polled on every status snapshot

### Presets

- Full CRUD over `presets.ini` with an interactive wizard (no TUI
  dep, just `dialoguer`)
- Marks presets whose model file is missing on disk
- Auto-seeds an example preset on first run
- One-line per preset summary: name, model path, size, status

### Interactive TUI dashboard *(gated by `--features tui`)*

- 4 panels — Builds, Presets, Server, Logs — with `Tab` /
  `Shift+Tab` to switch
- Background-thread actions: `Enter` to switch build, `d` to remove,
  `s/x/t/l` for service control, `e` to edit presets in `$EDITOR`
- Live `/health` and `/v1/models` polling, with a `⋯ working`
  indicator while an action runs
- Log pane with follow mode, scroll, and `Home`/`End` jumps
- Confirmation modal for destructive actions, help overlay for
  keybindings
- Auto-refresh every 2 s; manual refresh on `r`

### Cross-platform

- macOS arm64 (Apple Silicon) and x86_64 (Intel)
- Linux x86_64 and aarch64
- Native-arch CI on every push; pre-built tarballs attached to
  every GitHub release

### Developer-friendly

- Zero runtime Python — pure-Rust TLS and archive handling
  (`rustls`, `miniz_oxide`, `tar`, `zip`; no OpenSSL dependency)
- Shell completions for bash, zsh, fish, PowerShell, and Elvish
- `--home` / `LLAMA_HOME` to override the data directory
- Auto-detects the legacy `~/custom-llama` install from the
  original `llama.sh` script — no manual migration needed

## Install

### Pre-built binary (recommended)

Grab the latest release for your platform from
[GitHub Releases](https://github.com/iamhsouna/llamacpp-manager/releases).
Each archive contains a single `llamacpp-manager` binary plus
`README.md` and `LICENSE`.

```sh
# macOS arm64 (Apple Silicon)
curl -L -o /tmp/lcm.txz \
  https://github.com/iamhsouna/llamacpp-manager/releases/latest/download/llamacpp-manager-macos-arm64.tar.xz
tar -xJf /tmp/lcm.txz -C /tmp
sudo mv /tmp/llamacpp-manager /usr/local/bin/

# macOS x64 (Intel) — same, swap the URL to ...macos-x64.tar.xz
# Linux x64                — same, swap the URL to ...linux-x64.tar.xz
# Linux arm64              — same, swap the URL to ...linux-arm64.tar.xz
```

> All prebuilt binaries include the TUI dashboard.

### From source

Requires Rust 1.75+.

```sh
git clone https://github.com/iamhsouna/llamacpp-manager.git
cd llamacpp-manager

# Minimal build (no TUI):
cargo install --path .

# With the interactive TUI dashboard:
cargo install --path . --features tui
```

## Quickstart

```sh
# First run: auto-creates config, plist/unit, and presets.ini
llamacpp-manager doctor

# Install the latest llama.cpp build and switch to it
llamacpp-manager update

# Or pick a specific release interactively
llamacpp-manager builds

# Check what's running
llamacpp-manager status

# Tail logs
llamacpp-manager logs

# Manage presets
llamacpp-manager preset list
llamacpp-manager preset add      # interactive wizard
llamacpp-manager preset edit Qwen3.6-35B-Unsloth
llamacpp-manager preset remove old-model

# Manage builds
llamacpp-manager build list
llamacpp-manager build use b9481
llamacpp-manager build remove b9432
llamacpp-manager build clean --keep 3

# Service lifecycle
llamacpp-manager start
llamacpp-manager stop
llamacpp-manager restart

# Launch the TUI dashboard
llamacpp-manager tui
```

## TUI keybindings

| Key                       | Action                                       |
|---------------------------|----------------------------------------------|
| `Tab` / `Shift+Tab`       | Switch panel                                 |
| `↑` / `↓` or `j` / `k`    | Move selection (in list panels)              |
| `r`                       | Refresh data                                 |
| `?`                       | Toggle the help overlay                      |
| `q` / `Esc` / `Ctrl-C`    | Quit                                         |
| **Builds**                |                                              |
| `Enter`                   | Switch the service to the selected build     |
| `d`                       | Remove the selected build (asks first)       |
| **Presets**               |                                              |
| `e`                       | Open `presets.ini` in `$EDITOR`              |
| **Server**                |                                              |
| `s`                       | Start the service                            |
| `x`                       | Stop the service                             |
| `t`                       | Restart the service                          |
| `l`                       | Reload the unit file and restart             |
| **Logs**                  |                                              |
| `f`                       | Toggle follow mode                           |
| `PgUp` / `PgDn`           | Scroll 10 lines                              |
| `Home` / `End`            | Jump to top / bottom                         |

Actions run on a background thread; the UI shows a `⋯ working`
indicator and the result (success or error) as a flash message in
the footer for ~4 seconds.

## Configuration

All paths are derived from a single root. Resolution order:

1. `$LLAMA_HOME` if set
2. `~/custom-llama` if it exists and looks like a legacy install
3. XDG-style path:
   - **macOS** — `~/Library/Application Support/llamacpp-manager/`
   - **Linux** — `${XDG_DATA_HOME:-~/.local/share}/llamacpp-manager/`

Layout under that root:

```
<home>/
├── builds/                  (or just llama-<tag>/ dirs on legacy)
│   ├── llama-b9481/
│   │   └── llama-server
│   └── llama-b9484/
├── state/active.json
├── logs/
├── presets/presets.ini
└── config.toml
```

Service stdout/stderr logs are written to `~/Library/Logs/llamacpp.{log,err}`
on macOS and `${XDG_DATA_HOME:-~/.local/share}/llama/logs/llamacpp.{log,err}`
on Linux (inspect exact paths with `llamacpp-manager config show`).

Inspect or edit with:

```sh
llamacpp-manager config show
llamacpp-manager config set port 9090
llamacpp-manager config edit       # opens $EDITOR
```

`config.toml` keys: `home`, `host`, `port`, `presets_file`,
`models_dir`, `auto_restart`, `keep_builds`.

## Service backend

| Platform | Backend        | Unit file                                           |
|----------|----------------|-----------------------------------------------------|
| macOS    | `launchd`      | `~/Library/LaunchAgents/com.llamacpp.server.plist`  |
| Linux    | `systemd --user` | `~/.config/systemd/user/llamacpp.service`        |

`llamacpp-manager` writes the unit file automatically on every build
switch so the active binary, presets path, host, and port are always
in sync. Run `llamacpp-manager doctor` to verify the service is
healthy.

> The service label (`com.llamacpp.server`) and unit name
> (`llamacpp.service`) intentionally match the upstream `llama.cpp`
> project conventions so they don't collide with anything else; only
> the manager binary and its data directory are renamed.

## Migration from `llama.sh`

If you've been using the original bash script in `~/models/llama.sh`:

- `~/custom-llama` is auto-detected and used as the build root
- `~/models/presets.ini` (or `./presets.ini` next to the script) is
  auto-detected
- The active build recorded in `.llama-state` is imported on first
  run

You can keep using the bash script alongside the Rust one — they
don't conflict.

## Architecture

One binary, layered like this:

```
┌─────────────────────────────────────────────────────────────┐
│  clap CLI  (src/cli.rs)                                     │
├─────────────────────────────────────────────────────────────┤
│  commands.rs    cmd_* (CLI)  ⇄  perform_* (shared core)     │
├──────────┬──────────────────────────────────────────────────┤
│  tui.rs  │  ratatui + crossterm, background-thread actions  │
├──────────┴──────────────────────────────────────────────────┤
│  data layer                                                  │
│  ├─ build        BuildManager     (install/list/remove)     │
│  ├─ github       Client           (releases + asset pick)   │
│  ├─ presets      PresetsFile      (ini parse + CRUD)        │
│  ├─ server       ServerClient     (HTTP /health /v1/models) │
│  ├─ service      ServiceManager   (launchd / systemd --user)│
│  └─ state        State            (active build on disk)    │
└─────────────────────────────────────────────────────────────┘
```

The TUI calls the same `perform_*` functions as the CLI commands,
so any action you trigger from a panel is exactly equivalent to
running the matching `llamacpp-manager <command>` in your shell.

## Development

```sh
# Run all tests (unit + integration)
cargo test

# Run tests with the TUI feature on
cargo test --features tui

# Lint strictly
cargo clippy --all-targets -- -D warnings
cargo clippy --features tui --all-targets -- -D warnings

# Build a release binary
cargo build --release                  # minimal
cargo build --release --features tui   # with TUI

# Format
cargo fmt --all
```

## Troubleshooting

**`llamacpp-manager tui` says "unrecognized subcommand 'tui'".**
You're running a pre-`v0.2.0` binary. Update: `cargo install --path
. --features tui`, or grab a newer prebuilt release from
[GitHub Releases](https://github.com/iamhsouna/llamacpp-manager/releases).

**The TUI exits immediately with "Device not configured" or "io error".**
It needs a real TTY. Run it from a real terminal, not over a pipe or
from a daemon. SSH sessions are fine; `nohup` is not.

**The terminal looks broken after the TUI crashes.**
Run `reset` (or `stty sane` on most systems) to restore your
terminal. The TUI restores raw mode and exits the alternate screen
on normal exit and errors, though an unhandled panic or `kill -9`
can skip cleanup.

**`doctor` says the service is loaded but nothing's responding on
the port.**
The service is registered with launchd/systemd but the underlying
process isn't up yet. Tail the log with `llamacpp-manager logs` and
wait a few seconds — the server is still loading the model.

**`update` complains "no recent ...-compatible release has assets
uploaded yet".**
Upstream just published a new tag but the binaries aren't attached
yet. Wait a few minutes and try again. From v0.1.2, the command
falls back to the newest release that *does* have assets.

## License

[MIT](LICENSE) — see the file for full text.
