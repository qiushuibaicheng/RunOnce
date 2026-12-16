#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod model;
mod view;
mod worker;

use clap::Parser;
use gpui_kit::{prelude::*, *};
use model::{List, Run};
use std::{path::PathBuf, sync::mpsc};
use worker::{Request, Update};

#[derive(Parser)]
#[command(version, about = "RunOnce 脚本管理")]
struct Args {
    #[arg(long, env = "SMP_HOME")]
    home: Option<PathBuf>,
}

struct Dashboard {
    list: List,
    focus: FocusHandle,
    inspection: Option<serde_json::Value>,
    presets: Vec<model::Preset>,
    tasks: bool,
    busy: bool,
    home: PathBuf,
    commands: mpsc::Sender<Request>,
    connected: Option<bool>,
    pending: Option<String>,
    error: Option<String>,
    refreshing: bool,
}

impl Dashboard {
    fn new(home: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (commands, updates) = worker::connect(home.clone());
        cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |this, cx| {
                        this.receive(update);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            inspection: None,
            list: List::default(),
            presets: vec![],
            tasks: false,
            busy: false,
            home,
            commands,
            connected: None,
            pending: None,
            error: None,
            refreshing: false,
        }
    }

    fn receive(&mut self, update: Update) {
        match update {
            Update::Inspection(result) => {
                self.busy = false;
                match result {
                    Ok(value) => self.inspection = Some(value),
                    Err(e) => self.error = Some(format!("无法读取诊断 · {e}")),
                }
            }
            Update::Presets(presets) => self.presets = presets,
            Update::Submitted(result) => {
                self.busy = false;
                match result {
                    Ok(Some(id)) => {
                        self.tasks = false;
                        self.list.filter = model::Filter::All;
                        self.list.selected = Some(id);
                    }
                    Ok(None) => self.tasks = self.list.runs.is_empty(),
                    Err(e) => self.error = Some(format!("{e:#}").chars().take(320).collect()),
                }
            }
            Update::Snapshot(Ok(runs)) => {
                self.connected = Some(true);
                self.refreshing = false;
                self.list.replace(runs);
            }
            Update::Snapshot(Err(_)) => {
                self.connected = Some(false);
                self.refreshing = false;
            }
            Update::StopResult { id, result } => {
                self.pending = None;
                match result {
                    Ok(receipt) => {
                        let mut runs = std::mem::take(&mut self.list.runs);
                        if let Some(run) = runs.iter_mut().find(|r| r.run_id == id)
                            && receipt.cursor >= run.cursor
                        {
                            *run = *receipt;
                        }
                        self.list.replace(runs);
                    }
                    Err(error) => self.error = Some(format!("停止请求未确认 · {error}")),
                }
            }
        }
    }

    fn stop(&mut self, id: &str, now: bool, cx: &mut Context<Self>) {
        if self.connected != Some(true) || self.pending.is_some() {
            return;
        }
        let Some(run) = self.list.current() else {
            return;
        };
        if run.run_id != id || !run.can_stop(now) {
            return;
        }
        self.list.selected = Some(id.to_owned());
        self.error = None;
        if self
            .commands
            .send(Request::Stop {
                id: id.to_owned(),
                now,
            })
            .is_ok()
        {
            self.pending = Some(id.to_owned());
        } else {
            self.connected = Some(false)
        }
        cx.notify();
    }

    fn request(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.error = None;
        self.busy = self.commands.send(request).is_ok();
        cx.notify();
    }

    fn keys(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.tasks || event.is_held {
            return;
        }
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if key.key == "f8"
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && let Some(id) = self.list.current().map(|r| r.run_id.clone())
        {
            self.stop(&id, modifiers.shift, cx);
            cx.stop_propagation();
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.refreshing {
            self.error = None;
            self.refreshing = self.commands.send(Request::Refresh).is_ok();
            cx.notify();
        }
    }
}

fn main() -> anyhow::Result<()> {
    let home = smp_client::data_dir(Args::parse().home)?;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Light, None, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1060.), px(700.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(850.), px(535.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("RunOnce · 脚本管理".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.activate(true);
                cx.new(|cx| Dashboard::new(home, window, cx))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}
