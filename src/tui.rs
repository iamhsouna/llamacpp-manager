//! Interactive TUI dashboard for `llamacpp-manager`.
//!
//! Compile with `--features tui`. Built on `ratatui` + `crossterm`. Reuses the
//! same data layer as the regular CLI commands (`BuildManager`, `PresetsFile`,
//! `ServerClient`, `State`, `ServiceManager`) and the same non-printing
//! `perform_*` helpers that drive the non-TUI commands — so what you do in
//! the TUI is exactly equivalent to running the corresponding CLI command.
//!
//! ## Layout
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────────┐
//! │ llamacpp-manager │ build: b9484 │ ● running │ 0.0.0.0:8080   │
//! ├──────────┬───────────────────────────────────────────────────┤
//! │ ▸ Builds │  ▶ b9484  (12.4 MB)                              │
//! │   Presets│    b9483  (12.4 MB)                              │
//! │   Server │    b9481  (12.4 MB)                              │
//! │   Logs   │                                                   │
//! ├──────────┴───────────────────────────────────────────────────┤
//! │ [b] switch · [d] remove · [r] refresh · [?] help · [q] quit │
//! └──────────────────────────────────────────────────────────────┘
//! ```
//!
//! ## Keybindings (per panel)
//!
//! - **Global** — `Tab` / `Shift+Tab` switch panels, `r` refresh data, `?`
//!   help overlay, `q` / `Esc` / `Ctrl-C` quit.
//! - **Builds** — `↑`/`↓` select, `Enter` switch to selected, `d` remove
//!   selected (with confirm).
//! - **Presets** — `↑`/`↓` select, `e` open `presets.ini` in `$EDITOR`.
//! - **Server** — `s` start, `x` stop, `t` restart, `l` reload.
//! - **Logs** — `f` toggle follow, `↑`/`↓` scroll one line, `End` jump to
//!   bottom, `Home` jump to top.
//!
//! All long-running actions (switch build, install, start/stop/restart) run
//! on a background thread so the UI stays responsive. Results are posted
//! back through an `mpsc` channel and surface as transient flash messages.

use std::io::{stdout, Stdout};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Terminal;

use crate::build::BuildManager;
use crate::config::ConfigFile;
use crate::error::Result;
use crate::presets;
use crate::server::ServerClient;
use crate::state::State;

type Tui = Terminal<CrosstermBackend<Stdout>>;

const TICK_RATE: Duration = Duration::from_secs(2);
const LOG_LINES: usize = 400;
const FLASH_DURATION: Duration = Duration::from_secs(4);

/// Entry point used by `cmd_tui()`. Sets up the terminal, runs the event
/// loop, then restores the terminal state (even on error).
pub fn run() -> Result<()> {
    let cfg = crate::config::load()?;
    let mut terminal = setup_terminal()?;
    let app = App::new(cfg);
    let res = app.run(&mut terminal);
    let _ = restore_terminal(&mut terminal);
    res
}

fn setup_terminal() -> Result<Tui> {
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen)?;
    Ok(Terminal::new(CrosstermBackend::new(out))?)
}

fn restore_terminal(t: &mut Tui) -> Result<()> {
    disable_raw_mode()?;
    execute!(t.backend_mut(), LeaveAlternateScreen)?;
    t.show_cursor()?;
    Ok(())
}

/// Suspend the TUI, run `f`, then resume. Used to shell out to `$EDITOR`.
fn suspend_for<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    let _ = disable_raw_mode();
    let mut out = stdout();
    let _ = execute!(out, LeaveAlternateScreen);
    let r = f();
    let _ = execute!(out, EnterAlternateScreen);
    let _ = enable_raw_mode();
    r
}

// ── panel + action model ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    Builds,
    Presets,
    Server,
    Logs,
}

