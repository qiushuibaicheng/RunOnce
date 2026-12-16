// Portable command recipes reference existing files at the destination.
use super::{
    command,
    db::{self, Mutation, Release, Store},
    package,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::{Component, Path};

fn relative(path: &Path) -> Result<String> {
    ensure!(
        path.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir)),
        "RECIPE_EXPECTS_RELATIVE_PATH"
    );
    Ok(path
        .to_str()
        .context("UTF-8 path required")?
        .replace('\\', "/"))
}

pub fn export(store: &Store, target: &str) -> Result<Value> {
    let release: Release =
        store.transaction(|db| Ok(serde_json::from_value(db::lookup(db, target)?)?))?;
    let mut spec = *release.command.context("COMMAND_REQUIRED")?;
    ensure!(
        spec.env.is_empty(),
        "RECIPE_OMITS_ENV use --secret references or remove environment overrides"
    );
    let m = release.manifest;
    spec.program = Path::new(&spec.program)
        .file_name()
        .context("Invalid program")?
        .to_str()
        .context("Invalid program")?
        .to_owned();
    if let Some(path) = &spec.entry {
        let portable = relative(path.strip_prefix(&spec.cwd).unwrap_or(path))?;
        for token in &mut spec.args {
            if Path::new(token) == path {
                token.clone_from(&portable);
            }
        }
        spec.entry = Some(portable.into());
    }
    spec.cwd = ".".into();
    let doc = json!({"format":"runonce.command.v1","task":{"name":m.name,"description":m.description,
        "command":spec,"secrets":m.secrets,"resources":m.resources,"timeoutMs":m.timeout_ms,
        "inputSchema":m.input_schema,"outputSchema":m.output_schema}});
    package::portable(&doc)?;
    Ok(json!({"digest":package::hash(&doc)?,"recipe":doc}))
}

pub fn import(store: &Store, request: &Mutation<'_>, body: Value) -> Result<Value> {
    let doc = &body["file"]["recipe"];
    ensure!(doc["format"] == "runonce.command.v1", "INVALID_RECIPE");
    ensure!(
        body["file"]["digest"] == package::hash(doc)?,
        "RECIPE_DIGEST_MISMATCH"
    );
    package::portable(doc)?;
    let mut task = doc["task"].clone();
    ensure!(
        task.is_object() && task["command"].is_object(),
        "INVALID_RECIPE"
    );
    if let Some(entry) = task["command"]["entry"].as_str() {
        relative(Path::new(entry))?;
    }
    task["expected"] = json!(0);
    task["command"]["cwd"] = body["cwd"].clone();
    if body["program"].is_string() {
        task["command"]["program"] = body["program"].clone();
    }
    if body["name"].is_string() {
        task["name"] = body["name"].clone();
    }
    command::register(store, request, task)
}
