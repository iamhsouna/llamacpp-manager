//! All user-facing command implementations.

use std::path::{Path, PathBuf};
use std::time::Duration;

use console::style;

use crate::build::BuildManager;
use crate::cli::*;
use crate::config::ConfigFile;
use crate::download::human_bytes;
use crate::editor;
use crate::error::{pretty_path, Error, Result};
use crate::github::{Client, Platform};
use crate::output as out;
use crate::presets::{self, PresetSummary, PresetsFile};
use crate::server::ServerClient;
use crate::service::{ServiceManager, UnitSpec};
use crate::state::State;

// ── helpers ───────────────────────────────────────────────────────────

fn load_cfg() -> Result<ConfigFile> {
    crate::config::load()
}

fn load_cfg_with_overrides(home: Option<&str>) -> Result<ConfigFile> {
    if let Some(h) = home {
        std::env::set_var("LLAMA_HOME", h);
    }
    let mut cfg = load_cfg()?;
    if let Some(h) = home {
        cfg.home = crate::config::expand_tilde(h);
    }
    cfg.ensure_layout()?;
    Ok(cfg)
}

fn svc() -> Box<dyn ServiceManager> {
    crate::service::detect()
}

fn build_unit_args(cfg: &ConfigFile) -> Vec<String> {
    let args = vec![
        "--models-preset".to_string(),
        cfg.presets_path().display().to_string(),
        "--models-max".to_string(),
        "1".to_string(),
        "--host".to_string(),
        cfg.host.clone(),
        "--port".to_string(),
        cfg.port.to_string(),
    ];
    // (future: read extra args from config; kept empty for now)
    args
}

fn install_unit(cfg: &ConfigFile, binary: &PathBuf) -> Result<()> {
    let mgr = svc();
    let (out_log, err_log) = mgr.log_paths();
    // Make sure log dirs exist
    if let Some(p) = out_log.parent() {
        std::fs::create_dir_all(p).ok();
    }
    let args = build_unit_args(cfg);
    let spec = UnitSpec {
        binary,
        args: &args,
        working_dir: Some(binary.parent().unwrap_or(&cfg.home)),
        env: &[],
        stdout_log: &out_log,
        stderr_log: &err_log,
    };
    mgr.write_unit(&spec)?;
    Ok(())
}

fn activate_and_restart(cfg: &ConfigFile, tag: &str) -> Result<()> {
    println!("\n{}", out::divider());
    println!("  {}", out::section("Activating Build"));
    println!("{}", out::divider());
    perform_switch_build(cfg, tag)?;
    if let Some(pid) = svc().is_running() {
        println!(
            "{}",
            out::ok(&format!("Running {}", out::green(format!("(PID {pid})"))))
        );
    } else {
        println!("{}", out::warn("Process not detected yet — check logs."));
    }
    let presets_path = cfg.presets_path();
    print_presets_summary(&presets_path);
    print_server_status(cfg);
    Ok(())
}

fn print_presets_summary(path: &Path) {
    println!("\n{}", out::divider());
    println!("  {}", out::section("Configured Models"));
    if !path.is_file() {
        println!(
            "{}",
            out::warn(&format!(
                "Presets file not found: {}",
                out::dim(pretty_path(path))
            ))
        );
        return;
    }
    println!(
        "{}",
        out::info(&format!("File: {}", out::dim(pretty_path(path))))
    );
    println!("{}", out::divider());
    match PresetsFile::load(path) {
        Ok(pf) => {
            if pf.presets.is_empty() {
                println!(
                    "{}",
                    out::warn("No presets defined. Run `llamacpp-manager preset add`.")
                );
                return;
            }
            for (i, p) in pf.presets.iter().enumerate() {
                if i > 0 {
                    println!();
                }
                print_preset_row(&PresetSummary::from_preset(p));
            }
            println!();
            println!(
                "{}",
                out::info(&format!(
                    "Total: {} preset(s)",
                    out::bold_str(pf.presets.len().to_string())
                ))
            );
        }
        Err(e) => {
            println!("{}", out::err(&format!("parsing presets: {e}")));
        }
    }
}

fn print_preset_row(s: &PresetSummary) {
    let status = if s.model_exists {
        out::green("✔")
    } else {
        out::red("✖")
    };
    println!("  {} {}", status, style(&s.name).bold());
    match (&s.model_path, s.model_size) {
        (Some(p), Some(sz)) => {
            println!(
                "      {}  {} {}",
                out::dim("model:"),
                p,
                out::dim(format!("({})", presets::fmt_size(Some(sz))))
            );
        }
        (Some(p), None) => {
            println!(
                "      {}  {} {}",
                out::dim("model:"),
                p,
                out::red("(missing)")
            );
        }
        (None, _) => {
            println!("      {}  {}", out::dim("model:"), out::red("(not set)"));
        }
    }
    if let Some(p) = &s.mmproj_path {
        let sz = if s.mmproj_exists {
            presets::fmt_size(s.mmproj_size)
        } else {
            "missing".to_string()
        };
        let color = if s.mmproj_exists {
            out::dim(sz)
        } else {
            out::red(sz)
        };
        println!("      {} {} {}", out::dim("mmproj:"), p, color);
    }
    let mut extra_keys: Vec<(&String, &String)> = s.extra.iter().collect();
    extra_keys.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in extra_keys {
        println!("      {} {}={}", out::dim("·"), out::dim(k), v);
    }
}

