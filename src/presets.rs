//! Presets management: parse and write `presets.ini`, plus CRUD operations.
//!
//! `presets.ini` is the format consumed by `llama-server --models-preset`. It's
//! a flat INI file with one section per model. We use the `configparser` crate
//! to parse and rewrite files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::ConfigFile;
use crate::download::human_bytes;
use crate::error::{Error, Result};

/// One model preset (a single section in presets.ini).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preset {
    /// Section name (e.g. "Step-3.7-Flash"). Must be unique.
    pub name: String,
    /// Section body, exactly as written: keys in insertion order.
    pub kv: Vec<(String, String)>,
}

impl Preset {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.kv
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(entry) = self.kv.iter_mut().find(|(k, _)| k == key) {
            entry.1 = value.to_string();
        } else {
            self.kv.push((key.to_string(), value.to_string()));
        }
    }

    pub fn model_path(&self) -> Option<&str> {
        self.get("model")
    }
}

/// Full parsed presets file.
#[derive(Debug, Clone, Default)]
pub struct PresetsFile {
    pub path: PathBuf,
    pub presets: Vec<Preset>,
}

impl PresetsFile {
    /// Load from disk. Returns an empty file (with a default path) if missing.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Ok(Self {
                path: path.to_path_buf(),
                presets: Vec::new(),
            });
        }
        let txt = std::fs::read_to_string(path)?;
        let mut ini = configparser::ini::Ini::new_cs();
        let map = ini
            .read(txt)
            .map_err(|e| Error::presets(format!("parse {}: {e}", path.display())))?;
        let mut presets = Vec::new();
        for (name, kv) in map {
            if name.eq_ignore_ascii_case("default") {
                continue;
            }
            let mut entries: Vec<(String, String)> = kv
                .into_iter()
                .filter_map(|(k, v)| v.map(|vv| (k, vv)))
                .collect();
            // Sort by key to give a stable order (we'll re-sort by insertion
            // when editing via the wizard, but a stable order helps tests).
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            presets.push(Preset { name, kv: entries });
        }
        // Sort presets by name for stable output.
        presets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Self {
            path: path.to_path_buf(),
            presets,
        })
    }

    /// Write back to `self.path`. We do our own serialisation so the order of
    /// keys within each section is deterministic.
    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        out.push_str("# Managed by `llamacpp-manager preset`. Edit with `llamacpp-manager preset edit <name>`.\n");
        for p in &self.presets {
            out.push_str(&format!("\n[{}]\n", p.name));
            for (k, v) in &p.kv {
                out.push_str(&format!("{}={}\n", k, v));
            }
        }
        let tmp = self.path.with_extension("ini.tmp");
        std::fs::write(&tmp, out)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn find(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }

    pub fn find_mut(&mut self, name: &str) -> Option<&mut Preset> {
        self.presets.iter_mut().find(|p| p.name == name)
    }

    pub fn add(&mut self, preset: Preset) -> Result<()> {
        if self.presets.iter().any(|p| p.name == preset.name) {
            return Err(Error::invalid(format!(
                "preset `{}` already exists",
                preset.name
            )));
        }
        self.presets.push(preset);
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<Preset> {
        let idx = self
            .presets
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| Error::not_found(format!("preset `{name}`")))?;
        Ok(self.presets.remove(idx))
    }
}

/// A bare-minimum presets.ini seeded for first run.
pub fn default_presets(models_dir: &Path) -> Vec<Preset> {
    let example_model = models_dir.join("example").join("model.gguf");
    vec![Preset {
        name: "example".to_string(),
        kv: vec![
            ("model".to_string(), example_model.display().to_string()),
            ("n-gpu-layers".to_string(), "999".to_string()),
            ("ctx-size".to_string(), "8192".to_string()),
            ("parallel".to_string(), "1".to_string()),
        ],
    }]
}

/// Resolve the presets file path for `cfg` and load (or seed) it.
pub fn load_for(cfg: &ConfigFile) -> Result<PresetsFile> {
    let path = cfg.presets_path();
    if !path.is_file() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut pf = PresetsFile {
            path: path.clone(),
            presets: Vec::new(),
        };
        for p in default_presets(&cfg.models_dir) {
            pf.add(p)?;
        }
        pf.save()?;
        return Ok(pf);
    }
    PresetsFile::load(&path)
}

/// Summary of a preset, used by `preset list` to render model info.
#[derive(Debug)]
pub struct PresetSummary {
    pub name: String,
    pub model_path: Option<String>,
    pub model_exists: bool,
    pub model_size: Option<u64>,
    pub mmproj_path: Option<String>,
    pub mmproj_exists: bool,
    pub mmproj_size: Option<u64>,
    pub kv_count: usize,
    pub extra: BTreeMap<String, String>,
}

impl PresetSummary {
    pub fn from_preset(p: &Preset) -> Self {
        let model_path = p.model_path().map(|s| s.to_string());
        let model_exists = model_path
            .as_ref()
            .map(|p| Path::new(p).is_file())
            .unwrap_or(false);
        let model_size = if model_exists {
            model_path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
        } else {
            None
        };
        let mmproj_path = p.get("mmproj").map(|s| s.to_string());
        let mmproj_exists = mmproj_path
            .as_ref()
            .map(|p| Path::new(p).is_file())
            .unwrap_or(false);
        let mmproj_size = if mmproj_exists {
            mmproj_path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
        } else {
            None
        };
        let extra =
            p.kv.iter()
                .filter(|(k, _)| k != "model" && k != "mmproj")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
        let kv_count = p.kv.len();
        Self {
            name: p.name.clone(),
            model_path,
            model_exists,
            model_size,
            mmproj_path,
            mmproj_exists,
            mmproj_size,
            kv_count,
            extra,
        }
    }
}

pub fn fmt_size(n: Option<u64>) -> String {
    n.map(human_bytes).unwrap_or_else(|| "—".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write(content: &str) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f.flush().unwrap();
        f
    }

    #[test]
    fn parses_basic_file() {
        let f = write(
            "\
[Foo]
model=/tmp/foo.gguf
n-gpu-layers=999

[Bar]
model=/tmp/bar.gguf
parallel=2
",
        );
        let pf = PresetsFile::load(f.path()).unwrap();
        assert_eq!(pf.presets.len(), 2);
        let names: Vec<&str> = pf.presets.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"Foo"));
        assert!(names.contains(&"Bar"));
        let foo = pf.find("Foo").unwrap();
        assert_eq!(foo.get("model"), Some("/tmp/foo.gguf"));
    }

    #[test]
    fn roundtrip_preserves_keys() {
        let f = write(
            "\
[Foo]
model=/tmp/foo.gguf
ctx-size=4096
",
        );
        let mut pf = PresetsFile::load(f.path()).unwrap();
        let p = pf.find_mut("Foo").unwrap();
        p.set("parallel", "3");
        pf.save().unwrap();
        let pf2 = PresetsFile::load(f.path()).unwrap();
        let p2 = pf2.find("Foo").unwrap();
        assert_eq!(p2.get("parallel"), Some("3"));
        assert_eq!(p2.get("ctx-size"), Some("4096"));
    }

    #[test]
    fn rejects_duplicate_name() {
        let f = write("");
        let mut pf = PresetsFile::load(f.path()).unwrap();
        pf.add(Preset {
            name: "x".into(),
            kv: vec![],
        })
        .unwrap();
        let err = pf
            .add(Preset {
                name: "x".into(),
                kv: vec![],
            })
            .unwrap_err();
        assert!(err.to_string().contains("already exists"));
    }
}
