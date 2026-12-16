use super::db::{self, Release, StepState, StepStatus, Store};
use super::flow;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use smp::Binding;
use smp::{Manifest, TARGET, Task, validate_name};
use std::collections::BTreeMap;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

pub fn executable(snapshot: &Path) -> PathBuf {
    snapshot.join(format!("smp-script{}", std::env::consts::EXE_SUFFIX))
}

pub fn source(store: &Store, id: &str, file: &str, step: Option<&str>) -> Result<Value> {
    let run = store.run(id)?;
    let selected = step
        .or(run.step.as_deref())
        .or_else(|| run.steps.first().map(|s| s.id.as_str()));
    let revision = match selected {
        Some(id) => {
            &run.steps
                .iter()
                .find(|s| s.id == id)
                .context("UNKNOWN_STEP")?
                .revision
        }
        None => &run.revision,
    };
    let snapshot = if let Some(snapshot) = revision.strip_prefix("trial:") {
        snapshot.to_owned()
    } else {
        let release = store.transaction(|db| db::lookup(db, revision))?;
        ensure!(
            release.get("command").is_none(),
            "EXTERNAL_SOURCE_NOT_SNAPSHOTTED"
        );
        release["snapshot"]
            .as_str()
            .context("Missing snapshot")?
            .to_owned()
    };
    let root = store
        .home
        .join("snapshots")
        .join(snapshot)
        .join("source")
        .canonicalize()?;
    let path = root.join(file).canonicalize()?;
    ensure!(
        path.starts_with(&root) && path.is_file(),
        "Invalid source path"
    );
    ensure!(
        path.metadata()?.len() < 1024 * 1024,
        "Source file too large"
    );
    Ok(
        json!({"revision":revision,"step":selected, "file":file, "source":fs::read_to_string(path)?}),
    )
}

pub fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &dst.join(name))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), dst.join(name))?;
        } else {
            bail!("Unsupported entry {}", entry.path().display())
        }
    }
    Ok(())
}

pub fn validate_manifest(manifest: &Manifest) -> Result<()> {
    validate_name(&manifest.name)?;
    ensure!(manifest.resources.len() <= 64, "TOO_MANY_RESOURCES");
    for name in &manifest.secrets {
        ensure!(
            (1..=64).contains(&name.len())
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "Invalid secret name {name}"
        );
    }
    for key in &manifest.artifact_inputs {
        ensure!(!manifest.path_inputs.contains(key), "AMBIGUOUS_INPUT {key}");
    }
    for resource in &manifest.resources {
        validate_name(resource)?;
    }
    ensure!(
        (1..=86_400_000).contains(&manifest.timeout_ms),
        "Invalid timeoutMs"
    );
    ensure!(
        manifest.targets.is_empty() || manifest.targets.iter().any(|t| t == TARGET),
        "UNSUPPORTED_PLATFORM {TARGET}"
    );
    jsonschema::validator_for(&manifest.input_schema).map_err(|e| anyhow::anyhow!("{e}"))?;
    jsonschema::validator_for(&manifest.output_schema).map_err(|e| anyhow::anyhow!("{e}"))?;

    Ok(())
}

pub fn compile(store: &Store, root: &Path) -> Result<(String, String)> {
    let project = root.join("source");
    let build_dir = store.home.join("build-cache");
    let mut cargo = Command::new("cargo");
    super::secrets::clear(&mut cargo);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cargo, 0x08000000);
    let output = cargo
        .current_dir(&project)
        .args([
            "build",
            "--locked",
            "--release",
            "--bin",
            "smp-script",
            "--target",
            TARGET,
            "--target-dir",
        ])
        .arg(&build_dir)
        .output()
        .context("Cargo required to build scripts")?;
    ensure!(
        output.status.success(),
        "BUILD_FAILED {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = executable(root);
    fs::copy(executable(&build_dir.join(TARGET).join("release")), &path)?;
    let digest = digest(&path)?;
    let mut rustc = Command::new("rustc");
    super::secrets::clear(&mut rustc);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut rustc, 0x08000000);
    let compiler = String::from_utf8(rustc.arg("-V").output()?.stdout)?
        .trim()
        .to_owned();
    Ok((digest, compiler))
}

