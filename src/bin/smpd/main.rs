mod artifacts;
mod catalog;
mod command;
mod db;
mod discovery;
mod evidence;
mod flow;
mod group;
mod package;
mod recipe;
mod release;
mod resources;
mod runner;
mod schedule;
mod secrets;

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clap::Parser;
use db::Store;
use serde::Deserialize;
use serde_json::{Value, json};
use smp::{Endpoint, Task};
use std::{
    fs::{self, OpenOptions},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Parser)]
struct Args {
    #[arg(long, env = "SMP_HOME")]
    home: Option<PathBuf>,
}

#[derive(Clone)]
struct App {
    store: Store,
    scheduling: Arc<Mutex<()>>,
    builds: Arc<Mutex<()>>,
    token: Arc<String>,
    instance: String,
    shutdown: tokio::sync::watch::Sender<bool>,
    submissions: Arc<std::sync::RwLock<()>>,
}

fn respond(result: Result<Value>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(error) => {
            let message = format!("{error:#}");
            let status = if message == "RUN_NOT_FOUND" {
                StatusCode::NOT_FOUND
            } else if message == "REQUEST_KEY_CONFLICT" {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({"error":message}))).into_response()
        }
    }
}

async fn authorize(State(app): State<App>, request: Request, next: Next) -> Response {
    if request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        != Some(app.token.as_str())
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Filter {
    active: bool,
    overview: bool,
    after: i64,
    run_id: Option<String>,
    q: String,
    limit: Option<usize>,
    target: String,
}

async fn search(State(app): State<App>, Query(f): Query<Filter>) -> Response {
    respond(
        app.store
            .transaction(|db| discovery::search(db, &f.q, f.limit.unwrap_or(8))),
    )
}
async fn describe(State(app): State<App>, Query(f): Query<Filter>) -> Response {
    respond(
        app.store
            .transaction(|db| discovery::describe(db, &f.target)),
    )
}
async fn catalog_list(State(app): State<App>, Query(f): Query<Filter>) -> Response {
    respond(app.store.catalog(&f.q))
}
async fn runs(State(app): State<App>, Query(f): Query<Filter>) -> Response {
    respond(app.store.list(f.active, f.overview))
}
async fn events(State(app): State<App>, Query(f): Query<Filter>) -> Response {
    respond(app.store.events(f.run_id.as_deref(), f.after))
}
async fn status(State(app): State<App>, Path(id): Path<String>) -> Response {
    respond(app.store.run(&id).map(|r| r.view()))
}

#[derive(Deserialize)]
struct SourceQuery {
    file: String,
    step: Option<String>,
}

async fn source(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(q): Query<SourceQuery>,
) -> Response {
    respond(catalog::source(&app.store, &id, &q.file, q.step.as_deref()))
}

async fn diagnose(State(app): State<App>, Path(id): Path<String>) -> Response {
    respond(evidence::diagnosis(&app.store, &id))
}

async fn artifact(State(app): State<App>, Path(id): Path<String>) -> Response {
    respond(
        tokio::task::spawn_blocking(move || artifacts::get(&app.store, &id))
            .await
            .unwrap_or_else(|e| Err(e.into())),
    )
}

fn field<'a>(body: &'a Value, name: &str) -> Result<&'a str> {
    body[name]
        .as_str()
        .with_context(|| format!("Expected string field {name}"))
}

