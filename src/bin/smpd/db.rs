use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smp::{Manifest, Repeat};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone)]
pub struct Store {
    pub home: PathBuf,
    connection: Arc<Mutex<Connection>>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Box<super::command::Spec>>,
    pub manifest: Manifest,
    pub revision: String,
    pub host_target: String,
    pub digest: String,
    pub snapshot: String,
    pub compiler: String,
    #[serde(default)]
    pub source_digest: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Queued,
    Running,
    Waiting,
    Cleaning,
    Ended,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    #[default]
    None,
    AfterRound,
    Now,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Skipped,
    Interrupted,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct StepState {
    pub id: String,
    pub revision: String,
    pub digest: String,
    pub status: StepStatus,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    #[serde(default)]
    pub steps: Vec<StepState>,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub blocked_by: Value,
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    pub run_id: String,
    pub target: String,
    pub revision: String,
    pub digest: String,
    pub input: Value,
    pub repeat: Repeat,
    pub round: u64,
    #[serde(default)]
    pub round_outcome: Option<String>,
    pub phase: Phase,
    pub stop_intent: Stop,
    pub next_at: Option<u64>,
    pub outcome: Option<String>,
    pub detail: Value,
    pub created_at: u64,
    pub actor: String,
    pub cursor: i64,
}

impl Run {
    pub fn finish(&mut self, outcome: &str) {
        for step in &mut self.steps {
            match step.status {
                StepStatus::Pending => step.status = StepStatus::Skipped,
                StepStatus::Running => step.status = StepStatus::Interrupted,
                _ => {}
            }
        }
        self.blocked_by = Value::Null;
        self.phase = Phase::Ended;
        self.outcome = Some(outcome.to_owned());
        self.next_at = None;
    }

    pub fn view(&self) -> Value {
        let mut value = json!(self);
        if self.outcome.is_none() {
            value["stopCommands"] = json!({
                "after_round":format!("smp stop {}",self.run_id),
                "now":format!("smp stop {} --now",self.run_id)
            });
        }
        value
    }
}

pub fn event(db: &Connection, id: Option<&str>, kind: &str, payload: Value) -> Result<i64> {
    db.execute(
        "INSERT INTO events(at,run_id,kind,payload) VALUES(?,?,?,?)",
        params![now(), id, kind, payload.to_string()],
    )?;
    Ok(db.last_insert_rowid())
}

pub fn write_run(db: &Connection, run: &mut Run, kind: &str, payload: Value) -> Result<()> {
    run.cursor = event(
        db,
        Some(&run.run_id),
        kind,
        json!({"round":run.round,"step":run.step,"phase":run.phase,"data":payload}),
    )?;
    db.execute(
        "INSERT INTO runs(id,active,doc) VALUES(?,?,?)
        ON CONFLICT(id) DO UPDATE SET active=excluded.active,doc=excluded.doc",
        params![
            run.run_id,
            run.outcome.is_none(),
            serde_json::to_string(run)?
        ],
    )?;
    Ok(())
}

pub fn load(db: &Connection, id: &str) -> Result<Run> {
    let raw: String = db
        .query_row("SELECT doc FROM runs WHERE id=?", [id], |r| r.get(0))
        .optional()?
        .context("RUN_NOT_FOUND")?;
    Ok(serde_json::from_str(&raw)?)
}

pub fn lookup(db: &Connection, target: &str) -> Result<Value> {
    let raw: String = db
        .query_row(
            "SELECT doc FROM catalog WHERE ref=?1 OR name=?1 ORDER BY rev DESC LIMIT 1",
            [target],
            |r| r.get(0),
        )
        .optional()?
        .with_context(|| format!("TARGET_NOT_FOUND {target}"))?;
    Ok(serde_json::from_str(&raw)?)
}

pub fn next_revision(db: &Connection, name: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT COALESCE(MAX(rev),0)+1 FROM catalog WHERE name=?",
        [name],
        |r| r.get(0),
    )?)
}