pub fn build(store: &Store, directory: &Path) -> Result<Release> {
    ensure!(
        directory.is_absolute(),
        "Expected an absolute project directory"
    );
    let source = directory.canonicalize()?;
    ensure!(
        !store.home.canonicalize()?.starts_with(&source),
        "Script directory contains service data"
    );
    for name in ["Cargo.toml", "Cargo.lock", "src/main.rs", "script.json"] {
        ensure!(source.join(name).is_file(), "Missing {name}");
    }
    let scratch = tempfile::tempdir_in(&store.home)?;
    let project = scratch.path().join("source");
    // Only package build inputs. Local examples, credentials and unrelated data stay outside releases.
    fs::create_dir(&project)?;
    for name in ["Cargo.toml", "Cargo.lock", "script.json"] {
        fs::copy(source.join(name), project.join(name))?;
    }
    for name in ["src", "sdk"] {
        copy_tree(&source.join(name), &project.join(name))?;
    }
    let manifest: Manifest = serde_json::from_slice(&fs::read(project.join("script.json"))?)?;
    validate_manifest(&manifest)?;
    let source_digest = super::package::source_digest(&project)?;
    let (digest, compiler) = compile(store, scratch.path())?;
    ensure!(
        source_digest == super::package::source_digest(&project)?,
        "SOURCE_CHANGED_DURING_BUILD"
    );
    let snapshot = Uuid::new_v4().to_string();
    let dest = store.home.join("snapshots").join(&snapshot);
    fs::create_dir_all(dest.parent().unwrap())?;
    let release = Release {
        command: None,
        revision: format!("trial:{snapshot}"),
        manifest,
        host_target: TARGET.into(),
        digest,
        snapshot,
        compiler,
        source_digest,
    };
    fs::rename(scratch.path(), &dest)?;
    Ok(release)
}

pub fn bind(store: &Store, name: &str, path: &Path, request: &db::Mutation<'_>) -> Result<Value> {
    validate_name(name)?;
    ensure!(
        path.is_absolute() && path.is_dir(),
        "Select an existing absolute directory"
    );
    let root = path.canonicalize()?;
    let root = root.to_str().context("Invalid UTF-8 path")?;
    let actor = request.actor;
    request.commit(store, |db| {
        db.execute(
            "INSERT INTO bindings(name,path) VALUES(?,?)
                   ON CONFLICT(name) DO UPDATE SET path=excluded.path",
            params![name, root],
        )?;
        let result = json!({"actor":actor,"root":name,"path":root});
        db::event(db, None, "path.bound", result.clone())?;
        Ok(result)
    })
}

