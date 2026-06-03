# Changelog

All notable changes to `llama` are documented here. Versions follow
[Semantic Versioning](https://semver.org/).

## [0.1.0] — 2026-06-03

First public release. A production-ready Rust port of the original
`llama.sh` bash script, packaged as a single self-contained binary for
macOS (arm64, x64) and Linux (arm64, x64).

### Added

- **Build management** — `llama update` / `llama builds` to install any
  llama.cpp release; `llama build list`, `llama build use <tag>`,
  `llama build path`, `llama build clean`, `llama build remove`.
- **Auto service management** — generates the launchd plist (macOS) or
  systemd `--user` unit (Linux) on first run; restarts the service
  automatically when you switch builds.
- **Presets** — `llama preset list|add|edit|remove|show` over
  `presets.ini`; the file is auto-seeded on first run; an interactive
  wizard for adding and editing entries.
- **Direct GitHub release download** — picks the right
  `llama-<ver>-bin-<os>-<arch>.<ext>` asset based on the host platform.
- **XDG-style paths** with auto-detect of the legacy `~/custom-llama`
  layout, plus a one-shot import of the legacy `.llama-state` file on
  first load.
- **Server client** — `llama ps` polls `/health` and `/models`; friendly
  output when the server is down.
- **Bash / zsh / fish / PowerShell completion** via the
  `clap_complete`-generated `completions/` tree.
- **Polished UX** — colored output, progress bars, confirm prompts,
  natural tag sorting, and total disk usage in `llama build list`.
- **CI** — fmt / clippy / test on Ubuntu and macOS on every push;
  release binaries for all four targets (macOS arm64/x64,
  Linux x64/arm64) are built on native-arch runners and attached
  to the GitHub release on tag push.

### Notes

- The CI workflow builds each target on a native-arch runner
  (`macos-latest`, `macos-15-intel`, `ubuntu-latest`, `ubuntu-24.04-arm`),
  so no cross-compilation is needed; the dependency tree is intentionally
  C-free (rustls, miniz_oxide, etc.).
- This is a 0.x release — the public CLI may still evolve before 1.0,
  but the config-file format, state-file format, and asset-selection
  logic are stable.
