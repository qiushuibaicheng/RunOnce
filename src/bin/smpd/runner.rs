use super::{
    catalog::{self, Definition, Plan, Step},
    db::{self, Phase, Run, StepStatus, Stop, Store},
    flow,
    group::Group,
    resources,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use smp::{Repeat, Task};
use std::{collections::BTreeMap, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::Command,
    sync::watch,
    time::{self, Instant},
};
use uuid::Uuid;

fn prior_request(
    db: &rusqlite::Connection,
    actor: &str,
    key: &str,
    body: &str,
) -> Result<Option<Value>> {
    let prior = db
        .query_row(
            "SELECT body, receipt FROM requests WHERE actor=? AND key=?",
            params![actor, key],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((existing, receipt)) = prior {
        ensure!(existing == body, "REQUEST_KEY_CONFLICT");
        return Ok(Some(serde_json::from_str(&receipt)?));
    }
    Ok(None)
}

pub fn start(
    store: &Store,
    task: Task,
    trial: Option<Definition>,
    request: &db::Mutation<'_>,
) -> Result<Value> {
    start_checked(store, task, trial, request, None, None)
}
pub fn retry(store: &Store, req: &db::Mutation<'_>, id: &str, note: &str) -> Result<Value> {
    ensure!(
        !note.trim().is_empty() && note.len() <= 2048,
        "REVIEW_NOTE_REQUIRED"
    );
    let old = store.run(id)?;
    ensure!(
        matches!(
            old.outcome.as_deref(),
            Some("failed" | "cancelled" | "interrupted")
        ) && !old.revision.starts_with("trial:"),
        "RETRY_PUBLISHED_FAILURE_ONLY"
    );
    ensure!(
        old.detail["needsReview"] != true,
        "RESOLVE_INTERRUPTION_FIRST"
    );
    ensure!(
        !super::command::disabled(store, &old.target)?,
        "TASK_DISABLED"
    );
    let task = Task {
        target: old.revision,
        input: Some(old.input),
        repeat: Some(Repeat::default()),
    };
    start_checked(store, task, None, req, None, Some((id, note)))
}
pub fn start_checked(
    store: &Store,
    task: Task,
    trial: Option<Definition>,
    request: &db::Mutation<'_>,
    signature: Option<&str>,
    retry: Option<(&str, &str)>,
) -> Result<Value> {
    let actor = request.actor;
    let key = request.key;
    let trial_doc = trial.as_ref().map(serde_json::to_string).transpose()?;
    let body = serde_json::to_string(&task)?;
    if trial.is_none()
        && let Some(receipt) = store.transaction(|db| prior_request(db, actor, key, &body))?
    {
        return Ok(receipt);
    }
    let plan = catalog::prepare(store, task, trial)?;
    ensure!(
        plan.blockers.is_empty(),
        "PRECHECK_FAILED {}",
        json!(plan.blockers)
    );
    if let Some(expected) = signature {
        ensure!(
            super::schedule::signature(&plan)? == expected,
            "COMMAND_CHANGED review the schedule"
        );
    }
    let mut run = Run {
        retry_of: retry.map(|(id, _)| id.to_owned()),
        run_id: Uuid::new_v4().to_string(),
        target: plan.task.target.clone(),
        revision: plan.revision.clone(),
        digest: plan.digest.clone(),
        resources: plan
            .steps
            .iter()
            .flat_map(|step| step.release.manifest.resources.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
        blocked_by: Value::Null,
        step: None,
        steps: plan.steps.iter().map(Step::initial_state).collect(),
        input: plan.task.input.clone().unwrap_or_default(),
        repeat: plan.task.repeat.clone().unwrap_or_default(),
        phase: Phase::Queued,
        round: 0,
        round_outcome: None,
        stop_intent: Stop::None,
        next_at: None,
        outcome: None,
        detail: Value::Null,
        created_at: db::now(),
        actor: actor.to_string(),
        cursor: 0,
    };
    let (receipt, created) = store.transaction(|db| {
        // Another client may have submitted the key while the build was being verified.
        if let Some(receipt) = request.prior(db)? {
            return Ok((receipt,false))
        }
        if trial_doc.is_none() && let Some(receipt) = prior_request(db, actor, key, &body)? {
            return Ok((receipt, false));
        }
        let mut payload = json!({"actor":actor,"key":key,"revision":run.revision,"digest":run.digest,
            "hostTarget":smp::TARGET,"input":run.input,"steps":run.steps,"resources":run.resources});
        if let Some((id,note))=retry{
            payload["retryOf"]=json!(id);
            payload["reviewNote"]=json!(note);
        }
        if plan.output.is_none() {
            payload["snapshot"] = json!(plan.steps[0].release.snapshot);
        }
        db::write_run(db, &mut run, "run.queued", payload)?;
        let receipt = run.view();
        if let Some(doc)=trial_doc {
            db.execute("INSERT OR IGNORE INTO trials(revision,doc) VALUES(?,?)",params![run.revision,doc])?;
        }
        request.remember(db,&receipt)?;
        Ok((receipt, true))
    })?;
    if created {
        let store = store.clone();
        tokio::spawn(async move {
            if let Err(e) = drive(&store, &run.run_id, &plan).await {
                eprintln!("runner {}: {e:#}", run.run_id);
                let _ = store.transaction(|db| {
                    let mut current = db::load(db, &run.run_id)?;
                    if current.outcome.is_none() {
                        current.detail = json!({
                            "error":format!("{e:#}"), "needsReview":true,
                            "lastProgress":current.detail
                        });
                        current.finish("interrupted");
                        let payload = json!({"error":e.to_string()});
                        db::write_run(db, &mut current, "run.interrupted", payload)?;
                    }
                    Ok(())
                });
            }
        });
    }
    Ok(receipt)
}

pub fn stop(store: &Store, id: &str, mode: Stop, actor: &str) -> Result<Value> {
    ensure!(mode != Stop::None, "Invalid mode");
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        if run.outcome.is_some() || run.stop_intent == Stop::Now || run.stop_intent == mode {
            return Ok(run.view());
        }
        run.stop_intent = mode;
        if matches!(run.phase, Phase::Waiting | Phase::Queued) {
            resources::release(db, id)?;
            run.finish("stopped");
        }
        let payload = json!({"actor":actor,"mode":run.stop_intent,"outcome":run.outcome});
        db::write_run(db, &mut run, "stop.accepted", payload)?;
        Ok(run.view())
    })
}

enum Next {
    Ended,
    Sleep(u64),
    Run(u64),
}

async fn drive(store: &Store, id: &str, plan: &Plan) -> Result<()> {
    loop {
        let step = store.transaction(|db| {
            let mut run = db::load(db, id)?;
            if run.outcome.is_some() {
                return Ok(Next::Ended);
            }
            let delay = run.next_at.unwrap_or_default().saturating_sub(db::now());
            if delay > 0 {
                return Ok(Next::Sleep(delay));
            }
            ensure!(
                matches!(run.phase, Phase::Queued | Phase::Waiting)
                    && run.stop_intent == Stop::None,
                "Invalid round claim"
            );
            if !resources::claim(db, &mut run)? {
                return Ok(Next::Sleep(200));
            }
            run.phase = Phase::Running;
            run.round += 1;
            run.round_outcome = None;
            run.step = None;
            for state in &mut run.steps {
                state.status = StepStatus::Pending;
            }
            run.next_at = None;
            run.detail = Value::Null;
            db::write_run(db, &mut run, "round.started", Value::Null)?;
            Ok(Next::Run(run.round))
        })?;
        let round = match step {
            Next::Ended => return Ok(()),
            Next::Sleep(ms) => {
                time::sleep(Duration::from_millis(ms.min(500))).await;
                continue;
            }
            Next::Run(round) => round,
        };
        let result = run_steps(store, id, round, plan).await;
        if !settle(store, id, result)? {
            return Ok(());
        }
    }
}

fn claim_step(store: &Store, id: &str, round: u64, index: usize) -> Result<bool> {
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        ensure!(
            run.round == round && matches!(run.phase, Phase::Running),
            "Stale step claim"
        );
        if run.stop_intent == Stop::Now {
            run.step = None;
            finish_round(db, &mut run, Err(anyhow::anyhow!("CANCELLED")))?;
            return Ok(false);
        }
        let state = &mut run.steps[index];
        ensure!(state.status == StepStatus::Pending, "Duplicate step");
        state.status = StepStatus::Running;
        run.step = Some(state.id.clone());
        run.detail = Value::Null;
        let payload = json!({"revision":state.revision,"digest":state.digest});
        db::write_run(db, &mut run, "step.started", payload)?;
        Ok(true)
    })
}