fn print_server_status(cfg: &ConfigFile) {
    println!("\n{}", out::divider());
    println!(
        "  {}",
        out::section(&format!("Server ({}:{})", cfg.host, cfg.port))
    );
    println!("{}", out::divider());
    let sc = ServerClient::new(&cfg.host, cfg.port);
    let status = sc.snapshot(svc().is_running(), 8);
    if !status.http_reachable {
        println!(
            "{}",
            out::warn(&format!("HTTP not reachable on port {}", cfg.port))
        );
        println!("{}", out::info("Tail logs with `llamacpp-manager logs`"));
        return;
    }
    println!(
        "{}",
        out::ok(&format!(
            "HTTP reachable → {}",
            out::dim(format!("http://{}:{}", cfg.host, cfg.port))
        ))
    );
    if let Some(pid) = status.pid {
        println!(
            "{}",
            out::info(&format!("PID: {}", out::bold_str(pid.to_string())))
        );
    }
    if status.models.is_empty() {
        println!(
            "{}",
            out::info(&format!(
                "Loaded model: {}",
                out::dim("none yet (server still loading)")
            ))
        );
        println!("{}", out::info("Tail logs with `llamacpp-manager logs`"));
        return;
    }
    for m in &status.models {
        println!(
            "{}",
            out::info(&format!("Loaded model: {}", out::bold_str(m.as_str())))
        );
    }
}

// ── perform helpers (no printing; used by both the CLI and the TUI) ──

/// Switch the active build to `tag`, installing it first if missing.
/// Returns the tag that is now active. No printing, no prompts.
pub fn perform_switch_build(cfg: &ConfigFile, tag: &str) -> Result<String> {
    let bm = BuildManager::new(cfg);
    let binary = cfg.build_binary(tag);
    if !binary.is_file() {
        bm.install(tag)?;
    }
    let binary = cfg.build_binary(tag);
    if !binary.is_file() {
        return Err(Error::not_found(format!("binary {binary:?}")));
    }
    let mgr = svc();
    install_unit(cfg, &binary)?;
    let state = State {
        active_tag: Some(tag.to_string()),
        active_binary: Some(binary.clone()),
        updated_at: None,
    };
    state.save(cfg)?;
    if mgr.is_running().is_some() {
        mgr.restart()?;
    } else {
        mgr.start()?;
    }
    Ok(tag.to_string())
}

/// Start the service. No-op (returns Ok) if already running.
pub fn perform_start(cfg: &ConfigFile) -> Result<()> {
    let mgr = svc();
    if mgr.is_running().is_some() {
        return Ok(());
    }
    let state = State::load(cfg)?;
    let tag = state.active_tag.clone().ok_or_else(|| {
        Error::invalid(
            "no active build. Run `llamacpp-manager builds` or `llamacpp-manager update` first.",
        )
    })?;
    let binary = cfg.build_binary(&tag);
    if !binary.is_file() {
        return Err(Error::not_found(format!(
            "active binary missing: {binary:?}"
        )));
    }
    install_unit(cfg, &binary)?;
    mgr.start()?;
    Ok(())
}

/// Stop the service. No-op if not loaded.
pub fn perform_stop() -> Result<()> {
    let mgr = svc();
    if !mgr.is_loaded() {
        return Ok(());
    }
    mgr.stop()?;
    Ok(())
}

/// Restart the service. Falls back to start if the service isn't loaded.
pub fn perform_restart(cfg: &ConfigFile) -> Result<()> {
    let mgr = svc();
    if !mgr.is_loaded() {
        return perform_start(cfg);
    }
    mgr.restart()?;
    Ok(())
}

/// Reload the unit definition and restart the service.
pub fn perform_reload() -> Result<()> {
    let mgr = svc();
    mgr.reload()?;
    Ok(())
}

/// Remove an installed build. If `force` is false, refuses to remove the
/// active build. If the active build is removed (force == true), switches
/// to the newest remaining build first. Returns a human-readable summary.
pub fn perform_remove_build(cfg: &ConfigFile, tag: &str, force: bool) -> Result<String> {
    let bm = BuildManager::new(cfg);
    let installed = bm.list_installed()?;
    if installed.is_empty() {
        return Err(Error::not_found("no builds installed"));
    }
    if !installed.iter().any(|b| b.tag == tag) {
        return Err(Error::not_found(format!("build `{tag}`")));
    }
    let active = bm.active()?.map(|b| b.tag);
    let is_active = active.as_deref() == Some(tag);

    if is_active && !force {
        let next = installed
            .iter()
            .find(|b| b.tag != tag)
            .map(|b| b.tag.clone());
        let hint = match next {
            Some(n) => format!(
                "switch to it first (e.g. `llamacpp-manager build use {n}`) or pass --force."
            ),
            None => "This is the only build. Install another one first.".to_string(),
        };
        return Err(Error::invalid(format!(
            "build `{tag}` is the active build; {hint}"
        )));
    }

    let switched_to = if is_active {
        match installed.iter().find(|b| b.tag != tag).cloned() {
            Some(n) => {
                perform_switch_build(cfg, &n.tag)?;
                Some(n.tag)
            }
            None => {
                return Err(Error::invalid(
                    "refusing to remove the only build".to_string(),
                ));
            }
        }
    } else {
        None
    };

    bm.remove(tag)?;
    Ok(match switched_to {
        Some(n) => format!("Removed {tag}; active is now {n}"),
        None => format!("Removed {tag}"),
    })
}

