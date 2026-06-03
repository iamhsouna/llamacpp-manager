//! Persisted state: which build is active and where its binary lives.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::ConfigFile;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct State {
    /// Tag of the active build (e.g. `b9484`). None on first run.
    pub active_tag: Option<String>,
    /// Absolute path to the active `llama-server` binary.
    pub active_binary: Option<PathBuf>,
    /// Last time we wrote this state, RFC3339.
    pub updated_at: Option<String>,
}

impl State {
    pub fn load(cfg: &ConfigFile) -> Result<Self> {
        let path = cfg.state_path();
        if !path.exists() {
            return Ok(Self::default());
        }
        let txt = std::fs::read_to_string(&path)?;
        let s: Self = serde_json::from_str(&txt)
            .map_err(|e| Error::config(format!("parsing active state: {e}")))?;
        Ok(s)
    }

    pub fn save(&self, cfg: &ConfigFile) -> Result<()> {
        let path = cfg.state_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut s = self.clone();
        s.updated_at = Some(now_rfc3339());
        let txt = serde_json::to_string_pretty(&s)
            .map_err(|e| Error::config(format!("serializing state: {e}")))?;
        // atomic write: tmp then rename
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, txt)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Try to read the legacy bash script's `.llama-state` (KEY=VALUE format).
    /// If found and the new state file is absent, persist the imported state
    /// so subsequent calls see it.
    pub fn import_legacy(cfg: &ConfigFile) -> Result<Option<Self>> {
        // CWD and ~/models
        let candidates = legacy_state_candidates();
        for cand in candidates {
            if !cand.is_file() {
                continue;
            }
            let txt = std::fs::read_to_string(&cand)?;
            let mut s = Self::default();
            for line in txt.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    match k.trim() {
                        "active_tag" => s.active_tag = Some(v.trim().to_string()),
                        "active_binary" => s.active_binary = Some(PathBuf::from(v.trim())),
                        _ => {}
                    }
                }
            }
            if let Some(bin) = &s.active_binary {
                if !Path::new(bin).is_file() {
                    if let Some(tag) = &s.active_tag {
                        let cand = cfg.build_binary(tag);
                        if cand.is_file() {
                            s.active_binary = Some(cand);
                        }
                    }
                }
            }
            // Persist immediately so the rest of the program sees it.
            if s.active_tag.is_some() {
                s.save(cfg)?;
            }
            return Ok(Some(s));
        }
        Ok(None)
    }
}

fn legacy_state_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        out.push(cwd.join(".llama-state"));
    }
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        out.push(home.join("models").join(".llama-state"));
    }
    out
}

fn now_rfc3339() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Minimal RFC3339 without bringing in chrono; good enough for a stamp.
    // (Y, M, D, h, m, s) from unix epoch.
    let (y, m, d, h, mi, s) = epoch_to_ymdhms(secs as i64);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn epoch_to_ymdhms(mut secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let s = (secs.rem_euclid(60)) as u32;
    secs = secs.div_euclid(60);
    let mi = (secs.rem_euclid(60)) as u32;
    secs = secs.div_euclid(60);
    let h = (secs.rem_euclid(24)) as u32;
    let mut days = secs.div_euclid(24);

    let mut year: i32 = 1970;
    loop {
        let dy = if is_leap(year) { 366 } else { 365 };
        if days >= dy {
            days -= dy;
            year += 1;
        } else {
            break;
        }
    }
    let mdays = [
        31,
        if is_leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1u32;
    for &dm in &mdays {
        if days >= dm as i64 {
            days -= dm as i64;
            month += 1;
        } else {
            break;
        }
    }
    let day = (days as u32) + 1;
    (year, month, day, h, mi, s)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = ConfigFile {
            home: dir.path().to_path_buf(),
            ..ConfigFile::default()
        };
        cfg.ensure_layout().unwrap();
        let s = State {
            active_tag: Some("b9484".into()),
            active_binary: Some(cfg.build_binary("b9484")),
            updated_at: None,
        };
        s.save(&cfg).unwrap();
        let s2 = State::load(&cfg).unwrap();
        assert_eq!(s.active_tag, s2.active_tag);
        assert!(s2.updated_at.is_some());
    }
}
