//! Interactive wizard for `llamacpp-manager preset add` and `llamacpp-manager preset edit`.
//!
//! Uses `dialoguer` for the prompts so it works over plain terminals (no TUI
//! library to drag in). All input is keyboard-driven, and the wizard is
//! cancellable at any prompt.

use std::path::PathBuf;

use dialoguer::{Confirm, Input, Select};

use crate::config::ConfigFile;
use crate::error::{Error, Result};
use crate::presets::{Preset, PresetsFile};

/// Run the wizard to add a new preset, then save.
pub fn wizard_add(cfg: &ConfigFile) -> Result<()> {
    let mut pf = PresetsFile::load_or_seed(cfg)?;
    if !confirm("Add a new preset?", true)? {
        println!("Cancelled.");
        return Ok(());
    }
    let preset = wizard_collect(cfg, None)?;
    pf.add(preset)?;
    pf.save()?;
    println!(
        "✔ Saved preset `{}` to {}",
        pf.presets.last().unwrap().name,
        pf.path.display()
    );
    Ok(())
}

/// Run the wizard to edit an existing preset, then save.
pub fn wizard_edit(cfg: &ConfigFile, name: &str) -> Result<()> {
    let mut pf = PresetsFile::load_or_seed(cfg)?;
    let preset = pf
        .find(name)
        .ok_or_else(|| Error::not_found(format!("preset `{name}`")))?
        .clone();
    let updated = wizard_collect(cfg, Some(&preset))?;
    if let Some(slot) = pf.find_mut(name) {
        *slot = updated;
    }
    pf.save()?;
    println!("✔ Updated preset `{name}`");
    Ok(())
}

pub fn wizard_collect(cfg: &ConfigFile, existing: Option<&Preset>) -> Result<Preset> {
    let default_name = existing.map(|p| p.name.clone()).unwrap_or_default();
    let name: String = Input::new()
        .with_prompt("Preset name")
        .default(default_name)
        .interact_text()
        .map_err(|e| Error::invalid(format!("input: {e}")))?;
    if name.trim().is_empty() {
        return Err(Error::invalid("preset name cannot be empty"));
    }

    // Start from existing values, fall back to sensible defaults.
    let mut kv: Vec<(String, String)> = existing.map(|p| p.kv.clone()).unwrap_or_else(default_kv);

    // Required: model path. Suggest default model dir.
    let model_default = existing
        .and_then(|p| p.model_path().map(|s| s.to_string()))
        .unwrap_or_else(|| {
            cfg.models_dir
                .join(format!("{name}.gguf"))
                .display()
                .to_string()
        });
    let model_path: String = Input::new()
        .with_prompt("Path to .gguf model file")
        .default(model_default)
        .validate_with(|s: &String| -> std::result::Result<(), String> {
            let p = expand(s);
            if p.is_file() {
                Ok(())
            } else {
                Err("file not found".to_string())
            }
        })
        .interact_text()
        .map_err(|e| Error::invalid(format!("input: {e}")))?;
    upsert_kv(&mut kv, "model", &expand(&model_path).display().to_string());

    // Optional: mmproj for vision models
    if existing.map(|p| p.get("mmproj").is_some()).unwrap_or(false)
        || confirm("Configure a vision mmproj projector?", false)?
    {
        let mmproj_default = existing
            .and_then(|p| p.get("mmproj").map(|s| s.to_string()))
            .unwrap_or_default();
        let mmproj_path: String = Input::new()
            .with_prompt("Path to mmproj projector (.gguf)")
            .default(mmproj_default)
            .allow_empty(true)
            .validate_with(|s: &String| -> std::result::Result<(), String> {
                if s.is_empty() {
                    return Ok(());
                }
                let p = expand(s);
                if p.is_file() {
                    Ok(())
                } else {
                    Err("file not found".to_string())
                }
            })
            .interact_text()
            .map_err(|e| Error::invalid(format!("input: {e}")))?;
        if mmproj_path.trim().is_empty() {
            kv.retain(|(k, _)| k != "mmproj");
        } else {
            upsert_kv(
                &mut kv,
                "mmproj",
                &expand(&mmproj_path).display().to_string(),
            );
        }
    }

    // Common params (only if absent or ask)
    macro_rules! ask {
        ($prompt:expr, $default:expr, $key:expr) => {{
            let v = prompt_or_keep($prompt, $default, &kv)?;
            upsert_kv(&mut kv, $key, &v);
        }};
    }
    ask!(
        "n-gpu-layers (GPU offload; 999=all, 0=CPU)",
        "999",
        "n-gpu-layers"
    );
    ask!("Context size (tokens)", "8192", "ctx-size");
    ask!("Parallel slots", "1", "parallel");
    ask!("Flash attention (on/off/auto)", "auto", "flash-attn");
    ask!("KV cache K type (q4_0/q8_0/f16)", "q8_0", "cache-type-k");
    ask!("KV cache V type (q4_0/q8_0/f16)", "q8_0", "cache-type-v");
    ask!("Batch size", "2048", "batch-size");
    ask!("Microbatch size", "512", "ubatch-size");
    ask!("Auto-fit context to VRAM (on/off)", "on", "fit");

    // Reasoning controls
    if confirm(
        "Add reasoning controls?",
        kv.iter().any(|(k, _)| k == "reasoning"),
    )? {
        let v = prompt_or_keep("  reasoning (auto/on/off)", "auto", &kv)?;
        upsert_kv(&mut kv, "reasoning", &v);
        let v = prompt_or_keep("  reasoning-budget (-1=off)", "-1", &kv)?;
        upsert_kv(&mut kv, "reasoning-budget", &v);
    }

    Ok(Preset { name, kv })
}