async fn run_steps(store: &Store, id: &str, round: u64, plan: &Plan) -> Result<()> {
    let run = store.run(id)?;
    for target in std::iter::once(&run.target)
        .chain(std::iter::once(&plan.revision))
        .chain(plan.steps.iter().map(|s| &s.release.revision))
    {
        ensure!(
            !super::command::disabled(store, target)?,
            "TASK_DISABLED {target}"
        );
    }
    if plan
        .steps
        .iter()
        .any(|s| s.parallel.is_some() || s.when.is_some())
    {
        return grouped(store, &run, plan).await;
    }
    // A later round must never fall back to values from a previous round.
    let mut outputs = BTreeMap::new();
    for (index, step) in plan.steps.iter().enumerate() {
        if !claim_step(store, id, round, index)? {
            break;
        }
        let input = step.materialize(store, &outputs)?;
        let last = index + 1 == plan.steps.len();
        let finished = execute(store, id, round, step, input, |result| {
            store.transaction(|db| {
                let mut run = db::load(db, id)?;
                record_step(db, &mut run, &result)?;
                if run.stop_intent == Stop::Now || result.is_err() {
                    finish_round(db, &mut run, result)?;
                    return Ok(true);
                }
                let value = result?;
                if !last {
                    outputs.insert(step.id.clone(), value);
                    return Ok(false);
                }
                let output = match &plan.output {
                    Some(binding) => {
                        outputs.insert(step.id.clone(), value);
                        flow::select_output(
                            binding,
                            &run.input,
                            &outputs,
                            plan.output_schema.as_ref(),
                        )
                    }
                    None => Ok(value),
                };
                finish_round(db, &mut run, output)?;
                Ok(true)
            })
        })
        .await?;
        if finished {
            break;
        }
    }
    Ok(())
}