fn resolve_path(db: &Connection, value: &Value) -> Result<PathBuf> {
    let name = value["root"].as_str().context("Missing root")?;
    let relative = value["relative"]
        .as_str()
        .context("Missing relative path")?;
    let raw: String = db
        .query_row("SELECT path FROM bindings WHERE name=?", [name], |r| {
            r.get(0)
        })
        .optional()?
        .with_context(|| format!("PATH_UNBOUND {name}"))?;
    let root = PathBuf::from(raw);
    ensure!(
        root.is_dir() && root.canonicalize()? == root,
        "ROOT_CHANGED {name}"
    );
    let mut current = root.clone();
    ensure!(
        !relative.contains(['\\', ':']),
        "Use forward slashes in relative paths"
    );
    for part in Path::new(relative).components() {
        let Component::Normal(part) = part else {
            bail!("INVALID_RELATIVE_PATH")
        };
        current.push(part);
        match current.symlink_metadata() {
            Ok(_) => ensure!(
                current.canonicalize()?.starts_with(&root),
                "PATH_ESCAPES_ROOT"
            ),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(current)
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum Definition {
    Script(Release),
    Flow(flow::Published),
}

pub struct Plan {
    pub task: Task,
    pub revision: String,
    pub digest: String,
    pub steps: Vec<Step>,
    pub output: Option<Binding>,
    pub output_schema: Option<Value>,
    pub blockers: Vec<Value>,
}

#[derive(Clone)]
pub struct Step {
    pub when: Option<smp::Condition>,
    pub parallel: Option<String>,
    pub fingerprint: Option<super::command::Fingerprint>,
    pub id: String,
    pub release: Release,
    input: Value,
    deferred: BTreeMap<String, Binding>,
    paths: BTreeMap<String, PathBuf>,
}

impl Step {
    pub fn initial_state(&self) -> StepState {
        StepState {
            id: self.id.clone(),
            revision: self.release.revision.clone(),
            digest: self.release.digest.clone(),
            status: StepStatus::Pending,
        }
    }

    pub fn deferred_fields(&self) -> Vec<&str> {
        self.deferred.keys().map(String::as_str).collect()
    }

    pub fn materialize(&self, store: &Store, outputs: &BTreeMap<String, Value>) -> Result<Value> {
        let mut input = self.input.clone();
        for (name, binding) in &self.deferred {
            input[name] = flow::bind(binding, &Value::Null, outputs)
                .with_context(|| format!("input.{name}"))?;
        }
        let manifest = &self.release.manifest;
        if let Err(e) = jsonschema::validate(&manifest.input_schema, &input) {
            bail!("INVALID_INPUT {} {e}", e.instance_path)
        }
        for name in &manifest.artifact_inputs {
            input[name] = super::artifacts::resolve(store, &input[name])?;
        }
        store.transaction(|db| {
            for name in &manifest.path_inputs {
                let path = resolve_path(db, &input[name])?;
                if let Some(expected) = self.paths.get(name) {
                    ensure!(expected == &path, "BINDING_CHANGED {name}");
                }
                input[name] = json!(path);
            }
            Ok(())
        })?;
        Ok(input)
    }

    fn preflight(&mut self, store: &Store, blockers: &mut Vec<Value>) -> Result<()> {
        let release = &self.release;
        if let Some(command) = &release.command {
            match command.inspect(){
                Ok(fingerprint)=>{
                if command.pin && super::package::hash(&fingerprint)?!=release.source_digest{
                    blockers.push(json!({"step":self.id,"code":"PIN_MISMATCH"}));
                }
                self.fingerprint=Some(fingerprint);
            }
                Err(e)=>blockers.push(json!({"step":self.id,"code":e.to_string().split_whitespace().next(),"message":format!("{e:#}")}))
            }
        } else {
            let path = executable(&store.home.join("snapshots").join(&release.snapshot));
            match digest(&path) {
                Err(_) => blockers.push(json!({"step":self.id,"code":"BUILD_UNAVAILABLE"})),
                Ok(_) if release.host_target != TARGET => {
                    blockers.push(json!({"step":self.id,"code":"UNSUPPORTED_PLATFORM"}))
                }
                Ok(d) if d != release.digest => {
                    blockers.push(json!({"step":self.id,"code":"BINARY_MISMATCH"}))
                }
                _ => {}
            }
        }
        let manifest = &release.manifest;
        for key in &manifest.secrets {
            if super::secrets::value(key).is_none() {
                blockers.push(json!({"step":self.id,"code":"SECRET_MISSING","key":key}));
            }
        }
        for name in &manifest.artifact_inputs {
            if !self.deferred.contains_key(name)
                && let Err(e) = super::artifacts::resolve(store, &self.input[name])
            {
                blockers.push(json!({"step":self.id,"code":"ARTIFACT_UNAVAILABLE","field":name,"message":e.to_string()}));
            }
        }
        let mut schema = manifest.input_schema.clone();
        if !self.deferred.is_empty() {
            // Whole-object constraints may depend on future output. Validate known
            // properties now, then validate the full schema when binding the step.
            if let Some(fields) = schema.as_object_mut() {
                fields.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "properties"
                            | "patternProperties"
                            | "additionalProperties"
                            | "$defs"
                            | "definitions"
                            | "type"
                    )
                });
            }
        }
        check_input(&schema, &self.input, Some(&self.id), blockers)?;
        store.transaction(|db| {
            for name in &manifest.path_inputs {
                if self.deferred.contains_key(name) {
                    continue;
                }
                match resolve_path(db, &self.input[name]) {
                    Ok(path) => {
                        self.paths.insert(name.clone(), path);
                    }
                    Err(e) => blockers.push(json!({
                        "step":self.id,"field":name,"message":e.to_string(),
                        "code":e.to_string().split_whitespace().next()
                    })),
                }
            }
            Ok(())
        })
    }
}

fn check_input(
    schema: &Value,
    input: &Value,
    step: Option<&str>,
    blockers: &mut Vec<Value>,
) -> Result<()> {
    let validator = jsonschema::validator_for(schema).map_err(|e| anyhow::anyhow!("{e}"))?;
    for e in validator.iter_errors(input).take(20) {
        blockers.push(json!({
            "step":step, "code":"INVALID_INPUT",
            "field":e.instance_path.to_string(), "message":e.to_string()
        }));
    }
    Ok(())
}

