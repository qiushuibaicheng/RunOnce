use super::{Dashboard, Request, Run};
use crate::model::{Filter, timestamp};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable, Icon,
        button::{Button, ButtonVariants},
    },
    prelude::*,
    *,
};

const INK: u32 = 0x1b2935;
const SUB: u32 = 0x62707f;
const LINE: u32 = 0xe3e8ec;
const CANVAS: u32 = 0xf6f8fa;
const TEAL: u32 = 0x087669;
const TINT: u32 = 0xe1f4ef;
const RED: u32 = 0xbb3c35;

fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn text(content: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .text_color(rgb(color))
        .child(content.into())
}
fn icon(name: IconName, size: f32, color: u32) -> Icon {
    Icon::new(name).size(px(size)).text_color(rgb(color))
}

fn status(code: &str) -> (&'static str, IconName, u32, u32) {
    use IconName::*;
    match code {
        "running" => ("执行中", Activity, TEAL, TINT),
        "waiting" => ("等待下轮", Clock, 0x2863ac, 0xe7f0ff),
        "queued" => ("排队中", Hourglass, SUB, 0xeceff3),
        "succeeded" => ("已完成", CircleCheck, TEAL, TINT),
        "failed" => ("失败", CircleX, RED, 0xfdece9),
        "review" => ("待核对", CircleAlert, RED, 0xfdece9),
        "interrupted" => ("已中断", CircleAlert, RED, 0xfdece9),
        "stopping" => ("本轮后停止", CirclePause, 0x915609, 0xfff2d8),
        "cancelling" => ("取消中", CircleStop, 0x915609, 0xfff2d8),
        "cleaning" => ("清理中", Hourglass, SUB, 0xeceff3),
        "stopped" => ("已停止", CircleStop, SUB, 0xeceff3),
        "cancelled" => ("已取消", Ban, SUB, 0xeceff3),
        "skipped" => ("已跳过", ArrowRight, SUB, 0xeceff3),
        _ => ("等待中", CircleDashed, SUB, 0xeceff3),
    }
}

fn badge(code: &str) -> Div {
    let (label, symbol, color, bg) = status(code);
    row()
        .flex_shrink_0()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(rgb(bg))
        .child(icon(symbol, 14., color))
        .child(text(label, 12., color))
}

fn heading(title: &'static str) -> Div {
    text(title, 15., INK).font_weight(FontWeight::SEMIBOLD)
}

fn info(label: &'static str, value: impl Into<SharedString>) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap_1p5()
        .child(text(label, 12., SUB))
        .child(
            text(value, 14., INK)
                .truncate()
                .font_weight(FontWeight::MEDIUM),
        )
}

fn copy_button(id: &'static str, value: String, tip: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .compact()
        .icon(IconName::Copy)
        .tooltip(tip)
        .accessibility_label(tip)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.clone())))
}

