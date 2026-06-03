//! GitHub releases API client + asset selection logic.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

const API: &str = "https://api.github.com/repos/ggml-org/llama.cpp";
const UA: &str = concat!("llamacpp-manager/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub name: String,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub assets: Vec<Asset>,
}

/// How we want to target a release asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacosArm64,
    MacosX64,
    LinuxArm64,
    LinuxX64,
}

impl Platform {
    pub fn detect() -> Self {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Self::MacosArm64
        } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            Self::MacosX64
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            Self::LinuxArm64
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Self::LinuxX64
        } else {
            panic!("unsupported platform: please open an issue")
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::MacosArm64 => "macos-arm64",
            Self::MacosX64 => "macos-x64",
            Self::LinuxArm64 => "linux-arm64",
            Self::LinuxX64 => "linux-x64",
        }
    }
}

/// Pick the best asset for a target platform from a release's assets.
///
/// Mirrors the bash script's logic, generalized to mac + linux:
/// 1. macOS arm64: prefer `macos-arm64` (must contain both `macos` and `arm64`),
///    then plain `arm64` zip/tar.gz that isn't windows/linux.
/// 2. macOS x64: prefer `macos-x64`, then `macos` without arm64.
/// 3. Linux arm64: prefer `ubuntu-arm64`, then plain `arm64` zip/tar.gz
///    that isn't macos/windows.
pub fn pick_asset(assets: &[Asset], platform: Platform) -> Option<&Asset> {
    let lower: Vec<&Asset> = assets.iter().collect();

    let score = |a: &Asset| -> i32 {
        let n = a.name.to_ascii_lowercase();
        let mac = n.contains("macos") || n.contains("darwin") || n.contains("apple");
        let win = n.contains("win") || n.ends_with(".exe") || n.contains(".exe");
        let linux_kw = n.contains("ubuntu") || n.contains("linux");
        let arm = n.contains("arm64");
        let x64 = n.contains("x64") || n.contains("x86_64");
        let archive = n.ends_with(".zip") || n.ends_with(".tar.gz");
        let _is_zip = n.ends_with(".zip");
        let is_tar = n.ends_with(".tar.gz");

        if !archive {
            return -1;
        }
        if win {
            return -1;
        }

        // Linux/ubuntu assets sometimes include "vulkan"/"rocm"/"cuda" variants;
        // we want the plain CPU one for maximum compatibility.
        let has_special = n.contains("vulkan")
            || n.contains("rocm")
            || n.contains("cuda")
            || n.contains("sycl")
            || n.contains("openblas")
            || n.contains("openvino")
            || n.contains("hip");
        let plain = !has_special;

        let base: i32 = match platform {
            Platform::MacosArm64 => {
                if mac && arm && plain {
                    100
                } else if arm && !mac && !linux_kw && plain {
                    80
                } else {
                    -1
                }
            }
            Platform::MacosX64 => {
                if mac && x64 && !arm && plain {
                    100
                } else if mac && !arm && plain {
                    80
                } else {
                    -1
                }
            }
            Platform::LinuxArm64 => {
                if linux_kw && arm && plain {
                    100
                } else if arm && !mac && plain {
                    80
                } else {
                    -1
                }
            }
            Platform::LinuxX64 => {
                if linux_kw && x64 && !arm && plain {
                    100
                } else if x64 && !mac && !win && !arm && plain {
                    80
                } else {
                    -1
                }
            }
        };
        // tar.gz preferred over zip where score is equal (it's the upstream default)
        base + if is_tar { 2 } else { 0 }
    };

    lower
        .iter()
        .filter_map(|a| {
            let s = score(a);
            if s < 0 {
                None
            } else {
                Some((s, *a))
            }
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, a)| a)
}

/// Return the first release in `releases` that has a usable asset for
/// `platform`. Used to skip upstream tags that are published before
/// their binaries finish uploading (transient 0-asset state).
pub fn latest_with_asset(releases: &[Release], platform: Platform) -> Option<&Release> {
    releases
        .iter()
        .find(|r| pick_asset(&r.assets, platform).is_some())
}

pub struct Client {
    http: reqwest::blocking::Client,
    token: Option<String>,
}

