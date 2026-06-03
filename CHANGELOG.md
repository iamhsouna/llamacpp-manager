# Changelog

All notable changes to `llamacpp-manager` are documented here. Versions
follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0] — 2026-06-03

### Added

- **Interactive TUI dashboard** — new optional `tui` feature, gated by a
  Cargo feature so the default binary stays slim. Build with
  `cargo install --path . --features tui` and run
  `llamacpp-manager tui` to get a live, keyboard-driven view of
  installed builds, configured presets, server status (PID, health,
  loaded models), and a tailing log pane, with full action parity
  with the CLI.
  - **Builds** — `Enter` to switch the active build, `d` to remove
    one (asks first via a confirmation modal).
  - **Presets** — `e` to open `presets.ini` in `$EDITOR` (TUI
    suspends, then resumes).
  - **Server** — `s` start, `x` stop, `t` restart, `l` reload. All
    actions run on a background thread; the UI shows a `⋯ working`
    indicator and flashes the result.
  - **Logs** — `f` toggles follow mode, `↑`/`↓`/`PgUp`/`PgDn` scroll,
    `Home`/`End` jump to top/bottom.
  - **Global** — `Tab`/`Shift+Tab` switch panels, `r` refresh, `?`
    help overlay, `q`/`Esc`/`Ctrl-C` quit.
  - Data refreshes automatically every 2 s. Powered by `ratatui
    0.29` + `crossterm 0.28`.
  - All long-running actions run on a background thread and post
    their result back via `mpsc`. Errors are surfaced as flash
    messages and never crash the TUI.

### Changed

- **`commands.rs` refactored** to expose non-printing `perform_*`
  helpers (`perform_start`, `perform_stop`, `perform_restart`,
  `perform_reload`, `perform_switch_build`, `perform_remove_build`,
  `perform_open_presets`). The existing `cmd_*` functions are now
  thin wrappers that print success/failure using the same UX as
  before. This is what makes the TUI's action system possible
  without duplicating logic. No CLI-visible behavior change.

## [0.1.2] — 2026-06-03

### Fixed

- **`llamacpp-manager update` now falls back** to the most recent
  release whose assets are actually uploaded, instead of erroring out
  on a freshly-published tag whose binaries are still being prepared
  upstream. The output clearly calls out the fallback, e.g.:

  ```
  Latest release: b9490
  ⚠  b9491 is the newest tag but has no macos-arm64 assets yet
     — using b9490 instead.
  ```

- **`llamacpp-manager builds --latest` now skips** releases with no
  matching asset, instead of silently picking one and failing later
  in the install path.

### Tests

- Three new unit tests in `github::latest_with_asset` cover the
  empty-head-release case, the all-empty case, and the happy path.

## [0.1.1] — 2026-06-03

### Changed

- **Renamed the binary** from `llama` to `llamacpp-manager` to avoid
  collision with upstream llama.cpp and other projects that ship a
  `llama` CLI. The release tarball names and the crate name also
  follow the new name (`llamacpp-manager-macos-arm64.tar.xz`, etc.).
- **XDG data directory** moved to
  `~/Library/Application Support/llamacpp-manager` (macOS) and
  `${XDG_DATA_HOME:-~/.local/share}/llamacpp-manager` (Linux). The
  legacy `~/custom-llama` detection still works.
- **User-facing help text** updated to reference the new binary name
  (e.g. `Run llamacpp-manager build use <other>` instead of
  `Run llama build use <other>`).
- **Service label and unit name** (`com.llamacpp.server`,
  `llamacpp.service`) intentionally kept — they are unambiguous
  upstream conventions and do not collide with the renamed binary.

### Notes

- Existing `presets.ini` files and the active build are picked up
  automatically by the legacy-detection path; no manual migration
  is required when upgrading from 0.1.0.
- `0.1.0` was the first public release and is preserved on the
  Releases page for reference, but `0.1.1` is the recommended
  install target.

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