// Adjacent steps with the same group name read only earlier groups. Wait for all
// started siblings before settling the round, even when one sibling fails.
async fn grouped(store: &Store, run: &Run, plan: &Plan) -> Result<()> {
    let id = run.run_id.as_str();
    let mut outputs = BTreeMap::new();
    let mut first = 0;
    while first < plan.steps.len() {
        let group = &plan.steps[first].parallel;
        let mut end = first + 1;
        while end < plan.steps.len() && group.is_some() && plan.steps[end].parallel == *group {
            end += 1;
        }
        let mut ready = vec![];
        for index in first..end {
            let step = &plan.steps[index];
            if let Some(condition) = &step.when {
                let value = flow::bind(
                    &smp::Binding::From {
                        from: condition.from.clone(),
                    },
                    &run.input,
                    &outputs,
                )?;
                if value != condition.equals {
                    store.transaction(|db| {
                        let mut state = db::load(db, id)?;
                        state.step = Some(step.id.clone());
                        state.steps[index].status = StepStatus::Skipped;
                        db::write_run(
                            db,
                            &mut state,
                            "step.skipped",
                            json!({"reason":"condition"}),
                        )
                    })?;
                    continue;
                }
            }
            let input = step
                .materialize(store, &outputs)
                .with_context(|| format!("Input for {}", step.id))?;
            ready.push((index, step.clone(), input));
        }
        let mut jobs = tokio::task::JoinSet::new();
        for (index, step, input) in ready {
            let s = store.clone();
            let rid = id.to_owned();
            let round = run.round;
            jobs.spawn(async move {
                let result = async {
                    let allowed = s.transaction(|db| {
                        let mut current = db::load(db, &rid)?;
                        if current.stop_intent == Stop::Now {
                            return Ok(false);
                        }
                        current.step = Some(step.id.clone());
                        current.steps[index].status = StepStatus::Running;
                        db::write_run(
                            db,
                            &mut current,
                            "step.started",
                            json!({"revision":step.release.revision,"digest":step.release.digest}),
                        )?;
                        Ok(true)
                    })?;
                    ensure!(allowed, "CANCELLED");
                    let mut value = None;
                    execute(&s, &rid, round, &step, input, |res| {
                        value = Some(res);
                        Ok(false)
                    })
                    .await?;
                    value.context("Missing result")?
                }
                .await;
                (index, step.id, result)
            });
        }
        let mut failure = None;
        let mut cleanup_failure = None;
        while let Some(job) = jobs.join_next().await {
            let (index, name, result) = job?;
            store.transaction(|db|{
                let mut current=db::load(db,id)?;
                current.step=Some(name.clone());
                current.steps[index].status=if current.stop_intent==Stop::Now{StepStatus::Cancelled}
                    else if result.is_ok(){StepStatus::Succeeded}else{StepStatus::Failed};
                let data=match &result{Ok(v)=>json!({"output":v}),Err(e)=>json!({"error":format!("{e:#}")})};
                let frame=json!({"status":current.steps[index].status,"revision":current.steps[index].revision,"result":data});
                db::write_run(db,&mut current,"step.result",frame)
            })?;
            match result {
                Ok(value) => {
                    outputs.insert(name, value);
                }
                Err(err) if err.is::<CleanupError>() => cleanup_failure = Some(err),
                Err(err) => {
                    failure.get_or_insert((name, err));
                }
            }
        }
        if let Some(err) = cleanup_failure {
            return Err(err);
        }
        if let Some((name, err)) = failure {
            return store.transaction(|db| {
                let mut state = db::load(db, id)?;
                state.step = Some(name);
                finish_round(db, &mut state, Err(err))
            });
        }
        if store.run(id)?.stop_intent == Stop::Now {
            bail!("CANCELLED")
        }
        first = end;
    }
    let result = flow::select_output(
        plan.output.as_ref().context("Flow output required")?,
        &run.input,
        &outputs,
        plan.output_schema.as_ref(),
    );
    store.transaction(|db| {
        let mut state = db::load(db, id)?;
        finish_round(db, &mut state, result)
    })
}

