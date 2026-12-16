use chrono::{DateTime, Local};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct Preset {
    #[serde(rename = "ref")]
    pub reference: String,
    pub target: String,
    pub repeat: Option<Repeat>,
    pub input: Value,
    #[serde(default)]
    pub description: String,
    pub cwd: Option<String>,
    pub entry: Option<String>,
}

impl Preset {
    pub fn title(&self) -> &str {
        self.reference
            .strip_prefix("preset:")
            .unwrap_or(&self.reference)
            .split('@')
            .next()
            .unwrap_or_default()
    }
    pub fn schedule(&self) -> String {
        match self.repeat.as_ref() {
            None => "单次执行".to_owned(),
            Some(r) => match r.count {
                Some(1) => "单次执行".to_owned(),
                Some(n) => format!("共 {n} 轮 · 间隔 {} 秒", r.delay_ms as f64 / 1000.),
                None => format!("持续循环 · 间隔 {} 秒", r.delay_ms as f64 / 1000.),
            },
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub run_id: String,
    pub target: String,
    pub revision: String,
    pub actor: String,
    pub created_at: i64,
    pub phase: String,
    pub outcome: Option<String>,
    pub stop_intent: String,
    pub round: u64,
    pub next_at: Option<i64>,
    pub repeat: Repeat,
    pub step: Option<String>,
    #[serde(default)]
    pub steps: Vec<Step>,
    pub detail: Value,
    #[serde(default)]
    pub blocked_by: Vec<Value>,
    pub cursor: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeat {
    pub count: Option<u64>,
    pub delay_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    pub id: String,
    pub revision: String,
    pub status: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Filter {
    #[default]
    All,
    Active,
    Failed,
}

impl Filter {
    pub fn includes(self, run: &Run) -> bool {
        match self {
            Self::All => true,
            Self::Active => run.active(),
            Self::Failed => run.failed(),
        }
    }
}

impl Run {
    pub fn active(&self) -> bool {
        self.phase != "ended"
    }

    pub fn failed(&self) -> bool {
        matches!(self.outcome.as_deref(), Some("failed" | "interrupted"))
            || self.detail["needsReview"] == true
    }

    pub fn can_stop(&self, now: bool) -> bool {
        self.active()
            && self.stop_intent != "now"
            && (now || self.stop_intent == "none")
            && self.detail["needsReview"] != true
    }

    pub fn status(&self) -> &str {
        if let Some(outcome) = self.outcome.as_deref() {
            return outcome;
        }
        if self.detail["needsReview"] == true {
            return "review";
        }
        match self.stop_intent.as_str() {
            "now" => "cancelling",
            "after_round" => "stopping",
            _ => &self.phase,
        }
    }

    pub fn title(&self) -> &str {
        if self.revision.starts_with("example.daily@")
            && self.target.starts_with("preset:daily-report")
        {
            return "日报归档与备份";
        }
        self.target.strip_prefix("preset:").unwrap_or(&self.target)
    }

    pub fn round_text(&self) -> String {
        if self.phase == "queued" {
            return format!("待执行第 {} 轮", self.round + 1);
        }
        match self.repeat.count {
            Some(1) => "单次执行".into(),
            Some(count) => format!("第 {} / {count} 轮", self.round),
            None => format!("第 {} 轮", self.round),
        }
    }

    pub fn schedule(&self) -> String {
        let ms = self.repeat.delay_ms;
        if self.repeat.count == Some(1) {
            return "单次执行".into();
        }
        if ms == 0 {
            return "连续执行".into();
        }
        let interval = if ms.is_multiple_of(60_000) {
            format!("{} 分钟", ms / 60_000)
        } else if ms.is_multiple_of(1000) {
            format!("{} 秒", ms / 1000)
        } else {
            format!("{ms} 毫秒")
        };
        format!("间隔 {interval}")
    }

    pub fn last_action(&self) -> &Value {
        self.detail.get("lastProgress").unwrap_or(&self.detail)
    }

    pub fn summary(&self) -> Option<String> {
        if !self.revision.starts_with("example.daily@") {
            return None;
        }
        let out = &self.detail["output"];
        let status = if out["created"].as_bool()? {
            "已新增归档和备份"
        } else {
            "内容未变，复用已校验的备份"
        };
        let hash = out["sha256"].as_str()?;
        Some(format!(
            "{}\nSHA-256   {:.16}…   ·   完整路径与摘要可复制",
            status, hash
        ))
    }

    pub fn result(&self) -> Option<String> {
        if let Some(message) = self.detail["error"].as_str() {
            if self.outcome.as_deref() == Some("cancelled")
                && message.eq_ignore_ascii_case("cancelled")
            {
                return Some("当前轮已取消，未执行的步骤已跳过。已完成的操作会保留。".into());
            }
            return Some(message.to_owned());
        }
        self.detail.get("output").map(|output| {
            output
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{output:#}"))
        })
    }
}

pub fn timestamp(ms: i64, format: &str) -> String {
    DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.with_timezone(&Local).format(format).to_string())
        .unwrap_or_else(|| "—".into())
}

#[derive(Default)]
pub struct List {
    pub runs: Vec<Run>,
    pub filter: Filter,
    pub selected: Option<String>,
}

impl List {
    pub fn visible(&self) -> impl Iterator<Item = &Run> {
        self.runs.iter().filter(|r| self.filter.includes(r))
    }

    pub fn current(&self) -> Option<&Run> {
        self.visible()
            .find(|r| Some(&r.run_id) == self.selected.as_ref())
            .or_else(|| self.visible().next())
    }

    pub fn replace(&mut self, runs: Vec<Run>) {
        // Keep an explicitly selected run visible even when it just left the active list.
        if let Some(id) = &self.selected {
            match runs.iter().find(|r| &r.run_id == id) {
                Some(run) if !self.filter.includes(run) => self.filter = Filter::All,
                None => self.selected = None,
                _ => {}
            }
        }
        self.runs = runs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn running(id: &str) -> Run {
        serde_json::from_value(json!({
            "runId":id,"target":"preset:sample","revision":"sample@1","actor":"agent","createdAt":0,"phase":"running",
            "stopIntent":"none","round":1,"repeat":{"delayMs":1000},"detail":null,"cursor":1
        })).unwrap()
    }

    #[test]
    fn retain_selection_across_refresh_and_stop() {
        let mut list = List {
            filter: Filter::Active,
            selected: Some("first".into()),
            ..Default::default()
        };
        let mut a = running("first");
        list.replace(vec![running("other"), a.clone()]);
        assert_eq!(list.current().unwrap().run_id, "first");
        a.stop_intent = "after_round".into();
        assert!(!a.can_stop(false) && a.can_stop(true));
        a.phase = "ended".into();
        a.outcome = Some("stopped".into());
        list.replace(vec![running("other"), a]);
        assert!(list.filter == Filter::All);
        assert_eq!(list.current().unwrap().status(), "stopped");
        assert!(!list.current().unwrap().can_stop(true));
        list.replace(vec![running("other")]);
        assert!(list.selected.is_none());
    }
}
