use crate::model::{Preset, Run};
use anyhow::Result;
use serde_json::json;
use smp_client::{Api, launch};
use std::{path::PathBuf, sync::mpsc, time::Duration};

pub enum Request {
    Refresh,
    Inspect(String),
    Launch,
    Example,
    Add(Vec<PathBuf>),
    Start { target: String, looping: bool },
    Stop { id: String, now: bool },
}

pub enum Update {
    Snapshot(Result<Vec<Run>>),
    Presets(Vec<Preset>),
    Inspection(Result<serde_json::Value>),
    Submitted(Result<Option<String>>),
    StopResult {
        id: String,
        result: Result<Box<Run>>,
    },
}

fn poll(api: &Api) -> Result<Vec<Run>> {
    Ok(serde_json::from_value(api.get("runs?overview=true")?)?)
}

fn stop(api: &Api, id: &str, now: bool) -> Result<Run> {
    let mode = if now { "now" } else { "after_round" };
    let receipt = api.post(&format!("runs/{id}/stop"), json!({"mode":mode}))?;
    Ok(serde_json::from_value(receipt)?)
}

fn submit(api: &Api, home: &std::path::Path, request: Request) -> Result<Option<String>> {
    match request {
        Request::Launch => launch(home, api)?,
        Request::Add(files) => {
            anyhow::ensure!(
                files.iter().all(|f| f.is_file()
                    && f.extension()
                        .and_then(|e| e.to_str())
                        .and_then(|e| smp_client::interpreter(&e.to_lowercase()))
                        .is_some()),
                "请选择可识别的脚本文件。其他文件可用 smp add 指定启动命令。"
            );
            let items = files
                .iter()
                .map(|path| smp_client::file_registration(path, "local"))
                .collect::<Result<Vec<_>>>()?;
            api.post("commands", json!(items))?;
        }
        Request::Example => {
            api.post("example", json!({}))?;
        }
        Request::Start { target, looping } => {
            let mut body = json!({"target":target});
            if looping {
                body["repeat"] = json!({"mode":"until_stopped","delayMs":10000})
            }
            let receipt = api.post("runs", body)?;
            return Ok(Some(serde_json::from_value(receipt["runId"].clone())?));
        }
        _ => unreachable!(),
    }
    Ok(None)
}

// Only this thread performs blocking HTTP. A stop wakes it immediately, and
// snapshots and receipts reach the window in the order in which they were read.
pub fn connect(home: PathBuf) -> (mpsc::Sender<Request>, async_channel::Receiver<Update>) {
    let (commands, requests) = mpsc::channel();
    let (updates, inbox) = async_channel::bounded(2);
    std::thread::spawn(move || {
        let api = match Api::new(home.clone(), "desktop".into(), None, Duration::from_secs(3)) {
            Ok(api) => api,
            Err(e) => {
                let _ = updates.send_blocking(Update::Snapshot(Err(e)));
                return;
            }
        };
        let mut next_catalog = std::time::Instant::now();
        loop {
            let runs = poll(&api);
            let interval = if runs.is_ok() {
                Duration::from_millis(950)
            } else {
                Duration::from_secs(3)
            };
            let online = runs.is_ok();
            if updates.send_blocking(Update::Snapshot(runs)).is_err() {
                break;
            }
            if online && std::time::Instant::now() >= next_catalog {
                if let Ok(items) = api.get("presets").and_then(|val| {
                    let mut items = serde_json::from_value::<Vec<Preset>>(val)?;
                    if let Ok(commands) = api.get("commands") {
                        items.extend(serde_json::from_value::<Vec<Preset>>(commands)?);
                    }
                    Ok(items)
                }) && updates.send_blocking(Update::Presets(items)).is_err()
                {
                    break;
                }
                next_catalog = std::time::Instant::now() + Duration::from_secs(5);
            }
            match requests.recv_timeout(interval) {
                Ok(Request::Inspect(id)) => {
                    let result = api.get(&format!("runs/{id}/diagnosis"));
                    if updates.send_blocking(Update::Inspection(result)).is_err() {
                        break;
                    }
                }
                Ok(Request::Stop { id, now }) => {
                    let result = stop(&api, &id, now).map(Box::new);
                    if updates
                        .send_blocking(Update::StopResult { id, result })
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(Request::Refresh) => next_catalog = std::time::Instant::now(),
                Ok(request) => {
                    let result = submit(&api, &home, request);
                    if updates.send_blocking(Update::Submitted(result)).is_err() {
                        break;
                    }
                    next_catalog = std::time::Instant::now();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    (commands, inbox)
}
