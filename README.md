# `llamacpp-manager` — the llama.cpp swiss-army knife CLI

A production-ready Rust CLI for managing **llama.cpp** on macOS and Linux: install
builds, edit `presets.ini`, manage the launchd plist (macOS) or systemd --user
unit (Linux), and tail server logs. One binary, no Python dependency at runtime.

```
$ llamacpp-manager builds
…
▶  6  b9483  b9483 [installed]
…
```

## Features

- **Builds** — install any release, switch with one command, clean old ones
- **Auto service management** — generates the launchd plist or systemd --user
  unit on first run; restarts automatically when you switch builds
- **Presets** — view, add, edit, remove `presets.ini` entries; file is auto-seeded
  on first run; interactive wizard (no TUI library to drag in)
- **Status & logs** — health, PID, memory, CPU, loaded models, log tail
- **Doctor** — quick sanity check of the install
- **Auto-detect** legacy `~/custom-llama` and `presets.ini` next to the old
  bash script; imports the active build on first run
- **XDG-aware paths** under `$HOME`; override with `LLAMA_HOME`
- **Shell completions** for bash, zsh, fish, powershell, elvish
- **Interactive TUI dashboard** *(optional, `--features tui`)* — live view of
  builds, presets, server status, and a log tail, with keyboard navigation
- **Zero runtime Python** — everything is native Rust

## Install

### Pre-built binary

Grab the latest release for your platform from
[GitHub Releases](https://github.com/iamhsouna/llamacpp-manager/releases).
Each archive contains a single `llamacpp-manager` binary, `README.md`, and
`LICENSE`.

```sh
# macOS arm64 (Apple Silicon)
curl -L -o /tmp/lcm.txz \
  https://github.com/iamhsouna/llamacpp-manager/releases/latest/download/llamacpp-manager-macos-arm64.tar.xz
tar -xJf /tmp/lcm.txz -C /tmp
sudo mv /tmp/llamacpp-manager /usr/local/bin/

# macOS x64 (Intel)
# ...same as above, swap the URL to llamacpp-manager-macos-x64.tar.xz

# Linux x64
# ...swap URL to llamacpp-manager-linux-x64.tar.xz

# Linux arm64
# ...swap URL to llamacpp-manager-linux-arm64.tar.xz
```

### From source

```sh
git clone https://github.com/iamhsouna/llamacpp-manager.git
cd llamacpp-manager

# Minimal build (no TUI):
cargo install --path .

# With the interactive TUI dashboard (`llamacpp-manager tui`):
cargo install --path . --features tui
```

Requires Rust 1.75+.

## Quickstart

```sh
# First run: auto-creates config, plist, presets.ini
llamacpp-manager doctor

# Install the latest build and switch to it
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

# Interactive TUI dashboard (requires the `tui` feature)
llamacpp-manager tui
```

## Configuration

All paths are derived from a single root. The default resolution order is:

1. `$LLAMA_HOME` if set
2. `~/custom-llama` if it exists and looks like a legacy install
3. XDG-style path:
   - macOS: `~/Library/Application Support/llamacpp-manager/`
   - Linux: `${XDG_DATA_HOME:-~/.local/share}/llamacpp-manager/`

Layout under that root:

```
<home>/
├── builds/                  (or just llama-<tag>/ dirs on legacy)
│   ├── llama-b9481/
│   │   └── llama-server
│   └── llama-b9484/
├── state/active.json
├── logs/llamacpp.log
├── presets/presets.ini
└── config.toml
```

Inspect or edit with:

```sh
llamacpp-manager config show
llamacpp-manager config set port 9090
llamacpp-manager config edit       # opens $EDITOR
```

## Service backend

| Platform | Backend       | Unit file                                           |
|----------|---------------|-----------------------------------------------------|
| macOS    | launchd       | `~/Library/LaunchAgents/com.llamacpp.server.plist`  |
| Linux    | systemd --user| `~/.config/systemd/user/llamacpp.service`           |

`llamacpp-manager` writes the unit file automatically on every build switch so
the active binary, presets path, host, and port are always in sync. Run
`llamacpp-manager doctor` to verify the service is healthy.

> The service label (`com.llamacpp.server`) and unit name (`llamacpp.service`)
> intentionally match the upstream llama.cpp project conventions so they don't
> collide with anything else; only the manager binary and its data directory
> are renamed.

## Migration from `llama.sh`

If you've been using the original bash script in `~/models/llama.sh`:

- `~/custom-llama` is auto-detected and used as the build root
- `~/models/presets.ini` (or `./presets.ini` next to the script) is auto-detected
- The active build recorded in `.llama-state` is imported on first run

You can keep using the bash script alongside the Rust one — they don't conflict.

## Development

```sh
# Run tests (unit + integration)
cargo test

# Lint strictly
cargo clippy --all-targets -- -D warnings

# Build release binary
cargo build --release
```

## License

MIT — see [LICENSE](LICENSE).