impl Panel {
    fn next(self) -> Self {
        match self {
            Panel::Builds => Panel::Presets,
            Panel::Presets => Panel::Server,
            Panel::Server => Panel::Logs,
            Panel::Logs => Panel::Builds,
        }
    }
    fn prev(self) -> Self {
        match self {
            Panel::Builds => Panel::Logs,
            Panel::Presets => Panel::Builds,
            Panel::Server => Panel::Presets,
            Panel::Logs => Panel::Server,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Panel::Builds => "Builds",
            Panel::Presets => "Presets",
            Panel::Server => "Server",
            Panel::Logs => "Logs",
        }
    }
    fn hints(self, server_running: bool) -> &'static str {
        match self {
            Panel::Builds => "[Enter] switch · [d] remove · [r] refresh · [?] help · [q] quit",
            Panel::Presets => "[e] edit presets.ini · [r] refresh · [?] help · [q] quit",
            Panel::Server => if server_running {
                "[s] start · [x] stop · [t] restart · [l] reload · [r] refresh · [?] help · [q] quit"
            } else {
                "[s] start · [t] restart · [r] refresh · [?] help · [q] quit"
            },
            Panel::Logs => "[f] follow · [↑/↓] scroll · [End] bottom · [Home] top · [r] refresh · [?] help · [q] quit",
        }
    }
}

/// A user-initiated action. Runs on a background thread; the result is sent
/// back through `action_tx` as an `ActionResult`.
#[derive(Debug, Clone)]
enum Action {
    SwitchBuild { tag: String },
    RemoveBuild { tag: String },
    Start,
    Stop,
    Restart,
    Reload,
}

impl Action {
    fn label(&self) -> String {
        match self {
            Action::SwitchBuild { tag } => format!("Switching to {tag}…"),
            Action::RemoveBuild { tag } => format!("Removing {tag}…"),
            Action::Start => "Starting service…".into(),
            Action::Stop => "Stopping service…".into(),
            Action::Restart => "Restarting service…".into(),
            Action::Reload => "Reloading unit…".into(),
        }
    }
}

#[derive(Debug)]
enum ActionResult {
    Ok(String),
    Err(String),
}

/// Top-level modal: either nothing, a yes/no confirmation, or the help
/// overlay. While a modal is open, only modal-specific keys are handled.
#[derive(Debug)]
enum Modal {
    Confirm { prompt: String, action: Action },
    Help,
}

// ── data rows ────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct BuildRow {
    tag: String,
    size: String,
    is_active: bool,
}

#[derive(Debug, Clone)]
struct PresetRow {
    name: String,
    model: String,
    model_ok: bool,
}

#[derive(Debug, Clone, Default)]
struct ServerSnapshot {
    running: bool,
    pid: Option<u32>,
    http_reachable: bool,
    models: Vec<String>,
}

// ── app ───────────────────────────────────────────────────────────────

struct App {
    cfg: ConfigFile,
    panel: Panel,
    modal: Option<Modal>,

    // Data
    builds: Vec<BuildRow>,
    active_build: Option<String>,
    presets: Vec<PresetRow>,
    server: ServerSnapshot,
    log_path: PathBuf,
    log_tail: String,
    logs_follow: bool,
    log_scroll: u16,

    // Selection
    builds_state: ListState,
    presets_state: ListState,

    // UI state
    should_quit: bool,
    status_msg: Option<(String, Instant, StatusKind)>,

    // Action plumbing
    in_flight: Option<(Action, Instant)>,
    action_tx: Sender<ActionResult>,
    action_rx: Receiver<ActionResult>,
}

#[derive(Debug, Clone, Copy)]
enum StatusKind {
    Info,
    Ok,
    Warn,
    Err,
}

impl App {
    fn new(cfg: ConfigFile) -> Self {
        let (action_tx, action_rx) = mpsc::channel();
        let mut app = Self {
            cfg,
            panel: Panel::Builds,
            modal: None,
            builds: Vec::new(),
            active_build: None,
            presets: Vec::new(),
            server: ServerSnapshot::default(),
            log_path: PathBuf::new(),
            log_tail: String::new(),
            logs_follow: true,
            log_scroll: 0,
            builds_state: ListState::default(),
            presets_state: ListState::default(),
            should_quit: false,
            status_msg: None,
            in_flight: None,
            action_tx,
            action_rx,
        };
        app.refresh();
        if !app.builds.is_empty() {
            app.builds_state.select(Some(0));
        }
        if !app.presets.is_empty() {
            app.presets_state.select(Some(0));
        }
        app
    }

    fn run(mut self, terminal: &mut Tui) -> Result<()> {
        let mut last_tick = Instant::now();
        loop {
            terminal.draw(|f| self.ui(f))?;

            let timeout = TICK_RATE.saturating_sub(last_tick.elapsed());
            if event::poll(timeout)? {
                if let Event::Key(k) = event::read()? {
                    if k.kind == KeyEventKind::Press {
                        self.on_key(k);
                    }
                }
            }

            // Drain any completed action results.
            while let Ok(res) = self.action_rx.try_recv() {
                self.apply_action_result(res);
            }

            if last_tick.elapsed() >= TICK_RATE {
                self.refresh();
                last_tick = Instant::now();
            }

            if self.should_quit {
                return Ok(());
            }
        }
    }