fn record_step(db: &rusqlite::Connection, run: &mut Run, result: &Result<Value>) -> Result<()> {
    let Some(state) = run
        .steps
        .iter_mut()
        .find(|s| s.status == StepStatus::Running)
    else {
        return Ok(());
    };
    state.status = if run.stop_intent == Stop::Now {
        StepStatus::Cancelled
    } else if result.is_ok() {
        StepStatus::Succeeded
    } else {
        StepStatus::Failed
    };
    let evidence = match result {
        Ok(value) => json!({"output":value}),
        Err(e) => json!({"error":format!("{e:#}")}),
    };
    let data = json!({"status":state.status,"revision":state.revision,"result":evidence});
    db::write_run(db, run, "step.result", data)
}

// Freeze the final result before cleanup. Later stops only block the next round.
fn finish_round(db: &rusqlite::Connection, run: &mut Run, result: Result<Value>) -> Result<()> {
    let outcome = match result {
        Ok(output) => {
            run.detail = json!({"output":output});
            "succeeded"
        }
        Err(error) => {
            run.detail = json!({"error":format!("{error:#}"),"lastProgress":run.detail});
            "failed"
        }
    };
    run.phase = Phase::Cleaning;
    for state in &mut run.steps {
        if state.status == StepStatus::Pending {
            state.status = StepStatus::Skipped;
        }
    }
    let outcome = if run.stop_intent == Stop::Now {
        "cancelled"
    } else {
        outcome
    };
    run.round_outcome = Some(outcome.to_owned());
    let payload = json!({"outcome":run.round_outcome,"detail":run.detail,"steps":run.steps});
    db::write_run(db, run, "round.result", payload)
}

