//! Shared protocol for the local script manager.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use smp_client::{Endpoint, data_dir};

pub const TARGET: &str = env!("SMP_TARGET");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        (1..=100).contains(&name.len())
            && name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')),
        "Expected a name such as files.archive"
    );
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Repeat {
    Count {
        count: u32,
        #[serde(default)]
        delay_ms: u64,
    },
    UntilStopped {
        delay_ms: u64,
    },
}

impl Default for Repeat {
    fn default() -> Self {
        Self::Count {
            count: 1,
            delay_ms: 0,
        }
    }
}

impl Repeat {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !matches!(self, Self::Count { count: 0, .. }),
            "count must be positive"
        );
        ensure!(
            !matches!(self, Self::UntilStopped { delay_ms: 0 }),
            "A continuous loop needs a positive delayMs"
        );
        ensure!(self.delay() <= 31_536_000_000, "delayMs exceeds one year");
        Ok(())
    }

    pub fn delay(&self) -> u64 {
        match self {
            Self::Count { delay_ms, .. } | Self::UntilStopped { delay_ms } => *delay_ms,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub output_schema: Value,
    pub timeout_ms: u64,
    #[serde(default)]
    pub path_inputs: Vec<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifact_inputs: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(untagged, deny_unknown_fields)]
pub enum Binding {
    From { from: String },
    Literal { value: Value },
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub from: String,
    pub equals: Value,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct FlowStep {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel: Option<String>,
    pub id: String,
    pub uses: String,
    #[serde(default)]
    pub input: std::collections::BTreeMap<String, Binding>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Flow {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
    pub steps: Vec<FlowStep>,
    pub output: Binding,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

pub fn capabilities() -> Value {
    json!({
        "product":"RunOnce","mcp":"runonce-mcp --start-service","version": VERSION, "protocol": 1, "hostTarget":TARGET,
        "commands": ["retry","recipe","install-recipe","schedule","schedules","unschedule","commands","add","scan","remove","restore","rollback","capabilities","shutdown","init","bind","try","publish","catalog","search","save","check","start",
                     "history","active","status","stop","events","diagnose","watch","source","resolve","export","import","example","presets","artifacts","artifact","storage","prune"],
        "api":{"base":"/v1","auth":"Bearer from SMP_HOME/endpoint.json","actor":"X-SMP-Actor","requestKey":"Idempotency-Key",
            "get":["schedules","commands","capabilities","catalog?q=…","search?q=…&limit=8","describe?target=…","presets","runs?active=true","runs/{id}","runs/{id}/diagnosis","runs/{id}/artifacts","artifacts/{id}","runs/{id}/source?file=src/main.rs","events?after=0&runId=…","storage"],
            "post":["retry","recipe","recipes","schedules","unschedule","commands","remove","restore","rollback","bindings","releases","trials","presets","checks","exports","imports","runs","runs/{id}/stop","resolutions","example","prune","shutdown"]},
        "taskSchema":{"type":"object","additionalProperties":false,"required":["target"],"properties":{"target":{"type":"string"},"input":{},"repeat":{"type":"object","required":["mode"]}}},
        "runExample":{"target":"preset:daily-report","repeat":{"mode":"until_stopped","delayMs":10000}},
        "handoff":["smp active --json","smp status <id> --json","smp stop <id>","smp diagnose <id> --json","smp events <id> --after <cursor> --json"],
        "flow": {
            "publish": "smp publish flow.json",
            "trial": "smp try flow.json --input input.json --wait",
            "required": ["name", "inputSchema", "steps", "output"],
            "bindings": [{"from": "input.field"}, {"from":"steps.first.output.field"}, {"value": 1}],
            "example": serde_json::from_str::<Value>(include_str!("../templates/archive-flow.json")).unwrap()
        },
        "repeat": [{"mode":"count","count":2,"delayMs":500},
                   {"mode":"until_stopped","delayMs":1000}],
        "migration":{"export":"smp export preset:daily -o daily.smp","import":"smp import daily.smp","trustedRebuild":"smp import daily.smp --rebuild"},
        "promote":"smp publish --from-run <successful-trial-id>",
        "exclusiveResources":{"manifest":{"resources":["desktop","browser.reports"]},"scope":"round","queue":"FIFO","review":"smp resolve <runId> --note <verification>"},
        "stopModes": ["after_round","now"],
        "example": {"target":"files.archive@1","input":{
            "source":{"root":"inbox","relative":"daily.csv"},
            "directory":{"root":"archive","relative":""}
        }}
    })
}

/// Reduce run receipts without dropping controls, terminal state or audit cursors.
pub fn brief(mut value: Value) -> Value {
    if let Some(items) = value.as_array_mut() {
        for item in items {
            *item = brief(item.take());
        }
    } else if value["runId"].is_string() && value["phase"].is_string() {
        let obj = value.as_object_mut().unwrap();
        obj.retain(|k, v| {
            !v.is_null() && !matches!(k.as_str(), "input" | "digest" | "detail" | "steps")
        });
        if value["outcome"] == "failed" {
            value["diagnose"] = json!(format!("smp diagnose {}", value["runId"].as_str().unwrap()));
        }
    }
    value
}