    // ── data refresh ────────────────────────────────────────────────

    fn refresh(&mut self) {
        // Builds
        let bm = BuildManager::new(&self.cfg);
        match bm.list_installed() {
            Ok(installed) => {
                self.builds = installed
                    .iter()
                    .map(|b| BuildRow {
                        tag: b.tag.clone(),
                        size: crate::download::human_bytes(bm.size_of(&b.tag)),
                        is_active: self.active_build.as_deref() == Some(&b.tag),
                    })
                    .collect();
            }
            Err(_) => self.builds.clear(),
        }
        if let Ok(s) = State::load(&self.cfg) {
            self.active_build = s.active_tag;
            for b in &mut self.builds {
                b.is_active = self.active_build.as_deref() == Some(&b.tag);
            }
        }
        self.clamp_selection_builds();

        // Presets
        match presets::load_for(&self.cfg) {
            Ok(pf) => {
                self.presets = pf
                    .presets
                    .iter()
                    .map(|p| {
                        let model = p
                            .model_path()
                            .map(|m| m.to_string())
                            .unwrap_or_else(|| "(not set)".to_string());
                        let model_ok = p
                            .model_path()
                            .map(|m| std::path::Path::new(m).is_file())
                            .unwrap_or(false);
                        PresetRow {
                            name: p.name.clone(),
                            model,
                            model_ok,
                        }
                    })
                    .collect();
            }
            Err(_) => self.presets.clear(),
        }
        self.clamp_selection_presets();

        // Server + logs
        let mgr = crate::service::detect();
        self.server.running = mgr.is_running().is_some();
        self.server.pid = mgr.is_running();
        let (out_log, _err_log) = mgr.log_paths();
        self.log_path = out_log;
        if self.logs_follow {
            if let Ok(tail) = tail_file(&self.log_path, LOG_LINES) {
                self.log_tail = tail;
            }
            self.log_scroll = 0;
        }
        let sc = ServerClient::new(&self.cfg.host, self.cfg.port);
        if sc.health() == Some(200) {
            self.server.http_reachable = true;
            if let Ok(models) = sc.models() {
                self.server.models = models;
            } else {
                self.server.models.clear();
            }
        } else {
            self.server.http_reachable = false;
            self.server.models.clear();
        }
    }

    fn clamp_selection_builds(&mut self) {
        if self.builds.is_empty() {
            self.builds_state.select(None);
            return;
        }
        let i = self
            .builds_state
            .selected()
            .unwrap_or(0)
            .min(self.builds.len() - 1);
        self.builds_state.select(Some(i));
    }

    fn clamp_selection_presets(&mut self) {
        if self.presets.is_empty() {
            self.presets_state.select(None);
            return;
        }
        let i = self
            .presets_state
            .selected()
            .unwrap_or(0)
            .min(self.presets.len() - 1);
        self.presets_state.select(Some(i));
    }

    // ── key handling ────────────────────────────────────────────────