fn record_result(store: &Store, id: &str, result: Result<Value>) -> Result<()> {
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        record_step(db, &mut run, &result)?;
        finish_round(db, &mut run, result)
    })
}

fn settle(store: &Store, id: &str, result: Result<()>) -> Result<bool> {
    if let Err(error) = result {
        if error.is::<CleanupError>() {
            store.transaction(|db| {
                let mut run = db::load(db, id)?;
                run.phase = Phase::Cleaning;
                let detail =
                    json!({"error":error.to_string(),"lastProgress":run.detail,"needsReview":true});
                run.detail = detail.clone();
                db::write_run(db, &mut run, "cleanup.unconfirmed", detail)
            })?;
            return Ok(false);
        }
        // Failures before spawn never enter the normal exit path.
        record_result(store, id, Err(error))?;
    }
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        match run.round_outcome.as_deref() {
            Some("cancelled") => run.finish("cancelled"),
            Some("failed") => run.finish("failed"),
            Some("succeeded") if run.stop_intent != Stop::None => run.finish("stopped"),
            Some("succeeded") => {
                if matches!(run.repeat, Repeat::Count{count,..} if run.round >= count as u64) {
                    run.finish("succeeded");
                } else {
                    run.phase = Phase::Waiting;
                    run.next_at = Some(db::now() + run.repeat.delay());
                }
            }
            _ => bail!("Missing round result"),
        }
        resources::release(db, id)?;
        let payload =
            json!({"outcome": run.outcome, "nextAt":run.next_at, "released":run.resources});
        db::write_run(db, &mut run, "round.settled", payload)?;
        Ok(run.outcome.is_none())
    })
}

#[derive(Debug)]
struct CleanupError(String);
impl std::fmt::Display for CleanupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CLEANUP_UNCONFIRMED: {}", self.0)
    }
}
impl std::error::Error for CleanupError {}

async fn capture(mut stream: impl AsyncRead + Unpin) -> std::io::Result<Value> {
    const MAX: usize = 16 * 1024;
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        total += n;
        data.extend_from_slice(&buf[..n.min(MAX - data.len())]);
    }
    Ok(json!({"text":String::from_utf8_lossy(&data),"truncated":total>MAX}))
}

async fn frame(reader: &mut (impl tokio::io::AsyncBufRead + Unpin)) -> Result<Value> {
    let mut line = String::new();
    reader.take(256 * 1024).read_line(&mut line).await?;
    ensure!(
        line.ends_with('\n'),
        "SDK channel closed or frame exceeds 256 KiB"
    );
    Ok(serde_json::from_str(&line)?)
}