fn submit(app: &App, operation: &str, actor: &str, key: &str, body: Value) -> Result<Value> {
    let store = &app.store;
    if operation == "shutdown" {
        let _closing = app
            .submissions
            .try_write()
            .map_err(|_| anyhow::anyhow!("REQUESTS_IN_PROGRESS"))?;
        ensure!(
            store.list(true, false)? == json!([]),
            "ACTIVE_RUNS_STOP_FIRST"
        );
        store.transaction(|db| db::event(db, None, "service.shutdown", json!({"actor":actor})))?;
        app.shutdown.send_replace(true);
        return Ok(json!({"stopping":true,"instance":app.instance}));
    }
    let _gate = app
        .submissions
        .read()
        .map_err(|_| anyhow::anyhow!("Service gate poisoned"))?;
    ensure!(!*app.shutdown.borrow(), "SERVICE_SHUTTING_DOWN");
    let request = db::Mutation {
        actor,
        op: operation,
        key,
        digest: package::hash(&body)?,
    };
    if let Some(receipt) = store.transaction(|db| request.prior(db))? {
        return Ok(receipt);
    }
    match operation {
        "schedules" | "unschedule" => schedule::update(app, &request, body),
        "recipe" => recipe::export(store, field(&body, "target")?),
        "recipes" => recipe::import(store, &request, body),
        "retry" => runner::retry(
            store,
            &request,
            field(&body, "runId")?,
            field(&body, "note")?,
        ),
        "commands" => command::register(store, &request, body),
        "remove" | "restore" => command::set_enabled(
            store,
            &request,
            field(&body, "name")?,
            operation == "restore",
        ),
        "rollback" => command::rollback(store, &request, field(&body, "revision")?),
        "resolutions" => {
            resources::resolve(store, field(&body, "runId")?, field(&body, "note")?, actor)
        }
        "bindings" => catalog::bind(
            store,
            field(&body, "root")?,
            field(&body, "path")?.as_ref(),
            &request,
        ),
        "presets" => catalog::save(
            store,
            field(&body, "name")?,
            serde_json::from_value(body["task"].clone())?,
            &request,
            serde_json::from_value(body["expected"].clone())?,
            body["description"].as_str().unwrap_or_default(),
        ),
        "prune" => evidence::prune(
            store,
            &request,
            body["days"].as_u64().context("Expected retention days")?,
            body["apply"] == true,
        ),
        "example" => package::example(store, &request),
        "exports" => package::export(
            store,
            field(&body, "target")?,
            body["sourceOnly"] == true,
            actor,
        ),
        "imports" => {
            let rebuild = body["rebuild"] == true;
            let _guard = app
                .builds
                .lock()
                .map_err(|_| anyhow::anyhow!("Build lock poisoned"))?;
            let mut data = body;
            package::import(store, &request, data["package"].take(), rebuild)
        }
        "checks" => {
            let plan = catalog::prepare(store, serde_json::from_value(body)?, None)?;
            let steps: Vec<_> = plan
                .steps
                .iter()
                .map(|s| {
                    json!({
                        "kind":if s.release.command.is_some(){"command"}else{"sdk"},
                        "when":s.when,"parallel":s.parallel,
                        "entryChanged":s.fingerprint.as_ref().is_some_and(|fp|package::hash(fp).ok().as_ref()!=Some(&s.release.source_digest)),
                        "id":s.id,"revision":s.release.revision,"deferred":s.deferred_fields(), "resources":s.release.manifest.resources
                    })
                })
                .collect();
            Ok(
                json!({"hostTarget":smp::TARGET,"target":plan.task.target,"revision":plan.revision,
                "repeat":plan.task.repeat,"ready":plan.blockers.is_empty(),"steps":steps,"blockers":plan.blockers}),
            )
        }
        "releases" | "trials" => {
            let trial = operation == "trials";
            ensure!(
                ["flow", "directory", "fromRun"]
                    .iter()
                    .filter(|k| body.get(**k).is_some())
                    .count()
                    == 1,
                "Choose one script directory, flow or trial run"
            );
            let from_run = body.get("fromRun").and_then(Value::as_str);
            let definition = if let Some(id) = from_run {
                ensure!(!trial, "Cannot try a trial");
                release::verified_trial(store, id)?
            } else if let Some(value) = body.get("flow") {
                let flow = serde_json::from_value(value.clone())?;
                catalog::Definition::Flow(store.transaction(|db| flow::prepare(db, flow))?)
            } else {
                let _guard = app
                    .builds
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Build lock poisoned"))?;
                if let Some(receipt) = store.transaction(|db| request.prior(db))? {
                    return Ok(receipt);
                }
                catalog::Definition::Script(catalog::build(
                    store,
                    field(&body, "directory")?.as_ref(),
                )?)
            };
            if !trial {
                return release::publish(store, &request, definition, from_run);
            }
            let target = match &definition {
                catalog::Definition::Script(s) => s.revision.clone(),
                catalog::Definition::Flow(f) => f.revision.clone(),
            };
            let task = Task {
                target,
                input: body.get("input").cloned(),
                repeat: None,
            };
            runner::start(store, task, Some(definition), &request)
        }
        "runs" => runner::start(store, serde_json::from_value(body)?, None, &request),
        _ => anyhow::bail!("Unknown operation"),
    }
}