/// Open the presets file in `$EDITOR` (default `vi`). Caller is responsible
/// for suspending the TUI first if the caller is the TUI.
pub fn perform_open_presets(cfg: &ConfigFile) -> Result<()> {
    let path = cfg.presets_path();
    if !path.is_file() {
        return Err(Error::not_found(format!(
            "presets file: {}",
            path.display()
        )));
    }
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_string());
    let status = std::process::Command::new(&editor).arg(&path).status()?;
    if !status.success() {
        return Err(Error::service(format!("$EDITOR exited {status}")));
    }
    Ok(())
}

// ── lifecycle commands ────────────────────────────────────────────────

pub fn cmd_start() -> Result<()> {
    let cfg = load_cfg()?;
    let mgr = svc();
    if mgr.is_running().is_some() {
        println!("{}", out::warn("Already running"));
        return Ok(());
    }
    println!("{}", out::step("Starting service…"));
    perform_start(&cfg)?;
    if let Some(pid) = svc().is_running() {
        println!(
            "{}",
            out::ok(&format!("Started {}", out::green(format!("(PID {pid})"))))
        );
    } else {
        println!("{}", out::warn("Process not detected yet — check logs."));
    }
    Ok(())
}

pub fn cmd_stop() -> Result<()> {
    let mgr = svc();
    if !mgr.is_loaded() {
        println!("{}", out::warn("Service is already stopped"));
        return Ok(());
    }
    let pid = mgr.is_running();
    match pid {
        Some(p) => println!("{}", out::step(&format!("Stopping service (PID {p})…"))),
        None => println!("{}", out::step("Unloading service…")),
    }
    perform_stop()?;
    if !svc().is_loaded() {
        println!("{}", out::ok("Stopped"));
    } else {
        println!(
            "{}",
            out::err("Failed to stop — try `launchctl unload` / `systemctl --user stop` manually")
        );
    }
    Ok(())
}

pub fn cmd_restart() -> Result<()> {
    let cfg = load_cfg()?;
    if !svc().is_loaded() {
        return cmd_start();
    }
    println!("{}", out::step("Restarting…"));
    perform_restart(&cfg)?;
    if let Some(pid) = svc().is_running() {
        println!(
            "{}",
            out::ok(&format!("Restarted {}", out::green(format!("(PID {pid})"))))
        );
        print_server_status(&cfg);
    } else {
        println!("{}", out::warn("Process not detected yet"));
    }
    Ok(())
}

pub fn cmd_reload() -> Result<()> {
    println!("{}", out::step("Reloading unit and restarting…"));
    perform_reload()?;
    if let Some(pid) = svc().is_running() {
        println!(
            "{}",
            out::ok(&format!("Reloaded {}", out::green(format!("(PID {pid})"))))
        );
    } else {
        println!("{}", out::warn("Process not detected yet"));
    }
    Ok(())
}

pub fn cmd_status() -> Result<()> {
    let cfg = load_cfg()?;
    let mgr = svc();
    println!("\n{}", out::section("Service"));
    println!("{}", out::divider());
    if !mgr.is_loaded() {
        println!("{}", out::warn("Service is not loaded"));
    } else {
        match mgr.is_running() {
            Some(pid) => {
                println!("{}", out::ok(&format!("Status {}", out::green("RUNNING"))));
                println!(
                    "{}",
                    out::info(&format!("PID {}", out::bold_str(pid.to_string())))
                );
                if let Some(started) = process_started(pid) {
                    println!("{}", out::info(&format!("Started {}", out::dim(started))));
                }
                if let Some(mem) = process_mem_gb(pid) {
                    println!(
                        "{}",
                        out::info(&format!("Memory {}", out::bold_str(format!("{mem:.1} GB"))))
                    );
                }
                if let Some(cpu) = process_cpu(pid) {
                    println!(
                        "{}",
                        out::info(&format!("CPU {}", out::bold_str(format!("{cpu:.1}%"))))
                    );
                }
            }
            None => {
                println!("{}", out::warn("Status STOPPED"));
            }
        }
    }

    let state = State::load(&cfg)?;
    if state.active_tag.is_some() {
        println!("\n{}", out::section("Build"));
        println!("{}", out::divider());
        if let Some(t) = &state.active_tag {
            println!(
                "{}",
                out::info(&format!("Tag {}", out::bold_str(t.as_str())))
            );
        }
        if let Some(b) = &state.active_binary {
            println!(
                "{}",
                out::info(&format!("Binary {}", out::dim(pretty_path(b))))
            );
        }
    }
    print_presets_summary(&cfg.presets_path());
    print_server_status(&cfg);

    println!("\n{}", out::section("Logs"));
    println!("{}", out::divider());
    let (out_log, err_log) = mgr.log_paths();
    println!(
        "{}",
        out::info(&format!("stdout {}", out::dim(pretty_path(&out_log))))
    );
    println!(
        "{}",
        out::info(&format!("stderr {}", out::dim(pretty_path(&err_log))))
    );
    if err_log.is_file() {
        if let Ok(tail) = tail_lines(&err_log, 5) {
            if !tail.trim().is_empty() {
                println!("\n  {}", out::warn("Recent errors:"));
                for line in tail.lines() {
                    println!("    {}", out::dim(line));
                }
            }
        }
    }
    Ok(())
}