async fn exchange(
    listener: TcpListener,
    key: &str,
    store: &Store,
    id: &str,
    step: &str,
    secrets: &super::secrets::Secrets,
    mut cancel: watch::Receiver<bool>,
) -> Result<Value> {
    let (stream, _) = listener.accept().await?;
    stream.set_nodelay(true)?;
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    ensure!(
        frame(&mut reader).await? == key,
        "Unrecognized SDK connection"
    );
    loop {
        if *cancel.borrow() || store.run(id)?.stop_intent == Stop::Now {
            write.write_all(b"cancel\n").await?;
            bail!("Cancelled")
        }
        write.write_all(b"ok\n").await?;
        let mut msg = tokio::select! {
            _ = cancel.changed() => {
                write.write_all(b"cancel\n").await?;
                bail!("Cancelled")
            },
            msg = frame(&mut reader) => msg?
        };
        secrets.redact(&mut msg);
        let kind = msg["type"].as_str().context("Missing SDK frame type")?;
        match kind {
            "result" | "error" => {
                write.write_all(b"ok\n").await?;
                if kind == "error" {
                    bail!("{}", msg["error"].as_str().unwrap_or("Script failed"))
                }
                return msg.get("output").cloned().context("Missing output");
            }
            "artifact" => {
                let store = store.clone();
                let id = id.to_owned();
                let step = step.to_string();
                tokio::task::spawn_blocking(move || {
                    super::artifacts::register(&store, &id, &step, msg)
                })
                .await??;
            }
            "action.started" | "action.failed" | "action.succeeded" => {
                store.transaction(|db| {
                    let mut run = db::load(db, id)?;
                    if kind == "action.started" {
                        ensure!(run.stop_intent != Stop::Now, "Cancelled")
                    }
                    run.step = Some(step.into());
                    run.detail = msg.clone();
                    db::write_run(db, &mut run, kind, msg.clone())
                })?;
            }
            _ => bail!("Unknown SDK frame"),
        }
    }
}

async fn cleanup(group: &Group) -> Result<()> {
    if !group.empty().map_err(|e| CleanupError(e.to_string()))? {
        group.terminate().map_err(|e| CleanupError(e.to_string()))?;
        for _ in 0..40 {
            if group.empty().map_err(|e| CleanupError(e.to_string()))? {
                break;
            }
            time::sleep(Duration::from_millis(50)).await;
        }
        if !group.empty().map_err(|e| CleanupError(e.to_string()))? {
            return Err(CleanupError("Remaining processes".into()).into());
        }
    }
    Ok(())
}