impl Dashboard {
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let (label, color) = match self.connected {
            Some(true) => ("本地服务已连接", TEAL),
            Some(false) if self.list.runs.is_empty() => ("本地服务未启动", SUB),
            Some(false) => ("连接中断 · 状态待刷新", RED),
            None => ("正在连接", SUB),
        };
        row()
            .flex_shrink_0()
            .h(px(66.))
            .px_6()
            .justify_between()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .gap_3()
                    .child(
                        row()
                            .size(px(33.))
                            .justify_center()
                            .rounded_lg()
                            .bg(rgb(TEAL))
                            .child(icon(IconName::Terminal, 21., 0xffffff)),
                    )
                    .child(text("RunOnce", 18., INK).font_weight(FontWeight::BOLD))
                    .child(div().h(px(22.)).w(px(1.)).mx_2().bg(rgb(LINE)))
                    .children(
                        [(false, "运行记录"), (true, "快捷任务")]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (tasks, label))| {
                                let active = self.tasks == tasks;
                                row()
                                    .id(("tab", i))
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .cursor_pointer()
                                    .when(active, |c| c.bg(rgb(TINT)))
                                    .when(!active, |c| c.hover(|c| c.bg(rgb(CANVAS))))
                                    .child(
                                        text(label, 14., if active { TEAL } else { SUB })
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.tasks = tasks;
                                        this.refresh(cx);
                                    }))
                            }),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .child(
                        row()
                            .gap_2()
                            .child(div().size(px(7.)).bg(rgb(color)).rounded_full())
                            .child(text(label, 13., color)),
                    )
                    .when(self.connected == Some(false), |c| {
                        c.child(
                            Button::new("launch")
                                .label(if self.busy {
                                    "启动中…"
                                } else {
                                    "启动本地服务"
                                })
                                .disabled(self.busy)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.request(Request::Launch, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::new("refresh")
                            .ghost()
                            .icon(IconName::RefreshCw)
                            .accessibility_label("刷新")
                            .tooltip("刷新")
                            .disabled(self.refreshing)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    ),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.list.current().map(|r| &r.run_id);
        let filters = [
            (Filter::All, "全部"),
            (Filter::Active, "活动"),
            (Filter::Failed, "异常"),
        ];
        let tabs = row().gap_1().p_1().rounded_lg().bg(rgb(0xe9eef2)).children(
            filters
                .into_iter()
                .enumerate()
                .map(|(index, (filter, label))| {
                    let current = self.list.filter == filter;
                    let count = self.list.runs.iter().filter(|r| filter.includes(r)).count();
                    row()
                        .id(("filter", index))
                        .flex_1()
                        .h(px(30.))
                        .justify_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .rounded_md()
                        .when(current, |tab| tab.bg(rgb(0xffffff)).shadow_sm())
                        .child(text(label, 13., if current { INK } else { SUB }))
                        .child(text(
                            count.to_string(),
                            12.,
                            if current { TEAL } else { SUB },
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.list.filter = filter;
                            this.list.selected = None;
                            cx.notify();
                        }))
                }),
        );
        let list = col()
            .id("run-list")
            .flex_1()
            .overflow_y_scroll()
            .px_3()
            .pb_4()
            .gap_1()
            .children(self.list.visible().map(|run| {
                let active = selected == Some(&run.run_id);
                let id = run.run_id.clone();
                let (label, symbol, color, _) = status(run.status());
                let date = timestamp(run.created_at, "%m-%d %H:%M");
                col()
                    .id(SharedString::from(id.clone()))
                    .flex_shrink_0()
                    .rounded_lg()
                    .cursor_pointer()
                    .p_3()
                    .gap_2()
                    .border_1()
                    .border_color(rgb(if active { 0xb8dfd8 } else { CANVAS }))
                    .when(active, |item| item.bg(rgb(0xe6f5f1)))
                    .when(!active, |item| item.hover(|s| s.bg(rgb(0xeef2f5))))
                    .child(
                        row()
                            .gap_2()
                            .child(icon(symbol, 16., color))
                            .child(
                                text(run.title().to_owned(), 14., INK)
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(text(label, 12., color)),
                    )
                    .child(
                        row()
                            .ml(px(24.))
                            .justify_between()
                            .child(text(date, 12., SUB))
                            .child(text(run.round_text(), 12., SUB)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.list.selected = Some(id.clone());
                        cx.notify();
                    }))
            }))
            .when(self.list.visible().next().is_none(), |list| {
                list.child(text("暂无记录", 13., SUB).mt_8().text_center())
            });
        col()
            .w(px(295.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(CANVAS))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(col().p_5().gap_4().child(heading("运行记录")).child(tabs))
            .child(list)
    }

    fn controls(&self, run: &Run, cx: &mut Context<Self>) -> Div {
        let id = run.run_id.clone();
        let cancel_id = id.clone();
        let locked = self.connected != Some(true) || self.pending.is_some();
        let disable_after = locked || !run.can_stop(false);
        let disable_now = locked || !run.can_stop(true);
        let waiting = matches!(run.phase.as_str(), "queued" | "waiting");
        let graceful = if waiting {
            "停止循环"
        } else {
            "本轮后停止"
        };
        row()
            .gap_2()
            .flex_shrink_0()
            .child(
                Button::new(SharedString::from(format!("after-{id}")))
                    .label(graceful)
                    .icon(IconName::CircleStop)
                    .tooltip("F8   保留当前轮，阻止下一轮启动")
                    .disabled(disable_after)
                    .on_click(cx.listener(move |this, _, _, cx| this.stop(&id, false, cx))),
            )
            .child(
                Button::new(SharedString::from(format!("now-{cancel_id}")))
                    .label("立即取消")
                    .icon(IconName::Ban)
                    .danger()
                    .tooltip("Shift + F8   同时取消当前执行中的操作")
                    .disabled(disable_now)
                    .on_click(cx.listener(move |this, _, _, cx| this.stop(&cancel_id, true, cx))),
            )
    }

    fn detail(&self, run: &Run, cx: &mut Context<Self>) -> Div {
        let started = timestamp(run.created_at, "%m-%d %H:%M:%S");
        let title = row()
            .justify_between()
            .gap_3()
            .child(
                text(run.title().to_owned(), 24., INK)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::BOLD),
            )
            .child(badge(run.status()));
        let inspect_id = run.run_id.clone();
        let inspected = self.inspection.as_ref().filter(|data| {
            data["runId"] == run.run_id && data["cursor"].as_u64().is_some_and(|n| n >= run.cursor)
        });
        let showing = inspected.is_some();
        let identity = row()
            .gap_2()
            .child(text("运行 ID", 12., SUB))
            .child(text(run.run_id.clone(), 12., SUB))
            .child(copy_button("copy-id", run.run_id.clone(), "复制运行编号"))
            .child(div().flex_1())
            .child(
                Button::new("inspect")
                    .ghost()
                    .compact()
                    .label(if showing {
                        "收起诊断"
                    } else {
                        "查看诊断"
                    })
                    .disabled(self.connected != Some(true) || self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if showing {
                            this.inspection = None;
                            cx.notify();
                        } else {
                            this.request(Request::Inspect(inspect_id.clone()), cx);
                        }
                    })),
            );
        let summary = row()
            .p_4()
            .bg(rgb(CANVAS))
            .rounded_lg()
            .gap_2()
            .child(info("发起人", run.actor.clone()))
            .child(info("启动时间", started))
            .child(info("执行方式", run.schedule()))
            .child(info("当前轮次", run.round_text()));
        let progress = if self.pending.as_ref() == Some(&run.run_id) {
            "正在提交停止请求".into()
        } else if run.stop_intent == "after_round" {
            "等待本轮完成".into()
        } else if run.stop_intent == "now" {
            "正在取消当前轮".into()
        } else if let Some(blocker) = run.blocked_by.first() {
            let owner = blocker["runId"].as_str().unwrap_or_default();
            format!(
                "等待 {} · 前序任务 {:.8}",
                blocker["resource"].as_str().unwrap_or_default(),
                owner
            )
        } else if let Some(next) = run.next_at {
            format!("下轮 {}", timestamp(next, "%H:%M:%S"))
        } else {
            run.step
                .as_ref()
                .map(|s| format!("当前步骤  {s}"))
                .unwrap_or_else(|| "等待调度".into())
        };
        let steps = col()
            .border_1()
            .border_color(rgb(LINE))
            .rounded_lg()
            .children(run.steps.iter().enumerate().map(|(i, step)| {
                let (label, symbol, color, _) = status(&step.status);
                let action = if run.step.as_ref() == Some(&step.id) {
                    run.last_action()["action"].as_str()
                } else {
                    None
                };
                row()
                    .px_4()
                    .py_3()
                    .gap_3()
                    .border_color(rgb(LINE))
                    .when(i > 0, |r| r.border_t_1())
                    .child(icon(symbol, 18., color))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                text(step.id.clone(), 14., INK)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            )
                            .child(text(step.revision.clone(), 12., SUB).truncate()),
                    )
                    .when_some(action, |r, name| {
                        r.child(text(name.to_owned(), 13., SUB).max_w(px(150.)).truncate())
                    })
                    .child(text(label, 13., color))
            }));
        let content = col()
            .id(SharedString::from(format!("details-{}", run.run_id)))
            .flex_1()
            .overflow_y_scroll()
            .gap_5()
            .pb_6()
            .child(summary)
            .when_some(inspected,|c,report|{
                let needs=report["needsReview"]==true;
                let last=report["lastSuccess"]["action"].as_str().unwrap_or("暂无");
                let writes=report["confirmedWrites"].as_array().map(Vec::len).unwrap_or_default();
                let unknown=report["unknownWrites"].as_array().map(Vec::len).unwrap_or_default();
                let files=report["artifactIds"].as_array().map(Vec::len).unwrap_or_default();
                let code=report["code"].as_str().unwrap_or_default();
                c.child(col().flex_shrink_0().gap_2().rounded_lg().p_4().bg(rgb(if needs{0xfff2d8}else{TINT}))
                    .child(row().justify_between().child(heading(if needs{"请先核对外部影响"}else{"本轮诊断"}))
                        .child(text(code.to_owned(),12.,SUB))
                        .child(copy_button("copy-diagnosis",format!("{report:#}"),"复制诊断给 Agent")))
                    .child(text(format!("最近成功操作   {last}     ·     已确认写入 {writes} 次     ·     待核对 {unknown} 次     ·     文件 {files} 份"),13.,INK).truncate())
                    .children(report["processes"].as_array().into_iter().flatten().map(|p|{
                        let line=|key:&str|p[key]["text"].as_str().unwrap_or_default().trim();
                        let output=if line("stderr").is_empty(){line("stdout")}else{line("stderr")};
                        col().gap_1().child(text(format!("{}   ·   退出码 {}   ·   {} ms   ·   外部写入需另行核对",p["step"].as_str().unwrap_or("main"),p["exit"],p["durationMs"]),13.,INK))
                            .child(text(output.chars().take(480).collect::<String>(),12.,SUB))
                    }))
                    .when(needs,|d|d.child(text("请先检查目标文件或业务回执，再决定是否重新执行。",13.,INK))))
            })
            .child(
                row()
                    .justify_between()
                    .child(heading("执行步骤"))
                    .child(text(run.revision.clone(), 13., SUB).truncate()),
            )
            .when(!run.steps.is_empty(), |c| c.child(steps))
            .when(run.steps.is_empty(), |c| {
                c.child(text("这条历史记录没有步骤明细", 13., SUB))
            })
            .when_some(run.result(), |c, value| {
                let cancelled = run.outcome.as_deref() == Some("cancelled");
                let error = !cancelled && run.detail.get("error").is_some();
                let title = if cancelled {
                    "取消记录"
                } else if error {
                    "错误详情"
                } else if run.active() {
                    "最近一轮结果"
                } else {
                    "执行结果"
                };
                let source = run.last_action()["source"].as_str();
                let action = run.last_action()["action"].as_str().unwrap_or_default();
                let display=run.summary().unwrap_or_else(||value.clone());
                let mut preview: String = display.chars().take(4000).collect();
                if preview.len() < display.len() {
                    preview.push('…')
                }
                c.child(
                    row()
                        .justify_between()
                        .child(heading(title))
                        .child(copy_button("copy-result", value, "复制完整内容")),
                )
                .child(
                    col()
                        .rounded_lg()
                        .p_4()
                        .gap_2()
                        .bg(rgb(if error { 0xfff2f0 } else { CANVAS }))
                        .when_some(source, |c, s| {
                            c.child(
                                text(
                                    format!("{action}   {s}"),
                                    13.,
                                    if error { RED } else { SUB },
                                )
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                        })
                        .child(
                            text(preview, 13., if error { RED } else { INK })
                                .line_height(px(22.))
                                .whitespace_normal(),
                        ),
                )
            });
        col()
            .flex_1()
            .min_w_0()
            .px_7()
            .pt_6()
            .gap_2()
            .child(title)
            .child(identity)
            .when(run.active(), |c| {
                c.child(
                    row()
                        .gap_2()
                        .justify_between()
                        .py_2()
                        .child(text(progress, 13., TEAL).truncate())
                        .child(self.controls(run, cx)),
                )
            })
            .child(content.mt_2())
    }

    fn tasks_panel(&self, cx: &mut Context<Self>) -> Div {
        let disabled = self.connected != Some(true) || self.busy;
        let example = self.presets.iter().any(|p| p.title() == "daily-report");
        let cards = col()
            .id("presets")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_3()
            .pb_6()
            .children(self.presets.iter().enumerate().map(|(i, p)| {
                let once = p.reference.clone();
                let repeat = once.clone();
                let is_example = p.cwd.is_none() && p.title() == "daily-report";
                let title = if is_example {
                    "日报归档与备份".to_owned()
                } else if p.cwd.is_some() && !p.description.is_empty() {
                    p.description.clone()
                } else {
                    p.title().to_owned()
                };
                let needs_args =
                    p.cwd.is_some() && p.input.as_array().is_some_and(|a| !a.is_empty());
                let params = if let Some(dir) = &p.cwd {
                    let info = if needs_args {
                        format!("需先用 smp save 设置参数 {}", p.input)
                    } else {
                        p.description.clone()
                    };
                    format!(
                        "{}   ·   {}   ·   {}",
                        info,
                        dir,
                        p.entry.as_deref().unwrap_or("可执行程序")
                    )
                } else if is_example {
                    "将示例日报归档，并按 SHA-256 校验第二份备份。相同内容只保留一份。".to_owned()
                } else {
                    p.input.to_string()
                };
                let busy = self
                    .list
                    .runs
                    .iter()
                    .any(|r| r.active() && r.target == p.reference);
                col()
                    .flex_shrink_0()
                    .p_5()
                    .gap_2()
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded_lg()
                    .bg(rgb(0xffffff))
                    .child(
                        row()
                            .gap_3()
                            .child(text(title, 17., INK).font_weight(FontWeight::BOLD))
                            .child(
                                text(p.schedule(), 12., TEAL)
                                    .bg(rgb(TINT))
                                    .rounded_md()
                                    .px_2()
                                    .py_1(),
                            ),
                    )
                    .child(text(params, 13., SUB).truncate())
                    .child(
                        row()
                            .mt_2()
                            .gap_2()
                            .child(
                                text(format!("{}   ·   {}", p.reference, p.target), 12., SUB)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .when(busy, |c| c.child(text("正在运行", 13., TEAL)))
                            .child(
                                Button::new(("start-preset", i))
                                    .label("按设定运行")
                                    .icon(IconName::Play)
                                    .disabled(disabled || busy || needs_args)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.request(
                                            Request::Start {
                                                target: once.clone(),
                                                looping: false,
                                            },
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                Button::new(("loop-preset", i))
                                    .label("每 10 秒循环")
                                    .disabled(disabled || busy || needs_args)
                                    .tooltip("立即运行，完成一轮后等待 10 秒，持续至手动停止或失败")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.request(
                                            Request::Start {
                                                target: repeat.clone(),
                                                looping: true,
                                            },
                                            cx,
                                        )
                                    })),
                            ),
                    )
            }));
        col()
            .flex_1()
            .min_w_0()
            .p_7()
            .gap_4()
            .bg(rgb(CANVAS))
            .child(
                row()
                    .justify_between()
                    .child(text("快捷任务", 24., INK).font_weight(FontWeight::BOLD))
                    .child(
                        Button::new("add-script")
                            .label("添加脚本")
                            .disabled(disabled)
                            .tooltip("选择一个或多个现有文件，只登记，不运行")
                            .on_click(cx.listener(|_, _, _, cx| {
                                let dialog = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: true,
                                    prompt: Some("选择脚本".into()),
                                });
                                cx.spawn(async move |this, cx| {
                                    let result = dialog.await;
                                    let _ = this.update(cx, |this, cx| {
                                        match result {
                                            Ok(Ok(Some(files))) if !files.is_empty() => {
                                                this.request(Request::Add(files), cx)
                                            }
                                            Ok(Err(e)) => this.error = Some(e.to_string()),
                                            _ => {}
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                            })),
                    )
                    .when(!example, |c| {
                        c.child(
                            Button::new("example")
                                .label(if self.busy {
                                    "正在准备…"
                                } else {
                                    "加载日报示例"
                                })
                                .disabled(disabled)
                                .on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.request(Request::Example, cx)
                                    }),
                                ),
                        )
                    }),
            )
            .child(text(
                "添加脚本会引用原文件。请仅运行可信代码，在「运行记录」中可查看进度和停止循环。",
                14.,
                SUB,
            ))
            .when(self.presets.is_empty(), |c| {
                c.child(
                    col()
                        .items_center()
                        .p_8()
                        .rounded_lg()
                        .bg(rgb(0xffffff))
                        .gap_3()
                        .child(icon(IconName::Inbox, 27., TEAL))
                        .child(heading("还没有快捷任务"))
                        .child(text(
                            "拖入已有脚本直接添加，或加载示例体验两步归档。",
                            14.,
                            SUB,
                        )),
                )
            })
            .child(cards.into_any_element())
    }

    fn empty(&self, cx: &mut Context<Self>) -> Div {
        let (symbol, title, message) = match self.connected {
            Some(false) => (
                IconName::WifiOff,
                "本地服务未连接",
                "点击右上方的「启动本地服务」，窗口将自动连接。",
            ),
            None => (IconName::RefreshCw, "正在连接本地服务", ""),
            Some(true) if self.list.runs.is_empty() => (
                IconName::Inbox,
                "暂无运行记录",
                "从快捷任务、Agent 或终端启动后，可在这里查看进度和停止循环。",
            ),
            Some(true) => (
                IconName::CircleCheck,
                "暂无匹配记录",
                "可以切换到「全部」查看其他运行。",
            ),
        };
        col()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap_3()
            .px_8()
            .child(
                row()
                    .size(px(58.))
                    .justify_center()
                    .bg(rgb(TINT))
                    .rounded_xl()
                    .child(icon(symbol, 26., TEAL)),
            )
            .child(text(title, 19., INK).font_weight(FontWeight::SEMIBOLD))
            .child(text(message, 14., SUB))
            .when(
                self.connected == Some(true) && self.list.runs.is_empty(),
                |c| {
                    c.child(
                        Button::new("explore")
                            .label("查看快捷任务")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tasks = true;
                                this.refresh(cx)
                            })),
                    )
                },
            )
            .when(self.connected == Some(false), |c| {
                c.child(text(self.home.display().to_string(), 12., SUB))
            })
    }
}

impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let main = if self.tasks {
            self.tasks_panel(cx)
        } else {
            let detail = match self.list.current() {
                Some(run) => self.detail(run, cx),
                None => self.empty(cx),
            };
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.sidebar(cx))
                .child(detail)
        };
        col()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if this.connected == Some(true) && !paths.paths().is_empty() {
                    this.request(Request::Add(paths.paths().to_vec()), cx);
                }
            }))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::keys))
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .child(self.header(cx))
            .when_some(self.error.clone(), |c, error| {
                c.child(text(error, 13., RED).bg(rgb(0xffefef)).px_5().py_2())
            })
            .child(main)
    }
}