fn prompt_or_keep(prompt: &str, fallback: &str, kv: &[(String, String)]) -> Result<String> {
    let existing = kv.iter().find(|(k, _)| k == &prompt_key(prompt));
    let default = existing
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| fallback.to_string());
    let v: String = Input::new()
        .with_prompt(prompt)
        .default(default)
        .allow_empty(true)
        .interact_text()
        .map_err(|e| Error::invalid(format!("input: {e}")))?;
    Ok(if v.is_empty() {
        fallback.to_string()
    } else {
        v
    })
}

fn prompt_key(prompt: &str) -> String {
    // Extract the leading identifier (e.g. "n-gpu-layers" from "n-gpu-layers (GPU offload; ...)")
    prompt
        .split_whitespace()
        .next()
        .unwrap_or(prompt)
        .trim_end_matches(':')
        .to_string()
}

fn default_kv() -> Vec<(String, String)> {
    vec![
        ("n-gpu-layers".into(), "999".into()),
        ("ctx-size".into(), "8192".into()),
        ("parallel".into(), "1".into()),
        ("flash-attn".into(), "auto".into()),
        ("cache-type-k".into(), "q8_0".into()),
        ("cache-type-v".into(), "q8_0".into()),
        ("batch-size".into(), "2048".into()),
        ("ubatch-size".into(), "512".into()),
        ("fit".into(), "on".into()),
    ]
}

fn upsert_kv(kv: &mut Vec<(String, String)>, k: &str, v: &str) {
    if let Some(e) = kv.iter_mut().find(|(ek, _)| ek == k) {
        e.1 = v.to_string();
    } else {
        kv.push((k.to_string(), v.to_string()));
    }
}

fn confirm(prompt: &str, default: bool) -> Result<bool> {
    Confirm::new()
        .with_prompt(prompt)
        .default(default)
        .interact()
        .map_err(|e| Error::invalid(format!("input: {e}")))
}

fn expand(s: &str) -> PathBuf {
    crate::config::expand_tilde(s)
}

// Extension methods for PresetsFile so the wizard has a single entry point.
trait LoadOrSeed {
    fn load_or_seed(cfg: &ConfigFile) -> Result<PresetsFile>;
}
impl LoadOrSeed for PresetsFile {
    fn load_or_seed(cfg: &ConfigFile) -> Result<PresetsFile> {
        crate::presets::load_for(cfg)
    }
}

/// Choose a preset interactively from a list (used by `preset edit` without
/// a name arg, etc.).
pub fn pick_preset(pf: &PresetsFile) -> Result<Option<&Preset>> {
    if pf.presets.is_empty() {
        return Ok(None);
    }
    let names: Vec<String> = pf.presets.iter().map(|p| p.name.clone()).collect();
    let idx = Select::new()
        .with_prompt("Select a preset")
        .items(&names)
        .default(0)
        .interact()
        .map_err(|e| Error::invalid(format!("input: {e}")))?;
    Ok(pf.presets.get(idx))
}
