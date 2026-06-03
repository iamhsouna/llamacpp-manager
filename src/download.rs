//! Download a release archive and extract it to the builds directory.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use indicatif::{ProgressBar, ProgressStyle};
use reqwest::blocking::Client;
use reqwest::header::CONTENT_LENGTH;
use tar::Archive;
use zip::ZipArchive;

use crate::error::{Error, Result};

pub struct Downloader {
    client: Client,
}

impl Downloader {
    pub fn new() -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("llamacpp-manager/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(600))
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()?;
        Ok(Self { client })
    }

    /// Download `url` to `dest`. Streams to disk; shows a progress bar.
    pub fn download_to_file(&self, url: &str, dest: &Path) -> Result<()> {
        let mut resp = self.client.get(url).send()?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::HttpStatus(status.as_u16(), format!("GET {url}")));
        }

        let total = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());

        let pb = match total {
            Some(t) => ProgressBar::new(t),
            None => ProgressBar::new_spinner(),
        };
        pb.set_style(
            ProgressStyle::with_template(
                "  {spinner:.magenta} [{bar:30.cyan/blue}] {bytes}/{total_bytes} {eta}",
            )
            .unwrap()
            .progress_chars("=>-"),
        );
        if total.is_none() {
            pb.set_message("downloading…");
        }

        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = File::create(dest)?;
        let mut downloaded: u64 = 0;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
            downloaded += n as u64;
            pb.set_position(downloaded);
        }
        pb.finish_and_clear();
        Ok(())
    }
}

/// Extract an archive (zip or tar.gz) to `dest`, flattening any single
/// top-level subdirectory so the result is `dest/llama-server`, `dest/llama-cli`, etc.
pub fn extract(archive: &Path, dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if name.ends_with(".zip") {
        extract_zip(archive, dest)?;
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        extract_tar_gz(archive, dest)?;
    } else {
        return Err(Error::archive(format!(
            "unsupported archive format: {}",
            archive.display()
        )));
    }
    flatten_single_subdir(dest)?;
    Ok(())
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<()> {
    let f = File::open(archive)?;
    let mut zip = ZipArchive::new(BufReader::new(f))
        .map_err(|e| Error::archive(format!("opening zip: {e}")))?;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| Error::archive(format!("reading zip entry: {e}")))?;
        let entry_name = match entry.enclosed_name() {
            Some(p) => p.to_path_buf(),
            None => continue,
        };
        let outpath = dest.join(&entry_name);
        if entry.is_dir() {
            std::fs::create_dir_all(&outpath)?;
        } else {
            if let Some(parent) = outpath.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut outf = File::create(&outpath)?;
            io::copy(&mut entry, &mut outf)?;
        }
        // preserve executable bit on unix
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                if mode & 0o111 != 0 {
                    if let Ok(meta) = std::fs::metadata(&outpath) {
                        let mut perm = meta.permissions();
                        perm.set_mode(mode);
                        let _ = std::fs::set_permissions(&outpath, perm);
                    }
                }
            }
        }
    }
    Ok(())
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<()> {
    let f = File::open(archive)?;
    let gz = GzDecoder::new(BufReader::new(f));
    let mut tar = Archive::new(gz);
    for entry in tar
        .entries()
        .map_err(|e| Error::archive(format!("reading tar entries: {e}")))?
    {
        let mut entry = entry.map_err(|e| Error::archive(format!("reading tar entry: {e}")))?;
        let entry_path = entry
            .path()
            .map_err(|e| Error::archive(format!("reading tar path: {e}")))?
            .into_owned();
        let outpath = dest.join(&entry_path);
        if entry_path.to_string_lossy().ends_with('/') {
            std::fs::create_dir_all(&outpath)?;
        } else {
            if let Some(parent) = outpath.parent() {
                std::fs::create_dir_all(parent)?;
            }
            entry
                .unpack(&outpath)
                .map_err(|e| Error::archive(format!("unpacking {}: {e}", outpath.display())))?;
        }
    }
    Ok(())
}

/// If `dest` contains exactly one subdirectory and nothing else, move its
/// contents up to `dest`. This matches the upstream tarball layout.
fn flatten_single_subdir(dest: &Path) -> Result<()> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for e in std::fs::read_dir(dest)? {
        let e = e?;
        entries.push(e.path());
    }
    if entries.len() != 1 {
        return Ok(());
    }
    let only = &entries[0];
    if !only.is_dir() {
        return Ok(());
    }
    let name = only
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    // safety: don't move if it looks like a real working dir (e.g. ".cache")
    if name.starts_with('.') {
        return Ok(());
    }
    for inner in std::fs::read_dir(only)? {
        let inner = inner?;
        let from = inner.path();
        let to = dest.join(inner.file_name());
        std::fs::rename(&from, &to)?;
    }
    std::fs::remove_dir(only)?;
    Ok(())
}

/// Recursively chmod +x any `llama-*` executable in `dir`.
pub fn chmod_binaries(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut iter = walkdir::WalkDir::new(dir)
            .min_depth(1)
            .max_depth(2)
            .into_iter();
        for entry in iter.by_ref().flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "llama-server"
                || name.starts_with("llama-")
                || name == "llama"
                || name == "rpc-server"
            {
                if let Ok(meta) = std::fs::metadata(p) {
                    let mut perm = meta.permissions();
                    perm.set_mode(0o755);
                    let _ = std::fs::set_permissions(p, perm);
                }
            }
        }
    }
    let _ = dir; // silence unused on non-unix
    Ok(())
}

/// Compute total on-disk size of files under `dir` (best-effort).
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    for e in walkdir::WalkDir::new(dir).into_iter().flatten() {
        if e.file_type().is_file() {
            if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

/// Format a byte count in a human-friendly form.
pub fn human_bytes(n: u64) -> String {
    const UNITS: &[&str] = &["B", "K", "M", "G", "T", "P"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} {}", UNITS[0])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn human_bytes_formatting() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 K");
        assert_eq!(human_bytes(1024 * 1024 * 3 + 200_000), "3.2 M");
        assert_eq!(human_bytes(5 * 1024_u64.pow(3)), "5.0 G");
    }

    #[test]
    fn flatten_moves_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("inner")).unwrap();
        std::fs::write(root.join("inner/file.txt"), b"hello").unwrap();
        flatten_single_subdir(root).unwrap();
        assert!(root.join("file.txt").is_file());
        assert!(!root.join("inner").exists());
    }

    #[test]
    fn flatten_noop_when_multiple() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        flatten_single_subdir(root).unwrap();
        assert!(root.join("a").is_dir());
        assert!(root.join("b").is_dir());
    }

    #[test]
    fn zip_roundtrip_extracts() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("test.zip");

        // Build a zip in-memory
        {
            let f = File::create(&archive).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zw.start_file("inner/file.txt", opts).unwrap();
            zw.write_all(b"hello").unwrap();
            zw.finish().unwrap();
        }

        let extract_to = tempfile::tempdir().unwrap();
        extract(&archive, extract_to.path()).unwrap();
        assert!(extract_to.path().join("file.txt").is_file());
    }
}