pub fn cmd_logs(args: &LogsArgs) -> Result<()> {
    let mgr = svc();
    let (out_log, err_log) = mgr.log_paths();
    if !out_log.is_file() && !err_log.is_file() {
        println!(
            "{}",
            out::warn("No log files yet. Start the service first.")
        );
        return Ok(());
    }
    println!("{}", out::dim("Tailing logs — Ctrl+C to exit"));
    println!("{}", out::divider());

    // Seed each with the requested number of lines.
    if let Ok(seed) = tail_lines(&out_log, args.lines) {
        for l in seed.lines() {
            println!("{}", l);
        }
    }
    if let Ok(seed) = tail_lines(&err_log, args.lines) {
        for l in seed.lines() {
            println!("{}", l);
        }
    }

    if !args.follow {
        return Ok(());
    }

    // Follow both files. On macOS/Linux we use a simple poll loop with sleep.
    let mut pos_out = file_size(&out_log).unwrap_or(0);
    let mut pos_err = file_size(&err_log).unwrap_or(0);
    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let r = running.clone();
    ctrlc::set_handler(move || {
        r.store(false, std::sync::atomic::Ordering::SeqCst);
    })
    .ok();
    while running.load(std::sync::atomic::Ordering::SeqCst) {
        if let Some(p) = read_new(&out_log, &mut pos_out) {
            print!("{p}");
        }
        if let Some(p) = read_new(&err_log, &mut pos_err) {
            print!("{p}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

// ── update / builds ──────────────────────────────────────────────────

pub fn cmd_update() -> Result<()> {
    let cfg = load_cfg()?;
    println!("\n{}", out::section("Fetching latest release"));
    println!("{}", out::divider());
    let client = Client::new()?;
    let platform = Platform::detect();
    // Fetch the last few releases so we can fall back to the most
    // recent one whose assets are actually uploaded. The newest
    // upstream tag is often a 0-asset placeholder while the binaries
    // are still being prepared.
    let releases = client.list_releases(10)?;
    let head_tag = releases.first().map(|r| r.tag_name.clone());
    let rel = crate::github::latest_with_asset(&releases, platform).ok_or_else(|| {
        Error::api(format!(
            "no recent {}-compatible release has assets uploaded yet",
            platform.label()
        ))
    })?;
    let tag = rel.tag_name.clone();
    println!(
        "{}",
        out::info(&format!("Latest release: {}", out::bold_str(tag.as_str())))
    );
    if Some(&tag) != head_tag.as_ref() {
        if let Some(head) = &head_tag {
            println!(
                "{}",
                out::warn(&format!(
                    "{head} is the newest tag but has no {} assets yet — using {tag} instead.",
                    platform.label()
                ))
            );
        }
    }

    let bm = BuildManager::new(&cfg);
    let active = bm.active()?;
    let current_tag = active.as_ref().map(|b| b.tag.clone());
    if Some(&tag) == current_tag.as_ref() {
        println!("{}", out::ok("Already on the latest build"));
        return Ok(());
    }
    if let Some(cur) = &current_tag {
        println!(
            "{}",
            out::info(&format!("Current build:  {}", out::bold_str(cur.as_str())))
        );
    }

    println!("\n{}", out::step(&format!("Downloading {tag}…")));
    let b = bm.install(&tag)?;
    println!(
        "{}",
        out::ok(&format!("Installed {}", out::bold_str(b.tag.as_str())))
    );

    activate_and_restart(&cfg, &tag)
}

pub fn cmd_builds(args: &BuildsArgs) -> Result<()> {
    let cfg = load_cfg()?;
    println!("\n{}", out::section("llama.cpp Releases"));
    println!("{}", out::divider());
    println!("{}", out::step("Fetching release list from GitHub…"));

    let client = Client::new()?;
    let releases = client.list_releases(args.limit)?;
    if releases.is_empty() {
        return Err(Error::api("no releases returned"));
    }

    let bm = BuildManager::new(&cfg);
    let installed = bm.list_installed()?;
    let active_tag = State::load(&cfg)?.active_tag;

    println!("\n  {}", out::section("Available releases (newest first):"));
    println!();
    for (i, r) in releases.iter().enumerate() {
        let marker = if active_tag.as_deref() == Some(&r.tag_name) {
            "▶"
        } else {
            " "
        };
        let installed_mark: String = if installed.iter().any(|b| b.tag == r.tag_name) {
            out::green("[installed]").to_string()
        } else {
            String::new()
        };
        let pre: String = if r.prerelease {
            out::yellow(" [pre-release]").to_string()
        } else {
            String::new()
        };
        println!(
            "  {} {:>2}  {}  {}{}{}",
            marker,
            i + 1,
            style(&r.tag_name).cyan().bold(),
            out::dim(&r.name),
            pre,
            installed_mark,
        );
    }

    if args.latest {
        // pick the first not installed AND that has an asset for our platform
        if let Some(r) = releases.iter().find(|r| {
            !installed.iter().any(|b| b.tag == r.tag_name)
                && crate::github::pick_asset(&r.assets, Platform::detect()).is_some()
        }) {
            return select_and_install(&cfg, &r.tag_name);
        }
        println!(
            "\n{}",
            out::ok("All fetched releases are already installed")
        );
        return Ok(());
    }

    println!("\n{}", out::divider());
    println!("  {}", out::section("Select a build to install and use"));
    println!("{}", out::divider());
    println!("  Enter number, tag name, or q to cancel:");
    print!("  {} ", style("›").magenta().bold());
    use std::io::Write;
    std::io::stdout().flush().ok();
    let mut buf = String::new();
    std::io::stdin().read_line(&mut buf)?;
    let sel = buf.trim();

    if sel.is_empty() || sel == "q" {
        println!("{}", out::warn("Cancelled."));
        return Ok(());
    }
    let chosen = if let Ok(n) = sel.parse::<usize>() {
        if n == 0 || n > releases.len() {
            return Err(Error::invalid(format!("invalid number: {sel}")));
        }
        releases[n - 1].tag_name.clone()
    } else {
        // partial tag match
        releases
            .iter()
            .find(|r| r.tag_name == sel || r.tag_name.contains(sel))
            .ok_or_else(|| Error::invalid(format!("tag not found: {sel}")))?
            .tag_name
            .clone()
    };
    select_and_install(&cfg, &chosen)
}

fn select_and_install(cfg: &ConfigFile, tag: &str) -> Result<()> {
    println!();
    println!(
        "{}",
        out::info(&format!("Selected: {}", out::bold_str(tag)))
    );
    let bm = BuildManager::new(cfg);
    let binary = cfg.build_binary(tag);
    if binary.is_file() {
        println!("{}", out::warn("Already installed. Setting as active."));
        return activate_and_restart(cfg, tag);
    }
    let _ = bm.install(tag)?;
    activate_and_restart(cfg, tag)
}

// ── build subcommands ────────────────────────────────────────────────

pub fn cmd_build_list() -> Result<()> {
    let cfg = load_cfg()?;
    let bm = BuildManager::new(&cfg);
    let builds = bm.list_installed()?;
    let state = State::load(&cfg)?;
    println!("\n{}", out::section("Installed builds"));
    println!("{}", out::divider());
    if builds.is_empty() {
        println!(
            "{}",
            out::warn(
                "No builds installed. Run `llamacpp-manager update` or `llamacpp-manager builds`."
            )
        );
        return Ok(());
    }
    let mut total: u64 = 0;
    for b in &builds {
        let size = bm.size_of(&b.tag);
        total += size;
        let marker = if state.active_tag.as_deref() == Some(&b.tag) {
            "▶"
        } else {
            " "
        };
        let size_s = human_bytes(size);
        println!(
            "  {} {}  {}",
            marker,
            style(&b.tag).cyan().bold(),
            out::dim(format!("({size_s}) {}", pretty_path(&b.dir))),
        );
    }
    println!();
    println!(
        "{}",
        out::info(&format!(
            "{} build{}, {} on disk",
            builds.len(),
            if builds.len() == 1 { "" } else { "s" },
            human_bytes(total),
        ))
    );
    Ok(())
}

pub fn cmd_build_use(tag: &str) -> Result<()> {
    let cfg = load_cfg()?;
    if !cfg.build_binary(tag).is_file() {
        println!(
            "{}",
            out::step(&format!("Build {tag} not installed; downloading…"))
        );
    }
    println!("{}", out::step(&format!("Switching to {tag}…")));
    perform_switch_build(&cfg, tag)?;
    println!("{}", out::ok(&format!("Active build: {tag}")));
    print_server_status(&cfg);
    Ok(())
}

pub fn cmd_build_remove(tag: Option<&str>, force: bool, yes: bool) -> Result<()> {
    let cfg = load_cfg()?;
    let bm = BuildManager::new(&cfg);
    let installed = bm.list_installed()?;
    if installed.is_empty() {
        println!(
            "{}",
            out::warn(
                "No builds installed. Run `llamacpp-manager update` or `llamacpp-manager builds`."
            )
        );
        return Ok(());
    }

    // Pick the tag interactively if not provided.
    let tag = match tag {
        Some(t) => t.to_string(),
        None => {
            let pick = dialoguer::Select::new()
                .with_prompt("Select a build to remove (ESC to cancel)")
                .items(&installed.iter().map(|b| b.tag.as_str()).collect::<Vec<_>>())
                .default(0)
                .interact_opt()
                .map_err(|e| Error::invalid(format!("input: {e}")))?;
            match pick {
                Some(idx) => installed[idx].tag.clone(),
                None => {
                    println!("{}", out::warn("Cancelled."));
                    return Ok(());
                }
            }
        }
    };

    let active = bm.active()?.map(|b| b.tag);
    let is_active = active.as_deref() == Some(tag.as_str());

    if is_active && !force {
        let next = installed
            .iter()
            .find(|b| b.tag != tag)
            .map(|b| b.tag.clone());
        let hint = match next {
            Some(n) => format!(
                "Run `llamacpp-manager build use {n}` first, or pass --force to auto-switch and remove."
            ),
            None => "This is the only build. Install another one first (e.g. `llamacpp-manager update`)."
                .to_string(),
        };
        return Err(Error::invalid(format!(
            "build `{tag}` is the active build. {hint}"
        )));
    }

    if !yes
        && !confirm(&format!(
            "Remove build {tag}? This deletes {} on disk.",
            pretty_path(&cfg.build_dir(&tag))
        ))?
    {
        println!("{}", out::warn("Cancelled."));
        return Ok(());
    }

    let summary = perform_remove_build(&cfg, &tag, force)?;
    println!("{}", out::ok(&summary));
    Ok(())
}

pub fn cmd_build_clean(keep_arg: Option<usize>, yes: bool) -> Result<()> {
    let cfg = load_cfg()?;
    let bm = BuildManager::new(&cfg);
    let installed = bm.list_installed()?;
    if installed.is_empty() {
        println!("{}", out::warn("No builds installed."));
        return Ok(());
    }

    // Default to the configured keep_builds, not a hard-coded 3.
    let keep = keep_arg.unwrap_or(cfg.keep_builds).min(installed.len());
    let active = bm.active()?.map(|b| b.tag);

    // What would actually be removed? The N oldest (skip the N newest).
    let to_remove: Vec<String> = installed
        .iter()
        .rev() // oldest first (list is newest first)
        .take(installed.len().saturating_sub(keep))
        .map(|b| b.tag.clone())
        .collect();

    if to_remove.is_empty() {
        let note = match active.as_ref() {
            Some(a) => format!(" (active: {a})"),
            None => String::new(),
        };
        println!(
            "{}",
            out::ok(&format!(
                "Nothing to clean — already at {keep} most recent{note}."
            ))
        );
        return Ok(());
    }

    // If the active build would be removed by the keep rule, call that out.
    let active_kept = active
        .as_ref()
        .map(|a| !to_remove.iter().any(|t| t == a))
        .unwrap_or(true);
    let active_kept_note = match (active.as_ref(), active_kept) {
        (Some(a), true) => format!(" ({a} is the active build and will be kept)"),
        (Some(a), false) => {
            format!(" ⚠ {a} is the active build and would be removed — pass a larger --keep")
        }
        (None, _) => String::new(),
    };

    if !yes {
        println!(
            "Will remove the following {}{active_kept_note}:",
            if to_remove.len() == 1 {
                "build"
            } else {
                "builds"
            }
        );
        for t in &to_remove {
            let active_marker = if active.as_deref() == Some(t.as_str()) {
                "  (active)"
            } else {
                ""
            };
            println!("  - {t}{active_marker}");
        }
        if !confirm(&format!("Proceed? (keeping {keep} most recent)"))? {
            println!("{}", out::warn("Cancelled."));
            return Ok(());
        }
    } else if !active_kept_note.is_empty() {
        println!("{}", out::warn(&active_kept_note));
    }

    let mut removed = 0;
    for t in &to_remove {
        match bm.remove(t) {
            Ok(()) => {
                println!("  {}", out::ok(&format!("removed {t}")));
                removed += 1;
            }
            Err(e) => {
                println!("{}", out::err(&format!("remove {t}: {e}")));
            }
        }
    }
    println!(
        "{}",
        out::ok(&format!(
            "Done: removed {removed} build{}, {} remaining",
            if removed == 1 { "" } else { "s" },
            installed.len().saturating_sub(removed),
        ))
    );
    Ok(())
}

pub fn cmd_build_path(tag: Option<&str>) -> Result<()> {
    let cfg = load_cfg()?;
    let bm = BuildManager::new(&cfg);
    let build = match tag {
        Some(t) => bm
            .list_installed()?
            .into_iter()
            .find(|b| b.tag == t)
            .ok_or_else(|| Error::not_found(format!("build `{t}`")))?,
        None => bm
            .active()?
            .ok_or_else(|| Error::not_found("no active build"))?,
    };
    println!("{}", build.binary.display());
    Ok(())
}

// ── preset subcommands ───────────────────────────────────────────────

pub fn cmd_preset_list() -> Result<()> {
    let cfg = load_cfg()?;
    let pf = presets::load_for(&cfg)?;
    println!("\n{}", out::section("Presets"));
    println!("{}", out::divider());
    println!(
        "{}",
        out::info(&format!("File: {}", out::dim(pretty_path(&pf.path))))
    );
    println!("{}", out::divider());
    if pf.presets.is_empty() {
        println!(
            "{}",
            out::warn("No presets. Run `llamacpp-manager preset add`.")
        );
        return Ok(());
    }
    for (i, p) in pf.presets.iter().enumerate() {
        if i > 0 {
            println!();
        }
        print_preset_row(&PresetSummary::from_preset(p));
    }
    Ok(())
}

pub fn cmd_preset_show(name: &str) -> Result<()> {
    let cfg = load_cfg()?;
    let pf = presets::load_for(&cfg)?;
    let p = pf
        .find(name)
        .ok_or_else(|| Error::not_found(format!("preset `{name}`")))?;
    let s = PresetSummary::from_preset(p);
    println!("\n  {}", style(&s.name).bold());
    println!("{}", out::divider());
    for (k, v) in &p.kv {
        println!("  {}={}", style(k).cyan(), v);
    }
    println!();
    print_preset_row(&s);
    Ok(())
}

pub fn cmd_preset_add() -> Result<()> {
    let cfg = load_cfg()?;
    editor::wizard_add(&cfg)
}

pub fn cmd_preset_edit(name: Option<&str>) -> Result<()> {
    let cfg = load_cfg()?;
    if let Some(n) = name {
        return editor::wizard_edit(&cfg, n);
    }
    let pf = presets::load_for(&cfg)?;
    let pick = editor::pick_preset(&pf)?.ok_or_else(|| Error::invalid("no presets to edit"))?;
    let n = pick.name.clone();
    editor::wizard_edit(&cfg, &n)
}

pub fn cmd_preset_remove(name: &str, yes: bool) -> Result<()> {
    let cfg = load_cfg()?;
    let mut pf = presets::load_for(&cfg)?;
    if pf.find(name).is_none() {
        return Err(Error::not_found(format!("preset `{name}`")));
    }
    if !yes && !confirm(&format!("Remove preset `{name}`?"))? {
        println!("{}", out::warn("Cancelled."));
        return Ok(());
    }
    pf.remove(name)?;
    pf.save()?;
    println!("{}", out::ok(&format!("Removed preset `{name}`")));
    Ok(())
}

pub fn cmd_preset_path() -> Result<()> {
    let cfg = load_cfg()?;
    println!("{}", cfg.presets_path().display());
    Ok(())
}

pub fn cmd_preset_reveal() -> Result<()> {
    let cfg = load_cfg()?;
    let path = cfg.presets_path();
    if !path.is_file() {
        return Err(Error::not_found(format!(
            "presets file: {}",
            path.display()
        )));
    }
    let parent = path.parent().unwrap_or(&path);
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(parent).status()?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(parent)
            .status()?;
    }
    Ok(())
}

// ── config subcommands ───────────────────────────────────────────────

pub fn cmd_config_show() -> Result<()> {
    let cfg = load_cfg()?;
    println!("\n{}", out::section("Configuration"));
    println!("{}", out::divider());
    println!("{}:    {}", out::dim("home"), pretty_path(&cfg.home));
    println!("{}:       {}", out::dim("host"), cfg.host);
    println!("{}:       {}", out::dim("port"), cfg.port);
    println!(
        "{}: {}",
        out::dim("presets_file"),
        pretty_path(&cfg.presets_path())
    );
    println!(
        "{}:    {}",
        out::dim("models_dir"),
        pretty_path(&cfg.models_dir)
    );
    println!("{}:  {}", out::dim("auto_restart"), cfg.auto_restart);
    println!("{}:   {}", out::dim("keep_builds"), cfg.keep_builds);
    let mgr = svc();
    println!("{}:  {}", out::dim("service"), mgr.backend_name());
    println!(
        "{}:    {}",
        out::dim("unit_file"),
        pretty_path(&mgr.unit_path())
    );
    let (so, se) = mgr.log_paths();
    println!("{}:    {}", out::dim("stdout_log"), pretty_path(&so));
    println!("{}:    {}", out::dim("stderr_log"), pretty_path(&se));
    Ok(())
}

pub fn cmd_config_path() -> Result<()> {
    let cfg = load_cfg()?;
    println!("{}", cfg.home.join("config.toml").display());
    Ok(())
}

pub fn cmd_config_edit() -> Result<()> {
    let cfg = load_cfg()?;
    let path = cfg.home.join("config.toml");
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_string());
    let status = std::process::Command::new(&editor).arg(&path).status()?;
    if !status.success() {
        return Err(Error::service(format!("$EDITOR exited {status}")));
    }
    Ok(())
}

pub fn cmd_config_set(key: &str, value: &str) -> Result<()> {
    let cfg = load_cfg()?;
    let path = cfg.home.join("config.toml");
    let mut doc: toml::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_else(|| {
            let mut t = toml::value::Table::new();
            t.insert(
                "home".into(),
                toml::Value::String(cfg.home.display().to_string()),
            );
            toml::Value::Table(t)
        });
    let table = doc
        .as_table_mut()
        .ok_or_else(|| Error::config("config root is not a table"))?;
    match key {
        "host" => table.insert("host".into(), toml::Value::String(value.into())),
        "port" => {
            let n: u16 = value
                .parse()
                .map_err(|_| Error::invalid("port must be u16"))?;
            table.insert("port".into(), toml::Value::Integer(n as i64))
        }
        "presets_file" => table.insert("presets_file".into(), toml::Value::String(value.into())),
        "models_dir" => table.insert("models_dir".into(), toml::Value::String(value.into())),
        "auto_restart" => {
            let b: bool = value
                .parse()
                .map_err(|_| Error::invalid("auto_restart must be true/false"))?;
            table.insert("auto_restart".into(), toml::Value::Boolean(b))
        }
        "keep_builds" => {
            let n: usize = value
                .parse()
                .map_err(|_| Error::invalid("keep_builds must be integer"))?;
            table.insert("keep_builds".into(), toml::Value::Integer(n as i64))
        }
        other => return Err(Error::invalid(format!("unknown config key `{other}`"))),
    };
    let txt = toml::to_string_pretty(&doc).map_err(|e| Error::config(format!("serialize: {e}")))?;
    std::fs::write(&path, txt)?;
    println!("{}", out::ok(&format!("Set {key} = {value}")));
    Ok(())
}

pub fn cmd_config_get(key: &str) -> Result<()> {
    let cfg = load_cfg()?;
    let v = match key {
        "home" => cfg.home.display().to_string(),
        "host" => cfg.host,
        "port" => cfg.port.to_string(),
        "presets_file" => cfg.presets_path().display().to_string(),
        "models_dir" => cfg.models_dir.display().to_string(),
        "auto_restart" => cfg.auto_restart.to_string(),
        "keep_builds" => cfg.keep_builds.to_string(),
        other => return Err(Error::invalid(format!("unknown config key `{other}`"))),
    };
    println!("{v}");
    Ok(())
}

// ── doctor / completions ─────────────────────────────────────────────

pub fn cmd_doctor() -> Result<()> {
    let cfg = load_cfg()?;
    let bm = BuildManager::new(&cfg);
    let mgr = svc();
    let mut ok_count = 0usize;
    let mut warn_count = 0usize;
    println!("\n{}", out::section("doctor"));
    println!("{}", out::divider());

    check(
        "config home exists",
        cfg.home.is_dir(),
        &mut ok_count,
        &mut warn_count,
    );
    check(
        "builds dir exists",
        cfg.builds_dir().is_dir(),
        &mut ok_count,
        &mut warn_count,
    );

    let state = State::load(&cfg)?;
    if let Some(tag) = &state.active_tag {
        let b = cfg.build_binary(tag);
        check(
            &format!("active build `{tag}` present"),
            b.is_file(),
            &mut ok_count,
            &mut warn_count,
        );
    } else {
        println!("{}", out::warn("no active build"));
        warn_count += 1;
    }

    if let Ok(Some(b)) = bm.active() {
        println!(
            "{}",
            out::info(&format!("active: {} ({})", b.tag, pretty_path(&b.binary)))
        );
    }

    check(
        "unit file present",
        mgr.unit_path().is_file(),
        &mut ok_count,
        &mut warn_count,
    );
    if let Some(pid) = mgr.is_running() {
        println!("{}", out::ok(&format!("service running (PID {pid})")));
        ok_count += 1;
    } else {
        println!("{}", out::warn("service not running"));
        warn_count += 1;
    }

    let pf = presets::load_for(&cfg)?;
    let missing: Vec<&str> = pf
        .presets
        .iter()
        .filter(|p| {
            p.model_path()
                .map(|m| !PathBuf::from(m).is_file())
                .unwrap_or(true)
        })
        .map(|p| p.name.as_str())
        .collect();
    if missing.is_empty() {
        println!("{}", out::ok("all preset model files exist"));
        ok_count += 1;
    } else {
        println!(
            "{}",
            out::warn(&format!(
                "{} preset(s) with missing model files: {}",
                missing.len(),
                missing.join(", ")
            ))
        );
        warn_count += 1;
    }

    let sc = ServerClient::new(&cfg.host, cfg.port);
    if sc.health() == Some(200) {
        println!("{}", out::ok("server HTTP reachable"));
        ok_count += 1;
    } else {
        println!(
            "{}",
            out::warn(&format!("server HTTP not reachable on port {}", cfg.port))
        );
        warn_count += 1;
    }

    println!();
    println!(
        "{} passed · {} warnings",
        out::green(ok_count.to_string()),
        out::yellow(warn_count.to_string())
    );
    Ok(())
}

fn check(label: &str, cond: bool, ok_count: &mut usize, warn_count: &mut usize) {
    if cond {
        println!("{} {}", out::green("✔"), label);
        *ok_count += 1;
    } else {
        println!("{} {}", out::red("✖"), label);
        *warn_count += 1;
    }
}

#[cfg(feature = "tui")]
pub fn cmd_tui() -> Result<()> {
    crate::tui::run()
}

pub fn cmd_completions(shell: Shell) -> Result<()> {
    use clap::CommandFactory;
    use std::io::Write;
    let mut cmd = Cli::command();
    let bin = "llamacpp-manager";
    let mut script: Vec<u8> = Vec::new();
    match shell {
        Shell::Bash => {
            clap_complete::generate(clap_complete::Shell::Bash, &mut cmd, bin, &mut script)
        }
        Shell::Zsh => {
            clap_complete::generate(clap_complete::Shell::Zsh, &mut cmd, bin, &mut script)
        }
        Shell::Fish => {
            clap_complete::generate(clap_complete::Shell::Fish, &mut cmd, bin, &mut script)
        }
        Shell::Powershell => {
            clap_complete::generate(clap_complete::Shell::PowerShell, &mut cmd, bin, &mut script)
        }
        Shell::Elvish => {
            clap_complete::generate(clap_complete::Shell::Elvish, &mut cmd, bin, &mut script)
        }
    }
    std::io::stdout().write_all(&script).map_err(Error::Io)?;
    Ok(())
}

// ── small utilities ───────────────────────────────────────────────────

fn confirm(prompt: &str) -> Result<bool> {
    dialoguer::Confirm::new()
        .with_prompt(prompt)
        .default(false)
        .interact()
        .map_err(|e| Error::invalid(format!("input: {e}")))
}

fn file_size(p: &PathBuf) -> Option<u64> {
    std::fs::metadata(p).ok().map(|m| m.len())
}

fn read_new(p: &PathBuf, pos: &mut u64) -> Option<String> {
    let meta = std::fs::metadata(p).ok()?;
    if meta.len() < *pos {
        // truncated/rotated
        *pos = 0;
    }
    if meta.len() == *pos {
        return None;
    }
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p).ok()?;
    f.seek(SeekFrom::Start(*pos)).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    *pos = meta.len();
    Some(s)
}

fn tail_lines(p: &PathBuf, n: usize) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.len().saturating_sub(n);
    Ok(lines[start..].join("\n"))
}

#[cfg(target_os = "macos")]
fn process_started(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
#[cfg(target_os = "linux")]
fn process_started(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn process_mem_gb(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "rss="])
        .output()
        .ok()?;
    let kb: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kb / 1024.0 / 1024.0)
}
#[cfg(target_os = "linux")]
fn process_mem_gb(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "rss="])
        .output()
        .ok()?;
    let kb: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kb / 1024.0 / 1024.0)
}

#[cfg(target_os = "macos")]
fn process_cpu(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "%cpu="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}
#[cfg(target_os = "linux")]
fn process_cpu(pid: u32) -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "%cpu="])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}
