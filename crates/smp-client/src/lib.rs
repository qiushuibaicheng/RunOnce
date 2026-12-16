//! Local HTTP client shared by the desktop and command line.
use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::PathBuf, time::Duration};

pub fn data_dir(path: Option<PathBuf>) -> Result<PathBuf> {
    path.or_else(|| dirs::data_local_dir().map(|d| d.join("smp")))
        .ok_or_else(|| anyhow::anyhow!("Set SMP_HOME to a writable data directory"))
}

#[derive(Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
}

pub struct Api {
    client: Client,
    home: PathBuf,
    actor: String,
    key: Option<String>,
}

impl Api {
    pub fn new(
        home: PathBuf,
        actor: String,
        key: Option<String>,
        timeout: Duration,
    ) -> Result<Self> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()?;
        Ok(Self {
            client,
            home,
            actor,
            key,
        })
    }

    pub fn request(
        &self,
        path: &str,
        body: Option<Value>,
        params: &[(&str, String)],
    ) -> Result<Value> {
        // smpd picks a new port and token on restart.
        let endpoint: Endpoint =
            serde_json::from_slice(&fs::read(self.home.join("endpoint.json")).with_context(
                || format!("Start smpd first (data directory {})", self.home.display()),
            )?)?;
        let url = format!("http://127.0.0.1:{}/v1/{path}", endpoint.port);
        let mut request = if let Some(body) = body {
            self.client.post(url).json(&body)
        } else {
            self.client.get(url)
        };
        if let Some(key) = &self.key {
            request = request.header("Idempotency-Key", key);
        }
        let response = request
            .bearer_auth(&endpoint.token)
            .header("X-SMP-Actor", &self.actor)
            .query(params)
            .send()
            .context("Cannot reach smpd. Check SMP_HOME and start smpd")?;
        let status = response.status();
        let text = response.text()?;
        if !status.is_success() {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                bail!("{}", v["error"].as_str().unwrap_or(&text))
            }
            bail!("HTTP {status} {text}")
        }
        Ok(serde_json::from_str(&text)?)
    }
    pub fn get(&self, path: &str) -> Result<Value> {
        self.request(path, None, &[])
    }
    pub fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.request(path, Some(body), &[])
    }
}

pub fn launch(home: &std::path::Path, api: &Api) -> Result<()> {
    if api.get("capabilities").is_ok() {
        return Ok(());
    }
    let exe =
        std::env::current_exe()?.with_file_name(format!("smpd{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = std::process::Command::new(&exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    use std::process::Stdio;
    let mut daemon = cmd
        .arg("--home")
        .arg(home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| anyhow::anyhow!("无法启动 {} · {e}", exe.display()))?;
    std::thread::spawn(move || {
        let _ = daemon.wait();
    });
    for _ in 0..35 {
        std::thread::sleep(Duration::from_millis(100));
        if api.get("capabilities").is_ok() {
            return Ok(());
        }
    }
    anyhow::bail!("本地服务启动超时，请检查数据目录是否可写")
}