    fn on_key(&mut self, k: KeyEvent) {
        // Modal-first: while a modal is open, only modal-specific keys count.
        if let Some(modal) = self.modal.take() {
            match modal {
                Modal::Confirm { prompt, action } => {
                    let (handled, restored) = self.on_confirm_key(k, prompt, action);
                    if !handled {
                        // Unhandled key — put the modal back.
                        self.modal = Some(restored.expect("modal restored"));
                    }
                }
                Modal::Help => {
                    if let Some(next) = self.on_help_key(k) {
                        self.modal = Some(next);
                    }
                }
            }
            return;
        }

        // Global keys.
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                self.should_quit = true;
                return;
            }
            KeyCode::Tab => {
                self.panel = self.panel.next();
                return;
            }
            KeyCode::BackTab => {
                self.panel = self.panel.prev();
                return;
            }
            KeyCode::Char('?') => {
                self.modal = Some(Modal::Help);
                return;
            }
            KeyCode::Char('r') => {
                if self.busy() {
                    self.flash("Another action is in progress…", StatusKind::Warn);
                    return;
                }
                self.refresh();
                self.flash("Refreshed", StatusKind::Info);
                return;
            }
            _ => {}
        }

        // Panel-specific keys.
        match self.panel {
            Panel::Builds => self.on_builds_key(k),
            Panel::Presets => self.on_presets_key(k),
            Panel::Server => self.on_server_key(k),
            Panel::Logs => self.on_logs_key(k),
        }
    }

    fn on_confirm_key(
        &mut self,
        k: KeyEvent,
        prompt: String,
        action: Action,
    ) -> (bool, Option<Modal>) {
        match k.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                self.spawn_action(action);
                (true, None)
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.flash("Cancelled", StatusKind::Info);
                (true, None)
            }
            _ => (false, Some(Modal::Confirm { prompt, action })),
        }
    }

    fn on_help_key(&mut self, k: KeyEvent) -> Option<Modal> {
        match k.code {
            KeyCode::Char('?') | KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => None,
            _ => Some(Modal::Help),
        }
    }

    fn on_builds_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                step_list(&mut self.builds_state, self.builds.len(), true);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                step_list(&mut self.builds_state, self.builds.len(), false);
            }
            KeyCode::Enter => {
                if let Some(tag) = self.selected_build().map(|b| b.tag.clone()) {
                    if Some(&tag) == self.active_build.as_ref() {
                        self.flash(
                            format!("{tag} is already the active build"),
                            StatusKind::Info,
                        );
                        return;
                    }
                    self.spawn_action(Action::SwitchBuild { tag });
                } else {
                    self.flash("No build selected", StatusKind::Warn);
                }
            }
            KeyCode::Char('d') => {
                if let Some(b) = self.selected_build().cloned() {
                    if b.is_active {
                        self.flash(
                            "Refusing to remove the active build. Switch to another first.",
                            StatusKind::Warn,
                        );
                        return;
                    }
                    self.modal = Some(Modal::Confirm {
                        prompt: format!(
                            "Remove build {}? This deletes its directory on disk.",
                            b.tag
                        ),
                        action: Action::RemoveBuild { tag: b.tag },
                    });
                } else {
                    self.flash("No build selected", StatusKind::Warn);
                }
            }
            _ => {}
        }
    }

    fn on_presets_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => {
                step_list(&mut self.presets_state, self.presets.len(), true);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                step_list(&mut self.presets_state, self.presets.len(), false);
            }
            KeyCode::Char('e') => {
                if self.busy() {
                    self.flash("Another action is in progress…", StatusKind::Warn);
                    return;
                }
                // Suspend the TUI, edit, resume, then refresh.
                let cfg = self.cfg.clone();
                self.flash("Editing presets.ini…", StatusKind::Info);
                let res = suspend_for(|| crate::commands::perform_open_presets(&cfg));
                match res {
                    Ok(()) => {
                        self.refresh();
                        self.flash("Presets reloaded", StatusKind::Ok);
                    }
                    Err(e) => self.flash_err(format!("editor: {e}")),
                }
            }
            _ => {}
        }
    }

    fn on_server_key(&mut self, k: KeyEvent) {
        if self.busy() {
            self.flash("Another action is in progress…", StatusKind::Warn);
            return;
        }
        match k.code {
            KeyCode::Char('s') => self.spawn_action(Action::Start),
            KeyCode::Char('x') => self.spawn_action(Action::Stop),
            KeyCode::Char('t') => self.spawn_action(Action::Restart),
            KeyCode::Char('l') => {
                if self.server.running {
                    self.spawn_action(Action::Reload);
                } else {
                    self.flash(
                        "Service is not running — nothing to reload",
                        StatusKind::Warn,
                    );
                }
            }
            _ => {}
        }
    }

    fn on_logs_key(&mut self, k: KeyEvent) {
        match k.code {
            KeyCode::Char('f') => {
                self.logs_follow = !self.logs_follow;
                if self.logs_follow {
                    self.log_scroll = 0;
                    if let Ok(tail) = tail_file(&self.log_path, LOG_LINES) {
                        self.log_tail = tail;
                    }
                    self.flash("Following logs", StatusKind::Info);
                } else {
                    self.flash("Follow off — scroll freely", StatusKind::Info);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.logs_follow = false;
                self.log_scroll = self.log_scroll.saturating_add(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.log_scroll = self.log_scroll.saturating_sub(1);
            }
            KeyCode::End => {
                self.logs_follow = true;
                self.log_scroll = 0;
                if let Ok(tail) = tail_file(&self.log_path, LOG_LINES) {
                    self.log_tail = tail;
                }
            }
            KeyCode::Home => {
                self.logs_follow = false;
                // A very large scroll will be clamped by the renderer.
                self.log_scroll = u16::MAX / 2;
            }
            KeyCode::PageUp => {
                self.logs_follow = false;
                self.log_scroll = self.log_scroll.saturating_add(10);
            }
            KeyCode::PageDown => {
                self.log_scroll = self.log_scroll.saturating_sub(10);
            }
            _ => {}
        }
    }

    // ── actions ─────────────────────────────────────────────────────

    fn busy(&self) -> bool {
        self.in_flight.is_some()
    }

    fn selected_build(&self) -> Option<&BuildRow> {
        let i = self.builds_state.selected()?;
        self.builds.get(i)
    }

    fn selected_preset(&self) -> Option<&PresetRow> {
        let i = self.presets_state.selected()?;
        self.presets.get(i)
    }

    fn spawn_action(&mut self, action: Action) {
        if self.busy() {
            self.flash("Another action is in progress…", StatusKind::Warn);
            return;
        }
        self.flash(action.label(), StatusKind::Info);
        self.in_flight = Some((action.clone(), Instant::now()));
        let cfg = self.cfg.clone();
        let tx = self.action_tx.clone();
        std::thread::spawn(move || {
            let res = run_action(&cfg, action);
            let _ = tx.send(res);
        });
    }

    fn apply_action_result(&mut self, res: ActionResult) {
        self.in_flight = None;
        match res {
            ActionResult::Ok(msg) => {
                self.refresh();
                self.flash(msg, StatusKind::Ok);
            }
            ActionResult::Err(msg) => {
                self.refresh();
                self.flash_err(msg);
            }
        }
    }

    // ── status / flashes ────────────────────────────────────────────

    fn flash(&mut self, msg: impl Into<String>, kind: StatusKind) {
        self.status_msg = Some((msg.into(), Instant::now(), kind));
    }

    fn flash_err(&mut self, msg: impl Into<String>) {
        self.status_msg = Some((msg.into(), Instant::now(), StatusKind::Err));
    }

    fn current_status(&self) -> Option<&(String, Instant, StatusKind)> {
        match &self.status_msg {
            Some(t) if t.1.elapsed() < FLASH_DURATION => Some(t),
            _ => None,
        }
    }

    // ── rendering ───────────────────────────────────────────────────

    fn ui(&mut self, f: &mut ratatui::Frame) {
        let area = f.area();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3), // header
                Constraint::Min(5),    // body
                Constraint::Length(3), // footer
            ])
            .split(area);

        self.draw_header(f, chunks[0]);
        self.draw_body(f, chunks[1]);
        self.draw_footer(f, chunks[2]);

        if let Some(modal) = &self.modal {
            match modal {
                Modal::Confirm { prompt, action } => {
                    draw_confirm_modal(f, area, prompt, action);
                }
                Modal::Help => {
                    draw_help_modal(f, area);
                }
            }
        }
    }

    fn draw_header(&self, f: &mut ratatui::Frame, area: Rect) {
        let active = self.active_build.as_deref().unwrap_or("(none)");
        let server_state = if self.server.running {
            if self.server.http_reachable {
                Span::styled("● running", Style::default().fg(Color::Green))
            } else {
                Span::styled("● starting", Style::default().fg(Color::Yellow))
            }
        } else {
            Span::styled("○ stopped", Style::default().fg(Color::Red))
        };
        let busy_indicator = if self.busy() {
            Span::styled("  ⋯ working", Style::default().fg(Color::Yellow))
        } else {
            Span::raw("")
        };
        let line = Line::from(vec![
            Span::styled(
                "llamacpp-manager ",
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("│ "),
            Span::raw("build: "),
            Span::styled(
                active,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  │  server: "),
            server_state,
            busy_indicator,
            Span::raw(format!("  │  {}:{}", self.cfg.host, self.cfg.port)),
        ]);
        let p = Paragraph::new(line).block(Block::default().borders(Borders::BOTTOM));
        f.render_widget(p, area);
    }

    fn draw_body(&mut self, f: &mut ratatui::Frame, area: Rect) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(14), Constraint::Min(40)])
            .split(area);

        // Left nav.
        let nav_items: Vec<ListItem> = [Panel::Builds, Panel::Presets, Panel::Server, Panel::Logs]
            .iter()
            .map(|p| {
                let style = if *p == self.panel {
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                let tag = match p {
                    Panel::Builds if self.builds.is_empty() => " ·",
                    Panel::Presets if self.presets.is_empty() => " ·",
                    _ => "",
                };
                ListItem::new(Line::from(Span::styled(
                    format!(" {}{tag}", p.title()),
                    style,
                )))
            })
            .collect();
        let nav =
            List::new(nav_items).block(Block::default().borders(Borders::ALL).title(" Panels "));
        f.render_widget(nav, cols[0]);

        // Right side.
        let right = cols[1];
        match self.panel {
            Panel::Builds => self.draw_builds(f, right),
            Panel::Presets => self.draw_presets(f, right),
            Panel::Server => self.draw_server(f, right),
            Panel::Logs => self.draw_logs(f, right),
        }
    }

    fn draw_builds(&mut self, f: &mut ratatui::Frame, area: Rect) {
        if self.builds.is_empty() {
            let p = Paragraph::new(vec![
                Line::from(Span::styled(
                    "  No builds installed.",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Run `llamacpp-manager update` outside the TUI",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::from(Span::styled(
                    "  to fetch the latest release, then come back here.",
                    Style::default().fg(Color::DarkGray),
                )),
            ])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Installed builds "),
            );
            f.render_widget(p, area);
            return;
        }
        let items: Vec<ListItem> = self
            .builds
            .iter()
            .map(|b| {
                let marker = if b.is_active { "▶ " } else { "  " };
                let style = if b.is_active {
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled(marker, style),
                    Span::styled(&b.tag, style),
                    Span::raw("  "),
                    Span::styled(
                        format!("({})", b.size),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Installed builds "),
            )
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("» ");
        f.render_stateful_widget(list, area, &mut self.builds_state);
    }

    fn draw_presets(&mut self, f: &mut ratatui::Frame, area: Rect) {
        if self.presets.is_empty() {
            let p = Paragraph::new(vec![
                Line::from(Span::styled(
                    "  No presets defined.",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  Run `llamacpp-manager preset add` outside the TUI",
                    Style::default().fg(Color::DarkGray),
                )),
                Line::from(Span::styled(
                    "  to create your first preset, then press [r] here.",
                    Style::default().fg(Color::DarkGray),
                )),
            ])
            .block(Block::default().borders(Borders::ALL).title(" Presets "));
            f.render_widget(p, area);
            return;
        }
        let items: Vec<ListItem> = self
            .presets
            .iter()
            .map(|p| {
                let mark = if p.model_ok { "✔" } else { "✖" };
                let color = if p.model_ok { Color::Green } else { Color::Red };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{mark} "), Style::default().fg(color)),
                    Span::styled(&p.name, Style::default().add_modifier(Modifier::BOLD)),
                    Span::raw("  "),
                    Span::styled(&p.model, Style::default().fg(Color::DarkGray)),
                ]))
            })
            .collect();
        let list = List::new(items)
            .block(Block::default().borders(Borders::ALL).title(" Presets "))
            .highlight_style(
                Style::default()
                    .bg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("» ");
        f.render_stateful_widget(list, area, &mut self.presets_state);
    }

    fn draw_server(&self, f: &mut ratatui::Frame, area: Rect) {
        let mut lines: Vec<Line> = Vec::new();
        let state_label = if self.server.running {
            if self.server.http_reachable {
                "RUNNING"
            } else {
                "STARTING"
            }
        } else {
            "STOPPED"
        };
        let state_color = if self.server.running {
            Color::Green
        } else {
            Color::Red
        };
        lines.push(Line::from(vec![
            Span::raw("Status:  "),
            Span::styled(
                state_label,
                Style::default()
                    .fg(state_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        if let Some(pid) = self.server.pid {
            lines.push(Line::from(format!("PID:     {pid}")));
        }
        lines.push(Line::from(format!("Host:    {}", self.cfg.host)));
        lines.push(Line::from(format!("Port:    {}", self.cfg.port)));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Loaded models:",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        if self.server.models.is_empty() {
            lines.push(Line::from(Span::styled(
                "  (none — server still loading or no preset selected)",
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            for m in &self.server.models {
                lines.push(Line::from(format!("  • {m}")));
            }
        }
        if !self.server.running {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Press [s] to start, [t] to start fresh.",
                Style::default().fg(Color::DarkGray),
            )));
        }
        let p = Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title(" Server "))
            .wrap(Wrap { trim: false });
        f.render_widget(p, area);
    }

    fn draw_logs(&self, f: &mut ratatui::Frame, area: Rect) {
        let total_lines = self.log_tail.lines().count();
        let visible_h = area.height.saturating_sub(2) as usize; // minus borders
        let max_scroll = total_lines.saturating_sub(visible_h) as u16;
        let scroll = self.log_scroll.min(max_scroll);

        // When following, `scroll` is forced to 0 (bottom). When not following,
        // `scroll` is measured from the bottom — i.e. lines to skip from the
        // end. We render by skipping the last `scroll` lines.
        let rendered: String = if scroll == 0 {
            self.log_tail.clone()
        } else {
            let lines: Vec<&str> = self.log_tail.lines().collect();
            let keep = lines.len().saturating_sub(scroll as usize);
            lines[..keep].join("\n")
        };

        // Build the block title as a single Line with multiple Spans.
        let mut title_spans: Vec<Span> =
            vec![Span::raw(format!(" Logs · {} ", self.log_path.display()))];
        if self.logs_follow {
            title_spans.push(Span::styled(" [FOLLOW]", Style::default().fg(Color::Green)));
        }
        if self.logs_follow {
            title_spans.push(Span::styled(" ▼ live", Style::default().fg(Color::Green)));
        } else if scroll > 0 {
            title_spans.push(Span::styled(
                format!(" ▲ -{} lines", scroll),
                Style::default().fg(Color::Yellow),
            ));
        }

        let p = Paragraph::new(rendered)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(Line::from(title_spans)),
            )
            .wrap(Wrap { trim: false });
        f.render_widget(p, area);
    }

    fn draw_footer(&self, f: &mut ratatui::Frame, area: Rect) {
        // Status message takes precedence; otherwise show panel hints.
        let (text, color) = match self.current_status() {
            Some((msg, _, kind)) => {
                let c = match kind {
                    StatusKind::Info => Color::Cyan,
                    StatusKind::Ok => Color::Green,
                    StatusKind::Warn => Color::Yellow,
                    StatusKind::Err => Color::Red,
                };
                (msg.clone(), c)
            }
            None => (
                self.panel.hints(self.server.running).to_string(),
                Color::DarkGray,
            ),
        };
        let p = Paragraph::new(Line::from(Span::styled(text, Style::default().fg(color))))
            .block(Block::default().borders(Borders::TOP));
        f.render_widget(p, area);
    }
}

// ── modals ───────────────────────────────────────────────────────────

fn draw_confirm_modal(f: &mut ratatui::Frame, area: Rect, prompt: &str, action: &Action) {
    let popup = centered_rect(60, 30, area);
    f.render_widget(Clear, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(Span::styled(
            " Confirm ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::default().fg(Color::Yellow));
    let inner = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Min(2),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(popup);
    f.render_widget(block, popup);

    let prompt_p = Paragraph::new(prompt)
        .wrap(Wrap { trim: false })
        .style(Style::default());
    f.render_widget(prompt_p, inner[0]);

    let action_p = Paragraph::new(Line::from(Span::styled(
        format!("Action: {}", action.label()),
        Style::default().fg(Color::DarkGray),
    )));
    f.render_widget(action_p, inner[1]);

    let help = Paragraph::new(Line::from(vec![
        Span::styled(
            "[y]",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" confirm  "),
        Span::styled(
            "[n/Esc]",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" cancel"),
    ]));
    f.render_widget(help, inner[2]);
}

fn draw_help_modal(f: &mut ratatui::Frame, area: Rect) {
    let popup = centered_rect(70, 70, area);
    f.render_widget(Clear, popup);
    let block = Block::default().borders(Borders::ALL).title(Span::styled(
        " Help ",
        Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD),
    ));
    f.render_widget(block, popup);

    let rows: Vec<Line> = vec![
        Line::from(Span::styled(
            "Global",
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Cyan),
        )),
        Line::from("  Tab / Shift+Tab   switch panels"),
        Line::from("  r                refresh data"),
        Line::from("  ?                this help"),
        Line::from("  q / Esc / Ctrl-C quit"),
        Line::from(""),
        Line::from(Span::styled(
            "Builds",
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Cyan),
        )),
        Line::from("  ↑/↓ or j/k       move selection"),
        Line::from("  Enter            switch the service to the selected build"),
        Line::from("  d                remove the selected build (asks first)"),
        Line::from(""),
        Line::from(Span::styled(
            "Presets",
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Cyan),
        )),
        Line::from("  e                open presets.ini in $EDITOR (TUI suspends)"),
        Line::from(""),
        Line::from(Span::styled(
            "Server",
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Cyan),
        )),
        Line::from("  s                start the service"),
        Line::from("  x                stop the service"),
        Line::from("  t                restart the service"),
        Line::from("  l                reload the unit file and restart"),
        Line::from(""),
        Line::from(Span::styled(
            "Logs",
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Cyan),
        )),
        Line::from("  f                toggle follow mode"),
        Line::from("  ↑/↓ or j/k       scroll one line"),
        Line::from("  PgUp / PgDn      scroll 10 lines"),
        Line::from("  Home / End       jump to top / bottom"),
        Line::from(""),
        Line::from(Span::styled(
            "Press ? or Esc to close.",
            Style::default().fg(Color::DarkGray),
        )),
    ];
    let p = Paragraph::new(rows).wrap(Wrap { trim: false });
    f.render_widget(p, popup);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_y = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area)[1];
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_y)[1]
}

