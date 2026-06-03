//! Build management: list, install, switch, remove, clean.

use std::path::PathBuf;

use crate::config::ConfigFile;
use crate::download::{chmod_binaries, dir_size, extract, Downloader};
use crate::error::{Error, Result};
use crate::github::{Client, Platform, Release};
use crate::state::State;

/// All currently installed builds.
#[derive(Debug, Clone)]
pub struct InstalledBuild {
    pub tag: String,
    pub dir: PathBuf,
    pub binary: PathBuf,
}

pub struct BuildManager<'a> {
    pub cfg: &'a ConfigFile,
}

impl<'a> BuildManager<'a> {
    pub fn new(cfg: &'a ConfigFile) -> Self {
        Self { cfg }
    }

    /// List every build under `builds/` (sorted newest tag first).
    pub fn list_installed(&self) -> Result<Vec<InstalledBuild>> {
        let dir = self.cfg.builds_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out: Vec<InstalledBuild> = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };
            let p = entry.path();
            let name = match p.file_name() {
                Some(n) => n.to_string_lossy().to_string(),
                None => continue,
            };
            if !name.starts_with("llama-") {
                continue;
            }
            let tag = name.trim_start_matches("llama-").to_string();
            let binary = p.join("llama-server");
            if !binary.is_file() {
                continue;
            }
            out.push(InstalledBuild {
                tag,
                dir: p,
                binary,
            });
        }
        out.sort_by_key(|b| std::cmp::Reverse(tag_sort_key(&b.tag)));
        Ok(out)
    }

    /// Resolve the active build from state, verifying the binary still exists.
    pub fn active(&self) -> Result<Option<InstalledBuild>> {
        let s = State::load(self.cfg)?;
        if let Some(tag) = s.active_tag {
            let b = InstalledBuild {
                tag: tag.clone(),
                dir: self.cfg.build_dir(&tag),
                binary: self.cfg.build_binary(&tag),
            };
            if b.binary.is_file() {
                return Ok(Some(b));
            }
        }
        // fallback: newest installed
        Ok(self.list_installed()?.into_iter().next())
    }

    /// Install a build by tag. Idempotent: returns the existing path if present.
    pub fn install(&self, tag: &str) -> Result<InstalledBuild> {
        let dest = self.cfg.build_dir(tag);
        let binary = self.cfg.build_binary(tag);
        if binary.is_file() {
            return Ok(InstalledBuild {
                tag: tag.to_string(),
                dir: dest,
                binary,
            });
        }
        if dest.is_dir() {
            // partial install — nuke and retry
            std::fs::remove_dir_all(&dest)?;
        }

        let client = Client::new()?;
        let release: Release = client.release_by_tag(tag)?;
        let platform = Platform::detect();
        let asset =
            crate::github::pick_asset(&release.assets, platform).ok_or_else(|| Error::NoAsset {
                what: platform.label().to_string(),
                tag: tag.to_string(),
            })?;

        let dl = Downloader::new()?;
        let tmpdir = tempfile::tempdir()?;
        let archive = match asset.name.to_ascii_lowercase() {
            n if n.ends_with(".zip") => tmpdir.path().join("asset.zip"),
            n if n.ends_with(".tar.gz") || n.ends_with(".tgz") => {
                tmpdir.path().join("asset.tar.gz")
            }
            _ => return Err(Error::archive(format!("unsupported asset: {}", asset.name))),
        };
        dl.download_to_file(&asset.browser_download_url, &archive)?;
        extract(&archive, &dest)?;
        chmod_binaries(&dest)?;
        if !binary.is_file() {
            return Err(Error::not_found(format!(
                "llama-server not found after extracting {} into {}",
                asset.name,
                dest.display()
            )));
        }
        Ok(InstalledBuild {
            tag: tag.to_string(),
            dir: dest,
            binary,
        })
    }

    /// Remove a build directory.
    pub fn remove(&self, tag: &str) -> Result<()> {
        let dest = self.cfg.build_dir(tag);
        if !dest.is_dir() {
            return Err(Error::not_found(format!("build {tag}")));
        }
        // Refuse to remove the active build.
        if let Some(active) = self.active()? {
            if active.tag == tag {
                return Err(Error::invalid(format!(
                    "build {tag} is the active build; switch to another first"
                )));
            }
        }
        std::fs::remove_dir_all(&dest)?;
        Ok(())
    }

    /// Keep the N most recent (by tag) and the active one, remove the rest.
    pub fn clean(&self, keep: usize) -> Result<Vec<String>> {
        let active = self.active()?.map(|b| b.tag);
        let builds = self.list_installed()?;
        if builds.len() <= keep {
            return Ok(Vec::new());
        }
        let mut removed = Vec::new();
        for b in builds.into_iter().skip(keep) {
            if Some(&b.tag) == active.as_ref() {
                continue;
            }
            std::fs::remove_dir_all(&b.dir)?;
            removed.push(b.tag);
        }
        Ok(removed)
    }

    /// Size on disk of a build.
    pub fn size_of(&self, tag: &str) -> u64 {
        dir_size(&self.cfg.build_dir(tag))
    }
}

/// Natural sort key for tags like `b9484` / `b100` (works for any prefix).
pub fn tag_sort_key(tag: &str) -> (String, Vec<u64>, String) {
    let mut prefix = String::new();
    let mut digits = Vec::new();
    let mut suffix = String::new();
    let mut seen_digit = false;
    for c in tag.chars() {
        if c.is_ascii_digit() {
            digits.push(c.to_digit(10).unwrap() as u64);
            seen_digit = true;
        } else if !seen_digit {
            prefix.push(c);
        } else {
            suffix.push(c);
        }
    }
    // Group consecutive digits into numbers (e.g., "b9484" -> [9484])
    let mut grouped = Vec::new();
    let mut cur: u64 = 0;
    let mut in_num = false;
    for c in tag.chars() {
        if let Some(d) = c.to_digit(10) {
            cur = cur * 10 + d as u64;
            in_num = true;
        } else if in_num {
            grouped.push(cur);
            cur = 0;
            in_num = false;
        }
    }
    if in_num {
        grouped.push(cur);
    }
    let _ = digits;
    (prefix, grouped, suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_sort_orders_numerically() {
        let mut tags = vec!["b100", "b9484", "b948", "b9483"];
        tags.sort_by_key(|b| std::cmp::Reverse(tag_sort_key(b)));
        assert_eq!(tags, vec!["b9484", "b9483", "b948", "b100"]);
    }
}
