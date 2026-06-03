//! Configuration and path resolution.
//!
//! All paths are derived from a single root (`LLAMA_HOME` or platform default).
//! The tool also auto-detects a legacy `~/custom-llama` install so users coming
//! from the old bash script don't have to migrate by hand.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Persisted, editable config (TOML).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConfigFile {
    /// Root directory that contains `builds/`, `state/`, `presets/`, `logs/`.
    pub home: PathBuf,
    /// Default host the server binds to.
    pub host: String,
    /// Default port.
    pub port: u16,
    /// Path to presets.ini (relative to `home` is allowed; expanded at read).
    pub presets_file: PathBuf,
    /// Default models directory used by preset templates and the doctor.
    pub models_dir: PathBuf,
    /// If true, switch/builds commands auto-restart the service.
    pub auto_restart: bool,
    /// Number of historical builds to keep when `clean` is invoked.
    pub keep_builds: usize,
}

impl Default for ConfigFile {
    fn default() -> Self {
        let home = default_home();
        let models_dir = directories::UserDirs::new()
            .map(|u| u.home_dir().join("models"))
            .unwrap_or_else(|| home.join("models"));
        Self {
            home,
            host: "0.0.0.0".to_string(),
            port: 8080,
            presets_file: PathBuf::from("presets/presets.ini"),
            models_dir,
            auto_restart: true,
            keep_builds: 3,
        }
    }
}

impl ConfigFile {
    /// Read the config from `home/config.toml`, or return defaults.
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("config.toml");
        if !path.exists() {
            // Try to migrate from the legacy bash-script state file next to the
            // current working directory or under $HOME/models.
            let mut cfg = Self::default();
            if let Some(legacy) = detect_legacy_home() {
                if legacy != cfg.home {
                    // Don't overwrite if user explicitly set LLAMA_HOME; the
                    // detect helper already took precedence below.
                }
                if let Some(p) = detect_legacy_presets() {
                    cfg.presets_file = p;
                }
            }
            return Ok(cfg);
        }
        let txt = std::fs::read_to_string(&path)?;
        let cfg: Self =
            toml::from_str(&txt).map_err(|e| Error::config(format!("parsing config.toml: {e}")))?;
        Ok(cfg)
    }

    /// Persist to `home/config.toml`.
    pub fn save(&self) -> Result<()> {
        let path = self.home.join("config.toml");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let txt = toml::to_string_pretty(self)
            .map_err(|e| Error::config(format!("serializing config: {e}")))?;
        std::fs::write(&path, txt)?;
        Ok(())
    }

    /// Path for state JSON (active build info).
    pub fn state_path(&self) -> PathBuf {
        self.home.join("state").join("active.json")
    }
    /// Path for installs. If the home is the legacy `~/custom-llama` (which
    /// holds builds at the root), we return the home itself.
    pub fn builds_dir(&self) -> PathBuf {
        if self.is_legacy_layout() {
            self.home.clone()
        } else {
            self.home.join("builds")
        }
    }

    fn is_legacy_layout(&self) -> bool {
        // Legacy layout = home contains at least one `llama-<tag>/llama-server`
        // directly under it. The new layout keeps builds under `builds/`.
        let Ok(entries) = std::fs::read_dir(&self.home) else {
            return false;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("llama-") {
                continue;
            }
            if e.path().join("llama-server").is_file() {
                return true;
            }
        }
        false
    }
    /// Path for a specific installed build.
    pub fn build_dir(&self, tag: &str) -> PathBuf {
        self.builds_dir().join(format!("llama-{}", tag))
    }
    /// Path for a specific installed build's server binary.
    pub fn build_binary(&self, tag: &str) -> PathBuf {
        self.build_dir(tag).join("llama-server")
    }
    /// Resolved presets file path.
    pub fn presets_path(&self) -> PathBuf {
        if self.presets_file.is_absolute() {
            self.presets_file.clone()
        } else {
            self.home.join(&self.presets_file)
        }
    }
    /// Logs directory.
    pub fn logs_dir(&self) -> PathBuf {
        self.home.join("logs")
    }
    /// Ensures home, builds, state, logs, presets dirs exist.
    pub fn ensure_layout(&self) -> Result<()> {
        for d in [
            &self.home,
            &self.builds_dir(),
            &self
                .state_path()
                .parent()
                .unwrap_or(&self.home)
                .to_path_buf(),
            &self.logs_dir(),
            &self
                .presets_path()
                .parent()
                .unwrap_or(&self.home)
                .to_path_buf(),
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}

/// Resolve the home directory using this priority:
/// 1. `LLAMA_HOME` env var
/// 2. Existing legacy `~/custom-llama` (auto-migrate friendliness)
/// 3. XDG-aware default under the user's data dir
pub fn default_home() -> PathBuf {
    if let Ok(p) = std::env::var("LLAMA_HOME") {
        return expand_tilde(&p);
    }
    if let Some(legacy) = detect_legacy_home() {
        return legacy;
    }
    if cfg!(target_os = "macos") {
        directories::ProjectDirs::from("com", "iamhsouna", "llamacpp-manager")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| {
                directories::UserDirs::new()
                    .map(|u| {
                        u.home_dir()
                            .join("Library/Application Support/llamacpp-manager")
                    })
                    .unwrap_or_else(|| PathBuf::from("~/.llamacpp-manager"))
            })
    } else {
        directories::ProjectDirs::from("com", "iamhsouna", "llamacpp-manager")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| {
                std::env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .or_else(|| {
                        directories::UserDirs::new().map(|u| u.home_dir().join(".local/share"))
                    })
                    .map(|p| p.join("llamacpp-manager"))
                    .unwrap_or_else(|| PathBuf::from("~/.llamacpp-manager"))
            })
    }
}

