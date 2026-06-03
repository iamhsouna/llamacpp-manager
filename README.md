# `llama` — the llama.cpp swiss-army knife CLI

A production-ready Rust CLI for managing **llama.cpp** on macOS and Linux: install
builds, edit `presets.ini`, manage the launchd plist (macOS) or systemd --user
unit (Linux), and tail server logs. One binary, no Python dependency at runtime.

```
$ llama builds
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
- **Zero runtime Python** — everything is native Rust

## Install

### Homebrew (macOS, coming soon)

```sh
brew install anomalyco/tap/llama
```

### Pre-built binary

Grab the latest release for your platform from
[GitHub Releases](https://github.com/ggml-org/llama.cpp/releases). The archive
contains a single `llama` binary and a `LICENSE` file.

```sh
tar -xJf llama-macos-arm64.tar.xz
sudo mv llama /usr/local/bin/
```

### From source

```sh
git clone https://github.com/ggml-org/llama.cpp.git
cd llama.cpp/clients/llama  # or wherever you put this
cargo install --path .
```

Requires Rust 1.75+.

## Quickstart

```sh
# First run: auto-creates config, plist, presets.ini
llama doctor

# Install the latest build and switch to it
llama update

# Or pick a specific release interactively
llama builds

# Check what's running
llama status

# Tail logs
llama logs

# Manage presets
llama preset list
llama preset add      # interactive wizard
llama preset edit Qwen3.6-35B-Unsloth
llama preset remove old-model

# Manage builds
llama build list
llama build use b9481
llama build remove b9432
llama build clean --keep 3

# Service lifecycle
llama start
llama stop
llama restart
```

## Configuration

All paths are derived from a single root. The default resolution order is:

1. `$LLAMA_HOME` if set
2. `~/custom-llama` if it exists and looks like a legacy install
3. XDG-style path:
   - macOS: `~/Library/Application Support/llama/`
   - Linux: `${XDG_DATA_HOME:-~/.local/share}/llama/`

Layout under that root:

```
~/llama/                     (or ~/custom-llama on legacy)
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
llama config show
llama config set port 9090
llama config edit       # opens $EDITOR
```

## Service backend

| Platform | Backend       | Unit file                                           |
|----------|---------------|-----------------------------------------------------|
| macOS    | launchd       | `~/Library/LaunchAgents/com.llamacpp.server.plist`  |
| Linux    | systemd --user| `~/.config/systemd/user/llamacpp.service`           |

`llama` writes the unit file automatically on every build switch so the active
binary, presets path, host, and port are always in sync. Run `llama doctor` to
verify the service is healthy.

## Migration from `llama.sh`

If you've been using the original bash script in `/Users/hsouna/models/llama.sh`:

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
