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

/// Preserve the registering client's interpreter, including virtualenv symlinks.
pub fn resolve_program(cwd: &std::path::Path, program: &str) -> Option<PathBuf> {
    use std::path::Path;
    let path = Path::new(program);
    let find = |file: PathBuf| {
        #[cfg(windows)]
        if file.extension().is_none() {
            let exe = file.with_extension("exe");
            if exe.is_file() {
                return Some(exe);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if file.metadata().ok()?.permissions().mode() & 0o111 == 0 {
                return None;
            }
        }
        file.is_file().then_some(file)
    };
    if path.is_absolute() || path.components().count() > 1 {
        return find(cwd.join(path));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .find_map(|d| find(d.join(program)))
}

pub fn interpreter(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "py" => {
            if cfg!(windows) {
                "python"
            } else {
                "python3"
            }
        }
        "js" | "mjs" | "cjs" => "node",
        "ts" => "tsx",
        "ps1" => "pwsh",
        "sh" => "sh",
        "rb" => "ruby",
        "php" => "php",
        "pl" => "perl",
        "jar" => "java",
        "exe" if cfg!(windows) => "",
        _ => return None,
    })
}

/// Accept either an argv array or a single script path. No project files are created.
pub fn command_spec(cwd: &std::path::Path, argv: &[String]) -> Result<Value> {
    let (first, rest) = argv.split_first().context("Missing command")?;
    let mut program = first.clone();
    let mut args = rest.to_vec();
    let mut entry = None;
    let path = cwd.join(first);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if let Some(runtime) = interpreter(&ext)
        && !runtime.is_empty()
    {
        program = runtime.to_string();
        args.insert(0, first.clone());
        if ext == "jar" {
            args.insert(0, "-jar".into());
        }
        if ext == "ps1" {
            args.insert(0, "-File".into());
        }
        entry = Some(first.clone());
        if ext == "py" {
            let venv = if cfg!(windows) {
                ".venv/Scripts/python.exe"
            } else {
                ".venv/bin/python"
            };
            if cwd.join(venv).is_file() {
                program = cwd.join(venv).to_string_lossy().into_owned();
            }
        }
    } else if path.is_file() && (ext == "exe" || first.contains(['/', '\\'])) {
        program = path.to_string_lossy().into_owned();
    }
    if entry.is_none() {
        let index = if rest
            .first()
            .is_some_and(|a| a.eq_ignore_ascii_case("-file") || a == "-jar")
        {
            1
        } else {
            0
        };
        if let Some(arg) = rest.get(index)
            && !arg.starts_with('-')
            && (cwd.join(arg).is_file()
                || PathBuf::from(arg)
                    .extension()
                    .and_then(|e| e.to_str())
                    .and_then(interpreter)
                    .is_some())
        {
            entry = Some(arg.clone());
        }
    }
    if let Some(resolved) = resolve_program(cwd, &program) {
        program = resolved.to_string_lossy().into_owned();
    }
    Ok(serde_json::json!({"program":program,"args":args,"entry":entry,"cwd":cwd}))
}

pub fn file_registration(path: &std::path::Path, prefix: &str) -> Result<Value> {
    let cwd = path.parent().context("Missing parent")?;
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Invalid file name")?;
    let mut slug = String::new();
    for c in filename.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
            slug.push(c);
        } else {
            slug.push_str(&format!("_{:x}", c as u32));
        }
    }
    if slug.len() > 64 {
        let hash = filename.bytes().fold(2166136261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        slug = format!("{}-{hash:x}", &slug[..54]);
    }
    let spec = command_spec(cwd, &[filename.to_owned()])?;
    Ok(
        serde_json::json!({"name":format!("{prefix}.{slug}"),"description":filename,"command":spec,"expected":0}),
    )
}
