//! HTTP queries against the running llama-server.

use std::time::Duration;

use serde::Deserialize;

use crate::error::Result;

#[derive(Debug, Clone)]
pub struct ServerStatus {
    pub http_reachable: bool,
    pub http_code: Option<u16>,
    pub models: Vec<String>,
    pub pid: Option<u32>,
    pub port: u16,
}

#[derive(Debug, Deserialize)]
struct ModelsResp {
    data: Vec<ModelEntry>,
}
#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
}

pub struct ServerClient {
    pub base: String,
    pub port: u16,
    http: reqwest::blocking::Client,
}

impl ServerClient {
    pub fn new(host: &str, port: u16) -> Self {
        let base = if host.starts_with("http://") || host.starts_with("https://") {
            host.to_string()
        } else {
            format!("http://{host}")
        };
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .expect("client");
        Self { base, port, http }
    }

    /// Poll /health until 200 or attempts exhausted. Returns the final code.
    pub fn wait_ready(&self, attempts: usize, delay: Duration) -> Option<u16> {
        for _ in 0..attempts {
            match self.health() {
                Some(200) => return Some(200),
                Some(code) => return Some(code),
                None => std::thread::sleep(delay),
            }
        }
        None
    }

    pub fn health(&self) -> Option<u16> {
        let url = format!("{}:{}/health", self.base, self.port);
        let resp = self.http.get(&url).send().ok()?;
        Some(resp.status().as_u16())
    }

    pub fn models(&self) -> Result<Vec<String>> {
        let url = format!("{}:{}/v1/models", self.base, self.port);
        let resp = self.http.get(&url).send()?;
        if !resp.status().is_success() {
            return Ok(Vec::new());
        }
        let parsed: ModelsResp = resp.json().unwrap_or(ModelsResp { data: vec![] });
        Ok(parsed.data.into_iter().map(|m| m.id).collect())
    }

    pub fn snapshot(&self, pid: Option<u32>, attempts: usize) -> ServerStatus {
        let code = self.wait_ready(attempts, Duration::from_secs(1));
        let http_reachable = code == Some(200);
        let models = if http_reachable {
            self.models().unwrap_or_default()
        } else {
            Vec::new()
        };
        ServerStatus {
            http_reachable,
            http_code: code,
            models,
            pid,
            port: self.port,
        }
    }
}

pub fn fmt_uptime(secs: u64) -> String {
    humantime::format_duration(std::time::Duration::from_secs(secs)).to_string()
}