async fn plain(
    store: &Store,
    id: &str,
    round: u64,
    step: &Step,
    input: Value,
) -> Result<Result<Value>> {
    let spec = step.release.command.as_ref().context("COMMAND_REQUIRED")?;
    let fp = step.fingerprint.as_ref().context("COMMAND_UNCHECKED")?;
    let secrets = super::secrets::Secrets::load(&step.release.manifest.secrets)?;
    let invocation = spec.invocation(fp, &input, &secrets)?;
    let mut process = Command::new(std::env::current_exe()?);
    super::secrets::clear(process.as_std_mut());
    process
        .arg("--run-command")
        .current_dir(&spec.cwd)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    process.process_group(0);
    #[cfg(windows)]
    process.creation_flags(0x08000000);
    let mut child = process.spawn()?;
    let group = Group::attach(&child)?;
    let stdout = tokio::spawn(capture(child.stdout.take().unwrap()));
    let stderr = tokio::spawn(capture(child.stderr.take().unwrap()));
    let started = Instant::now();
    let deadline = started + Duration::from_millis(step.release.manifest.timeout_ms);
    let mut stdin = child.stdin.take().unwrap();
    let permitted=store.transaction(|db|{
        let mut run=db::load(db,id)?;
        if run.stop_intent==Stop::Now{return Ok(false)}
        run.step=Some(step.id.clone());
        db::write_run(db,&mut run,"command.started",json!({"fingerprint":fp,"cwd":spec.cwd,"changed":super::package::hash(fp)?!=step.release.source_digest}))?;
        Ok(true)
    })?;
    if permitted {
        stdin.write_all(&serde_json::to_vec(&invocation)?).await?;
    }
    drop(stdin);
    let mut reason = None;
    let status = loop {
        tokio::select! {
            status=child.wait()=>break status?,
            _=time::sleep_until(deadline)=>reason=Some("TIMEOUT"),
            _=time::sleep(Duration::from_millis(75))=>{
                if store.run(id)?.stop_intent==Stop::Now{reason=Some("CANCELLED");}
            }
        }
        if reason.is_some() {
            group.terminate().map_err(|e| CleanupError(e.to_string()))?;
            break time::timeout(Duration::from_secs(3), child.wait())
                .await
                .map_err(|e| CleanupError(e.to_string()))??;
        }
    };
    cleanup(&group).await?;
    let logs = time::timeout(Duration::from_secs(2), async {
        tokio::join!(stdout, stderr)
    })
    .await
    .map_err(|e| CleanupError(e.to_string()))?;
    let mut payload = json!({"round":round,"step":step.id,"exit":status.code(),"durationMs":started.elapsed().as_millis() as u64,
        "external":true,"reason":reason,"stdout":logs.0??,"stderr":logs.1??});
    let output = (|| {
        if let Some(reason) = reason {
            bail!("{reason}")
        }
        ensure!(status.success(), "PROCESS_EXIT {status}");
        let mut result = if spec.json_output {
            ensure!(payload["stdout"]["truncated"] != true, "OUTPUT_TRUNCATED");
            serde_json::from_str::<Value>(payload["stdout"]["text"].as_str().unwrap_or_default())
                .context("INVALID_JSON_OUTPUT")?
        } else {
            json!({"exitCode":status.code(),"stdout":payload["stdout"]["text"],"truncated":payload["stdout"]["truncated"]})
        };
        secrets.redact(&mut result);
        if !secrets.0.is_empty() && !spec.json_output {
            result["stdout"] = json!("");
        }
        ensure!(
            jsonschema::is_valid(&step.release.manifest.output_schema, &result),
            "INVALID_OUTPUT"
        );
        Ok(result)
    })();
    if !secrets.0.is_empty() {
        for key in ["stdout", "stderr"] {
            payload[key] = json!({"text":"","redacted":true});
        }
    }
    store.transaction(|db| {
        db::event(db, Some(id), "process.exited", payload)?;
        Ok(())
    })?;
    Ok(output)
}