/// Return the path to `~/custom-llama` if it exists and looks like a llama build root.
pub fn detect_legacy_home() -> Option<PathBuf> {
    let legacy = directories::UserDirs::new()?
        .home_dir()
        .join("custom-llama");
    if legacy.is_dir() {
        // Heuristic: at least one `llama-*` subdir.
        let entries = std::fs::read_dir(&legacy).ok()?;
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with("llama-") {
                return Some(legacy);
            }
        }
    }
    None
}

/// Find a `presets.ini` that the old bash script may have created.
pub fn detect_legacy_presets() -> Option<PathBuf> {
    // 1) CWD/.llama-state sibling presets.ini (old layout put it next to llama.sh)
    if let Ok(cwd) = std::env::current_dir() {
        let cand = cwd.join("presets.ini");
        if cand.is_file() {
            return Some(cand);
        }
    }
    // 2) ~/models/presets.ini (matches the current user's setup)
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        let cand = home.join("models").join("presets.ini");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Expand a leading `~` to `$HOME`.
pub fn expand_tilde(p: &str) -> PathBuf {
    if let Some(stripped) = p.strip_prefix("~/") {
        if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
            return home.join(stripped);
        }
    } else if p == "~" {
        if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
            return home;
        }
    }
    PathBuf::from(p)
}

/// Locate and load config (creates it on first run).
pub fn load() -> Result<ConfigFile> {
    let home = default_home();
    std::fs::create_dir_all(&home)?;
    let mut cfg = ConfigFile::load(&home)?;
    if cfg.home != home {
        cfg.home = home;
    }
    if !cfg.home.join("config.toml").exists() {
        cfg.save()?;
    }
    cfg.ensure_layout()?;
    // One-shot legacy import: bring the bash script's active build forward.
    let state_path = cfg.state_path();
    if !state_path.exists() {
        let _ = crate::state::State::import_legacy(&cfg)?;
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_home_is_absolute() {
        let h = default_home();
        assert!(h.is_absolute(), "default home should be absolute: {h:?}");
    }

    #[test]
    fn expand_tilde_works() {
        let p = expand_tilde("~/foo/bar");
        assert!(p.is_absolute());
        assert!(p.ends_with("foo/bar"));
    }

    #[test]
    fn build_paths_under_home() {
        let cfg = ConfigFile {
            home: PathBuf::from("/tmp/llamacpp-manager-test"),
            ..ConfigFile::default()
        };
        assert_eq!(
            cfg.build_dir("b1234"),
            PathBuf::from("/tmp/llamacpp-manager-test/builds/llama-b1234")
        );
        assert_eq!(
            cfg.build_binary("b1234"),
            PathBuf::from("/tmp/llamacpp-manager-test/builds/llama-b1234/llama-server")
        );
    }
}