// ── background action runner ─────────────────────────────────────────

fn run_action(cfg: &ConfigFile, action: Action) -> ActionResult {
    let res = match action {
        Action::SwitchBuild { tag } => {
            crate::commands::perform_switch_build(cfg, &tag).map(|t| format!("Switched to {t}"))
        }
        Action::RemoveBuild { tag } => crate::commands::perform_remove_build(cfg, &tag, true),
        Action::Start => crate::commands::perform_start(cfg).map(|_| "Started".to_string()),
        Action::Stop => crate::commands::perform_stop().map(|_| "Stopped".to_string()),
        Action::Restart => crate::commands::perform_restart(cfg).map(|_| "Restarted".to_string()),
        Action::Reload => crate::commands::perform_reload().map(|_| "Reloaded".to_string()),
    };
    match res {
        Ok(msg) => ActionResult::Ok(msg),
        Err(e) => ActionResult::Err(format!("{e}")),
    }
}

// ── helpers ──────────────────────────────────────────────────────────

fn step_list(state: &mut ListState, len: usize, forward: bool) {
    if len == 0 {
        return;
    }
    let i = match state.selected() {
        Some(i) if forward => (i + 1) % len,
        Some(i) => (i + len - 1) % len,
        None => 0,
    };
    state.select(Some(i));
}

