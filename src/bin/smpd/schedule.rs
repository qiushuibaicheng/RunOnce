use super::{
    App, catalog,
    db::{self, Mutation, Store},
    package, runner,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smp::{Repeat, Task, validate_name};
use std::{
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Schedule {
    name: String,
    task: Task,
    #[serde(default)]
    every_ms: Option<u64>,
    #[serde(default)]
    at: Option<u64>,
    #[serde(default)]
    watch: Option<PathBuf>,
    #[serde(default)]
    stamp: Option<String>,
    #[serde(default)]
    last_run: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    signature: String,
    #[serde(default)]
    pending: Option<String>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    actor: String,
}

fn stamp(file: &Path) -> Result<String> {
    let meta = match file.metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok("missing".into()),
        other => other?,
    };
    ensure!(meta.is_file(), "WATCH_EXPECTED_FILE");
    Ok(format!(
        "{}:{}",
        meta.len(),
        meta.modified()?.duration_since(UNIX_EPOCH)?.as_nanos()
    ))
}

pub fn signature(plan: &catalog::Plan) -> Result<String> {
    let fingerprints: Vec<_> = plan
        .steps
        .iter()
        .map(|s| (&s.release.revision, &s.fingerprint))
        .collect();
    package::hash(&(&plan.revision, fingerprints))
}

fn persist(db: &rusqlite::Connection, s: &Schedule) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO schedules(name,doc) VALUES(?,?)",
        rusqlite::params![s.name, serde_json::to_string(s)?],
    )?;
    Ok(())
}
fn records(store: &Store) -> Result<Vec<Schedule>> {
    store.transaction(|db| {
        let mut q = db.prepare("SELECT doc FROM schedules ORDER BY name")?;
        let mut schedules = vec![];
        for raw in q.query_map([], |r| r.get::<_, String>(0))? {
            schedules.push(serde_json::from_str(&raw?)?);
        }
        Ok(schedules)
    })
}

pub fn list(store: &Store) -> Result<Value> {
    let mut items = vec![];
    for s in records(store)? {
        let mut v = json!(s);
        v["task"].as_object_mut().unwrap().remove("input");
        items.push(v);
    }
    Ok(Value::Array(items))
}

pub fn update(app: &App, req: &Mutation<'_>, body: Value) -> Result<Value> {
    let _guard = app
        .scheduling
        .lock()
        .map_err(|_| anyhow::anyhow!("Schedule lock poisoned"))?;
    if req.op == "unschedule" {
        let name = super::field(&body, "name")?;
        return req.commit(&app.store, |db| {
            let removed = db.execute("DELETE FROM schedules WHERE name=?", [name])? > 0;
            let value = json!({"name":name,"removed":removed,"actor":req.actor});
            db::event(db, None, "schedule.removed", value.clone())?;
            Ok(value)
        });
    }
    let mut s: Schedule = serde_json::from_value(body)?;
    validate_name(&s.name)?;
    let now = db::now();
    ensure!(
        [s.watch.is_some(), s.every_ms.is_some(), s.at.is_some()]
            .into_iter()
            .filter(|v| *v)
            .count()
            == 1,
        "Choose one trigger"
    );
    if let Some(ms) = s.every_ms {
        ensure!(
            (500..=31_536_000_000).contains(&ms),
            "Expected everyMs 500..31536000000"
        );
        s.at = Some(now + ms);
    }
    if let Some(path) = &s.watch {
        ensure!(path.is_absolute(), "ABSOLUTE_PATH_REQUIRED");
        s.stamp = Some(stamp(path)?);
    }
    s.task.repeat = Some(Repeat::default());
    let item = app.store.transaction(|db| db::lookup(db, &s.task.target))?;
    s.task.target = item["ref"]
        .as_str()
        .or_else(|| item["revision"].as_str())
        .context("Missing revision")?
        .to_owned();
    let plan = catalog::prepare(&app.store, s.task.clone(), None)?;
    ensure!(
        plan.blockers.is_empty(),
        "PRECHECK_FAILED {}",
        json!(plan.blockers)
    );
    s.signature = signature(&plan)?;
    s.actor = req.actor.into();
    s.done = false;
    s.last_run = None;
    s.pending = None;
    s.error = None;
    req.commit(&app.store,|db|{
        ensure!(!db.query_row("SELECT EXISTS(SELECT 1 FROM schedules WHERE name=?)",[&s.name],|r|r.get::<_,bool>(0))?,"SCHEDULE_EXISTS");
        persist(db,&s)?;
        let result=json!({"name":s.name,"target":s.task.target,"actor":s.actor,"at":s.at,"watch":s.watch,"everyMs":s.every_ms});
        db::event(db,None,"schedule.created",result.clone())?;
        Ok(result)
    })
}

// Persist a unique key before dispatch. A crash after submitting can recover the
// original receipt, never create a second run for the same firing.
fn fire(app: &App, s: &mut Schedule) -> Result<()> {
    if s.error.is_some() {
        return Ok(());
    }
    if let Some(id) = &s.last_run {
        let run = app.store.run(id)?;
        match run.outcome.as_deref() {
            None => return Ok(()),
            Some("succeeded") => {}
            _ => anyhow::bail!("PREVIOUS_RUN_NEEDS_REVIEW {id}"),
        }
    }
    if s.pending.is_none() {
        if s.done {
            return Ok(());
        }
        let now = db::now();
        if let Some(file) = &s.watch {
            let observed = stamp(file)?;
            if s.stamp.as_ref() == Some(&observed) {
                return Ok(());
            }
            s.stamp = Some(observed);
        } else {
            if s.at.is_none_or(|at| at > now) {
                return Ok(());
            }
            s.at = s.every_ms.map(|ms| now + ms);
            s.done = s.every_ms.is_none();
        }
        s.pending = Some(Uuid::new_v4().to_string());
        app.store.transaction(|db| persist(db, s))?;
    }
    let actor = format!("schedule:{}", s.name);
    let req = Mutation {
        actor: &actor,
        op: "runs",
        key: s.pending.as_deref().unwrap(),
        digest: package::hash(&s.task)?,
    };
    let result = match app.store.transaction(|db| req.prior(db))? {
        Some(prior) => prior,
        None => runner::start_checked(
            &app.store,
            s.task.clone(),
            None,
            &req,
            Some(&s.signature),
            None,
        )?,
    };
    s.last_run = Some(super::field(&result, "runId")?.into());
    s.pending = None;
    app.store.transaction(|db| {
        persist(db, s)?;
        db::event(
            db,
            None,
            "schedule.fired",
            json!({"name":s.name,"runId":s.last_run}),
        )?;
        Ok(())
    })
}

fn tick(app: &App) -> Result<()> {
    let _lock = app
        .scheduling
        .lock()
        .map_err(|_| anyhow::anyhow!("Schedule lock poisoned"))?;
    let _gate = app
        .submissions
        .read()
        .map_err(|_| anyhow::anyhow!("Service gate poisoned"))?;
    if *app.shutdown.borrow() {
        return Ok(());
    }
    for mut s in records(&app.store)? {
        if let Err(e) = fire(app, &mut s) {
            s.error = Some(format!("{e:#}"));
            app.store.transaction(|db| {
                persist(db, &s)?;
                db::event(
                    db,
                    None,
                    "schedule.paused",
                    json!({"name":s.name,"error":s.error}),
                )?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

pub async fn run(app: App) {
    while !*app.shutdown.borrow() {
        let core = app.clone();
        if let Ok(Err(e)) = tokio::task::spawn_blocking(move || tick(&core)).await {
            eprintln!("scheduler: {e:#}");
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}