pub fn prepare(store: &Store, mut task: Task, trial: Option<Definition>) -> Result<Plan> {
    let definition = match trial {
        Some(item) => item,
        None => store.transaction(|db| {
            let mut item = db::lookup(db, &task.target)?;
            if task.target.starts_with("preset:") {
                let saved: Task = serde_json::from_value(item["task"].clone())?;
                task.input = task.input.take().or(saved.input);
                task.repeat = task.repeat.take().or(saved.repeat);
                item = db::lookup(db, &saved.target)?;
            }
            Ok(serde_json::from_value(item)?)
        })?,
    };
    task.repeat.get_or_insert_default().validate()?;
    let input = task.input.get_or_insert_with(|| json!({}));
    let mut steps = Vec::new();
    let mut blockers = Vec::new();
    let (revision, digest, output, output_schema) = match definition {
        Definition::Script(release) => {
            let revision = release.revision.clone();
            let digest = release.digest.clone();
            steps.push(Step {
                fingerprint: None,
                when: None,
                parallel: None,
                id: "main".into(),
                release,
                input: input.clone(),
                deferred: BTreeMap::new(),
                paths: BTreeMap::new(),
            });
            (revision, digest, None, None)
        }
        Definition::Flow(published) => {
            let flow = published.flow;
            check_input(&flow.input_schema, input, None, &mut blockers)?;
            for spec in flow.steps {
                let release = store.transaction(|db| flow::script(db, &spec.uses))?;
                let mut step = Step {
                    fingerprint: None,
                    when: spec.when,
                    parallel: spec.parallel,
                    id: spec.id,
                    release,
                    input: json!({}),
                    deferred: BTreeMap::new(),
                    paths: BTreeMap::new(),
                };
                for (name, binding) in spec.input {
                    if matches!(&binding, Binding::From { from } if from.starts_with("steps.")) {
                        step.deferred.insert(name, binding);
                    } else {
                        match flow::bind(&binding, input, &BTreeMap::new()) {
                            Ok(value) => step.input[&name] = value,
                            Err(e) => blockers.push(json!({
                                "code":"MISSING_VALUE", "step":step.id,
                                "field":name, "message":e.to_string()
                            })),
                        }
                    }
                }
                steps.push(step);
            }
            (
                published.revision,
                published.digest,
                Some(flow.output),
                flow.output_schema,
            )
        }
    };
    for step in &mut steps {
        step.preflight(store, &mut blockers)?;
    }
    let names = std::iter::once(&task.target)
        .chain(std::iter::once(&revision))
        .chain(steps.iter().map(|s| &s.release.revision));
    for target in names.collect::<std::collections::BTreeSet<_>>() {
        if super::command::disabled(store, target)? {
            blockers.push(json!({"code":"TASK_DISABLED","target":target}));
        }
    }
    Ok(Plan {
        task,
        revision,
        digest,
        steps,
        output,
        output_schema,
        blockers,
    })
}

pub fn save(
    store: &Store,
    name: &str,
    task: Task,
    request: &db::Mutation<'_>,
    expected: Option<u64>,
    description: &str,
) -> Result<Value> {
    validate_name(name)?;
    ensure!(description.chars().count() <= 512, "Description too long");
    ensure!(
        !task.target.starts_with("preset:"),
        "Save against a script or flow revision"
    );
    let mut plan = prepare(store, task, None)?;
    ensure!(
        plan.blockers.is_empty(),
        "PRECHECK_FAILED {}",
        json!(plan.blockers)
    );
    plan.task.target = plan.revision;
    let key = format!("preset:{name}");
    let actor = request.actor;
    request.commit(store, |db| {
        let rev = db::next_revision(db, &key)?;
        if let Some(expected) = expected {
            ensure!(
                expected == (rev - 1) as u64,
                "PRESET_CONFLICT current={key}@{}",
                rev - 1
            );
        }
        let mut value = json!({"ref":format!("{key}@{rev}"),"task":plan.task});
        if !description.is_empty() {
            value["description"] = json!(description);
        }
        db::register(db, &key, rev, &value)?;
        db::event(
            db,
            None,
            "preset.saved",
            json!({"ref":value["ref"],"actor":actor}),
        )?;
        Ok(value)
    })
}
