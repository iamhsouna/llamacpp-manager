//! Service abstraction: launchd (macOS) and systemd --user (Linux).
//!
//! The `ServiceManager` trait is the only thing commands touch. Concrete
//! backends know how to install (write) their unit file, load/unload it, and
//! query its state.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};

pub const LABEL: &str = "com.llamacpp.server";
pub const UNIT_NAME: &str = "llamacpp.service";

fn shell_quote(s: &str) -> String {
    shell_words::quote(s).into_owned()
}

/// Inputs for generating a service unit.
#[derive(Debug, Clone)]
pub struct UnitSpec<'a> {
    pub binary: &'a Path,
    pub args: &'a [String],
    pub working_dir: Option<&'a Path>,
    pub env: &'a [(String, String)],
    pub stdout_log: &'a Path,
    pub stderr_log: &'a Path,
}

/// Pick the right backend for this OS.
pub fn detect() -> Box<dyn ServiceManager> {
    #[cfg(target_os = "macos")]
    {
        Box::new(LaunchdService::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(SystemdUserService::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        compile_error!("unsupported platform");
    }
}

pub trait ServiceManager {
    fn backend_name(&self) -> &'static str;
    fn label(&self) -> &str;
    fn unit_path(&self) -> PathBuf;
    fn log_paths(&self) -> (PathBuf, PathBuf);
    /// (Re)write the unit file to disk so it points at `spec`.
    fn write_unit(&self, spec: &UnitSpec) -> Result<()>;
    /// Remove the unit file from disk.
    fn remove_unit(&self) -> Result<()>;
    /// Whether the unit is currently registered with the service supervisor.
    fn is_loaded(&self) -> bool;
    /// Whether the supervised process is running. Returns the PID when known.
    fn is_running(&self) -> Option<u32>;
    /// Start the service. Loads the unit if needed.
    fn start(&self) -> Result<()>;
    /// Stop the service. Unloads the unit if it supports it.
    fn stop(&self) -> Result<()>;
    /// Restart: stop (best-effort) then start.
    fn restart(&self) -> Result<()>;
    /// Reload config without dropping the supervised process where possible.
    fn reload(&self) -> Result<()>;
}

fn run(cmd: &mut Command, context: &str) -> Result<()> {
    let status = cmd.status()?;
    if !status.success() {
        return Err(Error::service(format!(
            "{context} failed (exit {})",
            status.code().unwrap_or(-1)
        )));
    }
    Ok(())
}

// ──────────────────────────────────────────────
//  launchd backend (macOS)
// ──────────────────────────────────────────────
#[cfg(target_os = "macos")]
pub struct LaunchdService {
    unit_path: PathBuf,
    stdout_log: PathBuf,
    stderr_log: PathBuf,
}

#[cfg(target_os = "macos")]
impl LaunchdService {
    pub fn new() -> Self {
        let home = directories::UserDirs::new()
            .map(|u| u.home_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let agents = home.join("Library").join("LaunchAgents");
        let logs = home.join("Library").join("Logs");
        let _ = std::fs::create_dir_all(&agents);
        let _ = std::fs::create_dir_all(&logs);
        Self {
            unit_path: agents.join(format!("{LABEL}.plist")),
            stdout_log: logs.join("llamacpp.log"),
            stderr_log: logs.join("llamacpp.err"),
        }
    }
}

#[cfg(target_os = "macos")]
impl ServiceManager for LaunchdService {
    fn backend_name(&self) -> &'static str {
        "launchd"
    }
    fn label(&self) -> &str {
        LABEL
    }
    fn unit_path(&self) -> PathBuf {
        self.unit_path.clone()
    }
    fn log_paths(&self) -> (PathBuf, PathBuf) {
        (self.stdout_log.clone(), self.stderr_log.clone())
    }

    fn write_unit(&self, spec: &UnitSpec) -> Result<()> {
        let mut args_xml = String::new();
        args_xml.push_str(&format!(
            "        <string>{}</string>\n",
            xml_escape(&spec.binary.display().to_string())
        ));
        for a in spec.args {
            args_xml.push_str(&format!("        <string>{}</string>\n", xml_escape(a)));
        }
        let env_xml = if spec.env.is_empty() {
            String::new()
        } else {
            let mut s = String::from("    <key>EnvironmentVariables</key>\n    <dict>\n");
            for (k, v) in spec.env {
                s.push_str(&format!(
                    "        <key>{}</key>\n        <string>{}</string>\n",
                    xml_escape(k),
                    xml_escape(v)
                ));
            }
            s.push_str("    </dict>\n");
            s
        };
        let workdir_xml = match spec.working_dir {
            Some(d) => format!(
                "    <key>WorkingDirectory</key>\n    <string>{}</string>\n",
                xml_escape(&d.display().to_string())
            ),
            None => String::new(),
        };
        let body = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
{args}    </array>
{workdir}{env}    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>{out}</string>
    <key>StandardErrorPath</key>
    <string>{err}</string>
</dict>
</plist>
"#,
            label = xml_escape(LABEL),
            args = args_xml,
            workdir = workdir_xml,
            env = env_xml,
            out = xml_escape(&spec.stdout_log.display().to_string()),
            err = xml_escape(&spec.stderr_log.display().to_string()),
        );
        if let Some(parent) = self.unit_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.unit_path, body)?;
        Ok(())
    }

    fn remove_unit(&self) -> Result<()> {
        if self.unit_path.is_file() {
            std::fs::remove_file(&self.unit_path)?;
        }
        Ok(())
    }

    fn is_loaded(&self) -> bool {
        let Ok(out) = Command::new("launchctl").arg("list").output() else {
            return false;
        };
        let s = String::from_utf8_lossy(&out.stdout);
        s.lines()
            .any(|l| l.split_whitespace().nth(2) == Some(LABEL))
    }

    fn is_running(&self) -> Option<u32> {
        let out = Command::new("launchctl").arg("list").output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        for line in s.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3 && cols[2] == LABEL {
                if let Ok(pid) = cols[0].parse::<i32>() {
                    if pid > 0 {
                        return Some(pid as u32);
                    }
                }
                return None;
            }
        }
        None
    }

    fn start(&self) -> Result<()> {
        if self.is_loaded() {
            // already loaded, kick it
            let mut cmd = Command::new("launchctl");
            cmd.arg("kickstart").arg(format!("gui/{}/{}", uid(), LABEL));
            run(&mut cmd, "launchctl kickstart")?;
        } else {
            let mut cmd = Command::new("launchctl");
            cmd.arg("load").arg(&self.unit_path);
            run(&mut cmd, "launchctl load")?;
        }
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        if self.is_loaded() {
            let mut cmd = Command::new("launchctl");
            cmd.arg("unload").arg(&self.unit_path);
            run(&mut cmd, "launchctl unload")?;
        }
        Ok(())
    }

    fn restart(&self) -> Result<()> {
        let _ = self.stop();
        // Give the OS a moment to release ports.
        std::thread::sleep(std::time::Duration::from_millis(800));
        self.start()
    }

    fn reload(&self) -> Result<()> {
        // launchd doesn't have a "reload config" — unload/load is the
        // canonical way. KeepAlive ensures it comes back.
        self.restart()
    }
}