async fn execute(
    store: &Store,
    id: &str,
    round: u64,
    step: &Step,
    input: Value,
    on_result: impl FnOnce(Result<Value>) -> Result<bool>,
) -> Result<bool> {
    if step.release.command.is_some() {
        let output = plain(store, id, round, step, input).await?;
        return on_result(output);
    }
    let snapshot = store.home.join("snapshots").join(&step.release.snapshot);
    let exe = catalog::executable(&snapshot);
    ensure!(
        catalog::digest(&exe)? == step.release.digest,
        "BINARY_MISMATCH"
    );
    let work = tempfile::tempdir_in(&store.home)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let key = Uuid::new_v4().to_string();
    let secrets = super::secrets::Secrets::load(&step.release.manifest.secrets)?;
    let bootstrap = json!({"invocation":Uuid::new_v4().to_string(),"secrets":secrets.0,"port":listener.local_addr()?.port(),"key":key,"round":round,"input":input, "step":step.id});
    let mut command = Command::new(exe);
    super::secrets::clear(command.as_std_mut());
    command
        .current_dir(work.path())
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command.spawn()?;
    let group = Group::attach(&child)?;
    let stdout = tokio::spawn(capture(child.stdout.take().unwrap()));
    let stderr = tokio::spawn(capture(child.stderr.take().unwrap()));
    let mut stdin = child.stdin.take().unwrap();
    let (tx, rx) = watch::channel(false);
    let exchange = async {
        stdin.write_all(format!("{bootstrap}\n").as_bytes()).await?;
        drop(stdin);
        exchange(listener, &key, store, id, &step.id, &secrets, rx).await
    };
    tokio::pin!(exchange);
    let mut result = None;
    let mut reason = None;
    let mut tick = time::interval(Duration::from_millis(75));
    let mut deadline = Instant::now() + Duration::from_millis(step.release.manifest.timeout_ms);
    let status = loop {
        tokio::select! {
            value = &mut exchange, if result.is_none() => {
                result = Some(value);
            }
            status = child.wait() => break status?,
            _ = tick.tick() => {
                let current = Instant::now();
                if reason.is_none() {
                    if current >= deadline || store.run(id)?.stop_intent == Stop::Now {
                        reason = Some(if current >= deadline { "TIMEOUT" } else { "CANCELLED" });
                        tx.send_replace(true);
                        deadline = current + Duration::from_secs(1);
                    }
                } else if current >= deadline {
                    group.terminate().map_err(|e| CleanupError(e.to_string()))?;
                    break time::timeout(Duration::from_secs(3), child.wait()).await
                        .map_err(|e| CleanupError(e.to_string()))??;
                }
            }
        }
    };
    let business_result = (|| {
        if let Some(reason) = reason {
            bail!("{reason}")
        }
        let value =
            result.with_context(|| format!("Script exited without an SDK result ({status})"))??;
        ensure!(status.success(), "Script exited with {status}");
        if let Err(e) = jsonschema::validate(&step.release.manifest.output_schema, &value) {
            bail!("INVALID_OUTPUT {e}")
        }
        Ok(value)
    })();
    let recorded = on_result(business_result);
    cleanup(&group).await?;
    let logs = time::timeout(Duration::from_secs(2), async {
        tokio::join!(stdout, stderr)
    })
    .await
    .map_err(|e| CleanupError(e.to_string()))?;
    let mut payload = json!({"round":round,"step":step.id,"exit":status.code(),"stdout":logs.0??,"stderr":logs.1??});
    if !secrets.0.is_empty() {
        for stream in ["stdout", "stderr"] {
            payload[stream] = json!({"text":"","redacted":true});
        }
    }
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        run.cursor = db::event(db, Some(id), "process.exited", payload)?;
        db.execute(
            "UPDATE runs SET doc=? WHERE id=?",
            params![serde_json::to_string(&run)?, id],
        )?;
        Ok(())
    })?;
    recorded
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deliberately place stop on each side of the result commit. Wall-clock
    // sleeps in the CLI test cannot reliably hit this narrow cleanup window.
    #[test]
    fn stop_preserves_committed_results() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path().to_owned())?;
        for (id, before, fails, expected_round, expected_run) in [
            ("before", true, false, "cancelled", "cancelled"),
            ("after", false, false, "succeeded", "stopped"),
            ("failure", false, true, "failed", "failed"),
        ] {
            let mut run: Run = serde_json::from_value(json!({
                "runId":id, "target":"test","revision":"test@1","digest":"test",
                "input":{}, "repeat":{"mode":"count","count":2},
                "phase":"running","round":1,"stopIntent":"none","createdAt":0,
                "actor":"agent","cursor":0,"detail":null
            }))?;
            store.transaction(|db| db::write_run(db, &mut run, "round.started", Value::Null))?;
            if before {
                stop(&store, id, Stop::Now, "user")?;
            }
            let result = if fails {
                Err(anyhow::anyhow!("failed"))
            } else {
                Ok(json!({"created":true}))
            };
            record_result(&store, id, result)?;
            if !before {
                stop(&store, id, Stop::Now, "user")?;
            }
            assert!(!settle(&store, id, Ok(()))?);
            let final_state = store.run(id)?;
            assert_eq!(final_state.round_outcome.as_deref(), Some(expected_round));
            assert_eq!(final_state.outcome.as_deref(), Some(expected_run));
            if !fails {
                assert_eq!(final_state.detail["output"]["created"], true);
            }
        }
        Ok(())
    }
}