impl Client {
    pub fn new() -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()?;
        let token = std::env::var("GITHUB_TOKEN").ok().filter(|s| !s.is_empty());
        Ok(Self { http, token })
    }

    /// Fetch the most recent `count` releases (excluding drafts).
    pub fn list_releases(&self, count: usize) -> Result<Vec<Release>> {
        let url = format!("{API}/releases?per_page={count}");
        let mut req = self
            .http
            .get(&url)
            .header("Accept", "application/vnd.github+json");
        if let Some(t) = &self.token {
            req = req.bearer_auth(t);
        }
        let resp = req.send()?;
        let status = resp.status();
        if status.as_u16() == 403 || status.as_u16() == 429 {
            let body: serde_json::Value = resp.json().unwrap_or_default();
            let msg = body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .to_string();
            return Err(Error::RateLimited(msg));
        }
        if !status.is_success() {
            return Err(Error::HttpStatus(status.as_u16(), format!("GET {url}")));
        }
        let releases: Vec<Release> = resp.json()?;
        Ok(releases)
    }

    /// Fetch a single release by tag.
    pub fn release_by_tag(&self, tag: &str) -> Result<Release> {
        let url = format!("{API}/releases/tags/{tag}");
        let mut req = self
            .http
            .get(&url)
            .header("Accept", "application/vnd.github+json");
        if let Some(t) = &self.token {
            req = req.bearer_auth(t);
        }
        let resp = req.send()?;
        let status = resp.status();
        if status.as_u16() == 403 || status.as_u16() == 429 {
            let body: serde_json::Value = resp.json().unwrap_or_default();
            let msg = body
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .to_string();
            return Err(Error::RateLimited(msg));
        }
        if !status.is_success() {
            return Err(Error::HttpStatus(status.as_u16(), format!("GET {url}")));
        }
        let rel: Release = resp.json()?;
        Ok(rel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.to_string(),
            browser_download_url: format!("https://example.com/{name}"),
            size: 0,
        }
    }

    #[test]
    fn macos_arm64_prefers_explicit() {
        let a = vec![
            asset("llama-b9484-bin-ubuntu-arm64.tar.gz"),
            asset("llama-b9484-bin-ubuntu-x64.tar.gz"),
            asset("llama-b9484-bin-macos-arm64.tar.gz"),
            asset("llama-b9484-bin-macos-x64.tar.gz"),
        ];
        let pick = pick_asset(&a, Platform::MacosArm64).unwrap();
        assert!(pick.name.contains("macos-arm64"));
    }

    #[test]
    fn linux_arm64_prefers_ubuntu() {
        let a = vec![
            asset("llama-b9484-bin-macos-arm64.tar.gz"),
            asset("llama-b9484-bin-ubuntu-arm64.tar.gz"),
        ];
        let pick = pick_asset(&a, Platform::LinuxArm64).unwrap();
        assert!(pick.name.contains("ubuntu-arm64"));
    }

    #[test]
    fn avoids_special_linux_variants() {
        let a = vec![
            asset("llama-b9484-bin-ubuntu-vulkan-x64.tar.gz"),
            asset("llama-b9484-bin-ubuntu-x64.tar.gz"),
        ];
        let pick = pick_asset(&a, Platform::LinuxX64).unwrap();
        assert!(pick.name.contains("ubuntu-x64") && !pick.name.contains("vulkan"));
    }

    #[test]
    fn skips_windows_assets() {
        let a = vec![
            asset("llama-b9484-bin-win-cpu-x64.zip"),
            asset("llama-b9484-bin-ubuntu-x64.tar.gz"),
        ];
        let pick = pick_asset(&a, Platform::LinuxX64).unwrap();
        assert!(pick.name.contains("ubuntu"));
    }

    #[test]
    fn macos_x64_no_arm() {
        let a = vec![
            asset("llama-b9484-bin-macos-arm64.tar.gz"),
            asset("llama-b9484-bin-macos-x64.tar.gz"),
        ];
        let pick = pick_asset(&a, Platform::MacosX64).unwrap();
        assert!(pick.name.contains("macos-x64"));
    }

    fn release(tag: &str, names: &[&str]) -> Release {
        Release {
            tag_name: tag.to_string(),
            name: tag.to_string(),
            prerelease: false,
            published_at: None,
            assets: names.iter().map(|n| asset(n)).collect(),
        }
    }

    #[test]
    fn latest_with_asset_skips_empty_release() {
        // Reproduces the b9491 case: newest tag has 0 assets while
        // upstream is still uploading. We should fall back to b9490.
        let rels = vec![
            release("b9491", &[]),
            release(
                "b9490",
                &[
                    "llama-b9490-bin-macos-arm64.tar.gz",
                    "llama-b9490-bin-macos-x64.tar.gz",
                ],
            ),
            release("b9489", &["llama-b9489-bin-macos-arm64.tar.gz"]),
        ];
        let pick = latest_with_asset(&rels, Platform::MacosArm64).unwrap();
        assert_eq!(pick.tag_name, "b9490");
    }

    #[test]
    fn latest_with_asset_returns_none_when_all_empty() {
        let rels = vec![release("b9491", &[]), release("b9490", &[])];
        assert!(latest_with_asset(&rels, Platform::MacosArm64).is_none());
    }

    #[test]
    fn latest_with_asset_first_has_assets() {
        let rels = vec![
            release("b9491", &["llama-b9491-bin-macos-arm64.tar.gz"]),
            release("b9490", &["llama-b9490-bin-macos-arm64.tar.gz"]),
        ];
        let pick = latest_with_asset(&rels, Platform::MacosArm64).unwrap();
        assert_eq!(pick.tag_name, "b9491");
    }
}