fn tail_file(p: &PathBuf, n: usize) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.len().saturating_sub(n);
    Ok(lines[start..].join("\n"))
}

// ── tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_next_wraps() {
        assert_eq!(Panel::Builds.next(), Panel::Presets);
        assert_eq!(Panel::Presets.next(), Panel::Server);
        assert_eq!(Panel::Server.next(), Panel::Logs);
        assert_eq!(Panel::Logs.next(), Panel::Builds);
    }

    #[test]
    fn panel_prev_wraps() {
        assert_eq!(Panel::Builds.prev(), Panel::Logs);
        assert_eq!(Panel::Presets.prev(), Panel::Builds);
        assert_eq!(Panel::Server.prev(), Panel::Presets);
        assert_eq!(Panel::Logs.prev(), Panel::Server);
    }

    #[test]
    fn step_list_wraps_and_clamps() {
        let mut s = ListState::default();
        // Empty list: no-op.
        step_list(&mut s, 0, true);
        assert_eq!(s.selected(), None);

        // First call with a non-empty list starts at 0.
        s.select(None);
        step_list(&mut s, 3, true);
        assert_eq!(s.selected(), Some(0));

        // Forward wrap.
        s.select(Some(2));
        step_list(&mut s, 3, true);
        assert_eq!(s.selected(), Some(0));

        // Backward wrap.
        s.select(Some(0));
        step_list(&mut s, 3, false);
        assert_eq!(s.selected(), Some(2));
    }

    #[test]
    fn tail_file_keeps_last_n_lines() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("log.txt");
        std::fs::write(&p, "a\nb\nc\nd\ne\n").unwrap();
        let t = tail_file(&p, 3).unwrap();
        assert_eq!(t, "c\nd\ne");
    }

    #[test]
    fn action_label_is_human_readable() {
        assert_eq!(Action::Start.label(), "Starting service…");
        assert_eq!(Action::Stop.label(), "Stopping service…");
        assert_eq!(
            Action::SwitchBuild {
                tag: "b9484".into()
            }
            .label(),
            "Switching to b9484…"
        );
    }
}