fn actor(headers: &HeaderMap) -> String {
    headers
        .get("x-smp-actor")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("local")
        .to_string()
}

async fn submit_request(
    State(app): State<App>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let operation = uri.path().trim_start_matches("/v1/").to_owned();
    let actor = actor(&headers);
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let result = tokio::task::spawn_blocking(move || {
        let result = submit(&app, &operation, &actor, &key, body);
        if let Err(e) = &result {
            let _ = app.store.transaction(|db| {
                db::event(
                    db,
                    None,
                    "request.rejected",
                    json!({
                        "actor":actor,"operation":operation,"key":key,"error":format!("{e:#}")
                    }),
                )
            });
        }
        result
    })
    .await;
    respond(result.unwrap_or_else(|e| Err(e.into())))
}

async fn stop(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    respond(
        serde_json::from_value(body["mode"].clone())
            .map_err(Into::into)
            .and_then(|mode| runner::stop(&app.store, &id, mode, &actor(&headers))),
    )
}

fn main() -> Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run-command")) {
        return command::child();
    }
    serve()
}
#[tokio::main]
async fn serve() -> Result<()> {
    let home = smp::data_dir(Args::parse().home)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(&home)?;
    let home = home.canonicalize()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            fs::metadata(&home)?.permissions().mode() & 0o022 == 0,
            "Choose a private SMP_HOME directory"
        );
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(home.join("service.lock"))?;
    lock.try_lock()
        .context("Another smpd owns this data directory")?;
    let store = Store::open(home.clone())?;
    let token = Uuid::new_v4().to_string();
    let (shutdown, mut signal) = tokio::sync::watch::channel(false);
    let app = App {
        shutdown,
        submissions: Default::default(),
        instance: Uuid::new_v4().to_string(),
        store,
        token: Arc::new(token.clone()),
        scheduling: Default::default(),
        builds: Default::default(),
    };
    let router = Router::new()
        .route(
            "/v1/capabilities",
            get(|State(app): State<App>, headers: HeaderMap| async move {
                let mut value = smp::capabilities();
                value["instance"] = json!(app.instance);
                value["workspace"] = json!(app.store.home);
                value["actor"] = json!(actor(&headers));
                value["identity"] = json!("local_bearer");
                Json(value)
            }),
        )
        .route(
            "/v1/schedules",
            get(|State(app): State<App>| async move { respond(schedule::list(&app.store)) })
                .post(submit_request),
        )
        .route(
            "/v1/commands",
            get(|State(app): State<App>| async move { respond(command::list(&app.store)) })
                .post(submit_request),
        )
        .route("/v1/search", get(search))
        .route("/v1/describe", get(describe))
        .route("/v1/catalog", get(catalog_list))
        .route(
            "/v1/storage",
            get(|State(app): State<App>| async move { respond(evidence::storage(&app.store)) }),
        )
        .route("/v1/artifacts/{id}", get(artifact))
        .route(
            "/v1/runs/{id}/artifacts",
            get(
                |State(app): State<App>, Path(id): Path<String>| async move {
                    respond(artifacts::list(&app.store, &id))
                },
            ),
        )
        .route(
            "/v1/presets",
            get(|State(app): State<App>| async move { respond(app.store.presets()) })
                .post(submit_request),
        )
        .route("/v1/runs", get(runs).post(submit_request))
        .route("/v1/runs/{id}", get(status))
        .route("/v1/runs/{id}/diagnosis", get(diagnose))
        .route("/v1/runs/{id}/source", get(source))
        .route("/v1/runs/{id}/stop", post(stop))
        .route("/v1/events", get(events))
        .route(
            "/v1/imports",
            post(submit_request).layer(axum::extract::DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .route("/v1/{operation}", post(submit_request))
        .layer(middleware::from_fn_with_state(app.clone(), authorize))
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    ensure!(port != 0);
    let mut endpoint = tempfile::NamedTempFile::new_in(&home)?;
    serde_json::to_writer(&mut endpoint, &Endpoint { port, token })?;
    endpoint.persist(home.join("endpoint.json"))?;
    eprintln!("smpd listening on 127.0.0.1:{port} ({})", home.display());
    tokio::spawn(schedule::run(app));
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = signal.changed().await;
        })
        .await?;
    let _ = fs::remove_file(home.join("endpoint.json"));
    Ok(())
}