#[cfg(target_os = "macos")]
fn uid() -> u32 {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

// ──────────────────────────────────────────────
//  systemd --user backend (Linux)
// ──────────────────────────────────────────────
#[cfg(target_os = "linux")]
pub struct SystemdUserService {
    unit_path: PathBuf,
    stdout_log: PathBuf,
    stderr_log: PathBuf,
}

#[cfg(target_os = "linux")]
impl SystemdUserService {
    pub fn new() -> Self {
        // XDG_CONFIG_HOME/base, with $HOME fallback
        let home = directories::UserDirs::new()
            .map(|u| u.home_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let xdg_config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let xdg_data = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let unit_dir = xdg_config.join("systemd").join("user");
        let log_dir = xdg_data.join("llama").join("logs");
        let _ = std::fs::create_dir_all(&unit_dir);
        let _ = std::fs::create_dir_all(&log_dir);
        Self {
            unit_path: unit_dir.join(UNIT_NAME),
            stdout_log: log_dir.join("llamacpp.log"),
            stderr_log: log_dir.join("llamacpp.err"),
        }
    }

    fn systemctl(&self) -> Command {
        let mut c = Command::new("systemctl");
        c.arg("--user");
        c
    }
}

#[cfg(target_os = "linux")]
impl ServiceManager for SystemdUserService {
    fn backend_name(&self) -> &'static str {
        "systemd --user"
    }
    fn label(&self) -> &str {
        UNIT_NAME
    }
    fn unit_path(&self) -> PathBuf {
        self.unit_path.clone()
    }
    fn log_paths(&self) -> (PathBuf, PathBuf) {
        (self.stdout_log.clone(), self.stderr_log.clone())
    }

    fn write_unit(&self, spec: &UnitSpec) -> Result<()> {
        let mut exec = format!("{}", spec.binary.display());
        for a in spec.args {
            exec.push(' ');
            exec.push_str(&shell_quote(a));
        }
        let mut env_lines = String::new();
        for (k, v) in spec.env {
            env_lines.push_str(&format!("Environment=\"{}={}\"\n", k, v));
        }
        let workdir_line = match spec.working_dir {
            Some(d) => format!("WorkingDirectory={}\n", d.display()),
            None => String::new(),
        };
        let body = format!(
            r#"[Unit]
Description=llama.cpp server (managed by llamacpp-manager)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
{workdir}ExecStart={exec}
Restart=always
RestartSec=2
StandardOutput=append:{out}
StandardError=append:{err}
{env}
[Install]
WantedBy=default.target
"#,
            workdir = workdir_line,
            exec = exec,
            env = env_lines,
            out = spec.stdout_log.display(),
            err = spec.stderr_log.display(),
        );
        if let Some(parent) = self.unit_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.unit_path, body)?;
        Ok(())
    }

    fn remove_unit(&self) -> Result<()> {
        let _ = self.stop();
        if self.unit_path.is_file() {
            std::fs::remove_file(&self.unit_path)?;
        }
        Ok(())
    }

    fn is_loaded(&self) -> bool {
        Command::new("systemctl")
            .args(["--user", "list-unit-files", UNIT_NAME, "--no-legend"])
            .output()
            .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
            .unwrap_or(false)
    }

    fn is_running(&self) -> Option<u32> {
        let out = Command::new("systemctl")
            .args([
                "--user",
                "show",
                UNIT_NAME,
                "--property=MainPID",
                "--no-pager",
                "--value",
            ])
            .output()
            .ok()?;
        let pid = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u32>()
            .ok()?;
        if pid == 0 {
            None
        } else {
            Some(pid)
        }
    }

    fn start(&self) -> Result<()> {
        let mut cmd = self.systemctl();
        cmd.args(["daemon-reload"]);
        run(&mut cmd, "systemctl daemon-reload")?;
        let mut cmd = self.systemctl();
        cmd.args(["enable", "--now", UNIT_NAME]);
        run(&mut cmd, "systemctl enable --now")?;
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        let mut cmd = self.systemctl();
        cmd.args(["disable", "--now", UNIT_NAME]);
        run(&mut cmd, "systemctl disable --now")?;
        Ok(())
    }

    fn restart(&self) -> Result<()> {
        let mut cmd = self.systemctl();
        cmd.args(["daemon-reload"]);
        run(&mut cmd, "systemctl daemon-reload")?;
        let mut cmd = self.systemctl();
        cmd.args(["restart", UNIT_NAME]);
        run(&mut cmd, "systemctl restart")?;
        Ok(())
    }

    fn reload(&self) -> Result<()> {
        let mut cmd = self.systemctl();
        cmd.args(["daemon-reload"]);
        run(&mut cmd, "systemctl daemon-reload")?;
        let mut cmd = self.systemctl();
        cmd.args(["reload-or-restart", UNIT_NAME]);
        run(&mut cmd, "systemctl reload-or-restart")?;
        Ok(())
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escape_handles_specials() {
        assert_eq!(xml_escape("a&b<c>"), "a&amp;b&lt;c&gt;");
        assert_eq!(xml_escape(r#"he said "hi""#), "he said &quot;hi&quot;");
    }

    #[test]
    fn shell_quote_handles_spaces() {
        assert_eq!(shell_quote("hello world"), "'hello world'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }
}