pub fn register(db: &Connection, name: &str, rev: i64, value: &Value) -> Result<()> {
    db.execute(
        "INSERT INTO catalog(name,rev,ref,doc) VALUES(?,?,?,?)",
        params![name, rev, format!("{name}@{rev}"), value.to_string()],
    )?;
    Ok(())
}

impl Store {
    pub fn open(home: PathBuf) -> Result<Self> {
        let db = Connection::open(home.join("smp.sqlite3"))?;
        db.execute_batch("
        PRAGMA journal_mode=WAL;
        PRAGMA synchronous=FULL;
        CREATE TABLE IF NOT EXISTS schedules(name TEXT PRIMARY KEY,doc TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS disabled(name TEXT PRIMARY KEY,at INTEGER);
        CREATE TABLE IF NOT EXISTS catalog(name TEXT,rev INTEGER,ref TEXT UNIQUE,doc TEXT,PRIMARY KEY(name,rev));
        CREATE TABLE IF NOT EXISTS bindings(name TEXT PRIMARY KEY,path TEXT);
        CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY,active INTEGER,doc TEXT);
        CREATE TABLE IF NOT EXISTS leases(resource TEXT,owner TEXT,held INTEGER,UNIQUE(resource,owner));
        CREATE INDEX IF NOT EXISTS leases_by_owner ON leases(owner);
        CREATE INDEX IF NOT EXISTS leases_by_resource ON leases(resource);
        CREATE INDEX IF NOT EXISTS runs_by_activity ON runs(active);
        CREATE TABLE IF NOT EXISTS artifacts(id TEXT PRIMARY KEY,run_id TEXT,doc TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS artifacts_by_run ON artifacts(run_id);
        CREATE TABLE IF NOT EXISTS events(seq INTEGER PRIMARY KEY AUTOINCREMENT,at INTEGER,run_id TEXT,kind TEXT,payload TEXT);
        CREATE INDEX IF NOT EXISTS events_by_run ON events(run_id,seq);
        CREATE INDEX IF NOT EXISTS events_by_kind ON events(run_id,kind,seq);
        CREATE TABLE IF NOT EXISTS trials(revision TEXT PRIMARY KEY,doc TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS mutations(actor TEXT,op TEXT,key TEXT,digest TEXT,receipt TEXT, PRIMARY KEY(actor,op,key));
        CREATE TABLE IF NOT EXISTS requests(actor TEXT,key TEXT,body TEXT,receipt TEXT,PRIMARY KEY(actor,key));
        ")?;
        let store = Self {
            home,
            connection: Arc::new(Mutex::new(db)),
        };
        store.transaction(|db| {
            // Drop waiters on restart. Retain claimed leases until external effects
            // and process cleanup have been explicitly reviewed.
            db.execute("DELETE FROM leases WHERE held=0", [])?;
            let mut stmt = db.prepare("SELECT doc FROM runs WHERE active=1")?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for raw in rows {
                let mut run: Run = serde_json::from_str(&raw)?;
                run.finish("interrupted");
                let detail = json!({
                    "error":"SERVICE_RESTARTED", "lastProgress":run.detail, "needsReview":true,
                    "retainedResources":if matches!(run.round,0) { vec![] } else { super::resources::held(db, &run.run_id)? }
                });
                run.detail = detail.clone();
                write_run(db, &mut run, "run.interrupted", detail)?;
            }
            Ok(())
        })?;
        Ok(store)
    }

    pub fn transaction<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut guard = self
            .connection
            .lock()
            .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
        let tx = guard.transaction()?;
        let value = work(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    pub fn run(&self, id: &str) -> Result<Run> {
        self.transaction(|db| load(db, id))
    }

    pub fn list(&self, active: bool, overview: bool) -> Result<Value> {
        self.transaction(|db| {
            let query = if active {
                "SELECT doc FROM runs WHERE active=1 ORDER BY rowid DESC"
            } else if overview {
                // Long-running loops can be older than all 100 recent completions.
                "SELECT doc FROM runs WHERE active=1 OR rowid IN (
                    SELECT rowid FROM runs WHERE active=0 ORDER BY rowid DESC LIMIT 100
                 ) ORDER BY active DESC, rowid DESC"
            } else {
                "SELECT doc FROM runs ORDER BY rowid DESC LIMIT 100"
            };
            let mut stmt = db.prepare(query)?;
            let mut items = Vec::new();
            for raw in stmt.query_map([], |r| r.get::<_, String>(0))? {
                items.push(serde_json::from_str::<Run>(&raw?)?.view());
            }
            Ok(json!(items))
        })
    }

    pub fn presets(&self) -> Result<Value> {
        self.transaction(|db|{
            let mut q=db.prepare("SELECT doc FROM catalog c WHERE name LIKE 'preset:%' AND name NOT IN (SELECT name FROM disabled) AND rev=(SELECT MAX(rev) FROM catalog WHERE name=c.name) ORDER BY name")?;
            let mut items=Vec::new();
            for raw in q.query_map([],|r|r.get::<_,String>(0))?{
                let v:Value=serde_json::from_str(&raw?)?;
                items.push(json!({"ref":v["ref"],"target":v["task"]["target"],"repeat":v["task"]["repeat"],"input":v["task"]["input"]}));
            }
            Ok(json!(items))
        })
    }

    pub fn catalog(&self, query: &str) -> Result<Value> {
        self.transaction(|db| {
            let mut stmt = db.prepare("SELECT doc FROM catalog ORDER BY rowid DESC")?;
            let mut items = Vec::new();
            let q = query.to_lowercase();
            for raw in stmt.query_map([], |r| r.get::<_, String>(0))? {
                let raw = raw?;
                if raw.to_lowercase().contains(&q) {
                    items.push(serde_json::from_str::<Value>(&raw)?);
                }
            }
            Ok(json!(items))
        })
    }

    pub fn events(&self, id: Option<&str>, after: i64) -> Result<Value> {
        self.transaction(|db| {
            ensure!(after >= 0, "Invalid cursor");
            let mut stmt = db.prepare(
                "SELECT seq,at,run_id,kind,payload FROM events
                WHERE seq>?1 AND (?2 IS NULL OR run_id=?2) ORDER BY seq LIMIT 200",
            )?;
            let mut rows = stmt.query(params![after, id])?;
            let mut result = Vec::new();
            let mut cursor = after;
            while let Some(row) = rows.next()? {
                cursor = row.get(0)?;
                result.push(json!({"seq":cursor,"at":row.get::<_,i64>(1)?,
                    "runId":row.get::<_,Option<String>>(2)?,"type":row.get::<_,String>(3)?,
                    "payload":serde_json::from_str::<Value>(&row.get::<_,String>(4)?)?}));
            }
            Ok(json!({"cursor":cursor,"events":result}))
        })
    }
}

pub struct Mutation<'a> {
    pub actor: &'a str,
    pub op: &'a str,
    pub key: &'a str,
    pub digest: String,
}

impl Mutation<'_> {
    pub fn prior(&self, db: &Connection) -> Result<Option<Value>> {
        let row = db
            .query_row(
                "SELECT digest,receipt FROM mutations WHERE actor=? AND op=? AND key=?",
                params![self.actor, self.op, self.key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        if let Some((digest, receipt)) = row {
            ensure!(digest == self.digest, "REQUEST_KEY_CONFLICT");
            return Ok(Some(serde_json::from_str(&receipt)?));
        }
        Ok(None)
    }
    pub fn remember(&self, db: &Connection, receipt: &Value) -> Result<()> {
        db.execute(
            "INSERT INTO mutations(actor,op,key,digest,receipt) VALUES (?,?,?,?,?)",
            params![
                self.actor,
                self.op,
                self.key,
                self.digest,
                receipt.to_string()
            ],
        )?;
        Ok(())
    }
    pub fn commit(
        &self,
        store: &Store,
        work: impl FnOnce(&Connection) -> Result<Value>,
    ) -> Result<Value> {
        store.transaction(|db| {
            if let Some(receipt) = self.prior(db)? {
                return Ok(receipt);
            }
            let value = work(db)?;
            self.remember(db, &value)?;
            Ok(value)
        })
    }
}
