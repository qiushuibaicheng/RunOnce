use crate::{
    catalog,
    db::{Release, Store},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

type Files = BTreeMap<String, String>;
pub fn hash(data: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(data)?)))
}
fn collect(root: &Path, dir: &Path, files: &mut Files) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else {
            ensure!(kind.is_file(), "INVALID_SOURCE_ENTRY");
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("Non-UTF8 source name")?
                .replace('\\', "/");
            files.insert(name, STANDARD.encode(fs::read(&path)?));
        }
    }
    Ok(())
}
fn sources(path: &Path) -> Result<Files> {
    let mut files = Files::new();
    collect(path, path, &mut files)?;
    Ok(files)
}

pub fn source_digest(path: &Path) -> Result<String> {
    hash(&sources(path)?)
}

pub fn verify(store: &Store, s: &Release) -> Result<()> {
    ensure!(s.command.is_none(), "EXTERNAL_COMMAND_USE_RECIPE");
    let root = store.home.join("snapshots").join(&s.snapshot);
    ensure!(
        catalog::digest(&catalog::executable(&root))? == s.digest,
        "BINARY_MISMATCH {}",
        s.revision
    );
    ensure!(
        !s.source_digest.is_empty() && source_digest(&root.join("source"))? == s.source_digest,
        "SOURCE_MISMATCH {}",
        s.revision
    );
    Ok(())
}

use crate::{
    db::{self, Mutation},
    flow,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use smp::{TARGET, Task, validate_name};
use std::collections::BTreeSet;
use uuid::Uuid;

pub fn portable(v: &Value) -> Result<()> {
    match v {
        Value::Object(obj) => {
            for (key, value) in obj {
                ensure!(
                    !matches!(
                        key.to_ascii_lowercase().as_str(),
                        "password" | "token" | "apikey" | "api_key" | "secret" | "authorization"
                    ),
                    "SENSITIVE_FIELD {key}"
                );
                portable(value)?;
            }
        }
        Value::Array(arr) => {
            for value in arr {
                portable(value)?;
            }
        }
        Value::String(s) => ensure!(
            !s.starts_with(['/', '\\']) && s.as_bytes().get(1) != Some(&b':'),
            "ABSOLUTE_PATH_IN_TASK"
        ),
        _ => {}
    }
    Ok(())
}

pub fn export(store: &Store, target: &str, source_only: bool, actor: &str) -> Result<Value> {
    let mut item = store.transaction(|db| db::lookup(db, target))?;
    let mut preset = Value::Null;
    if let Some(task) = item.get("task") {
        portable(task)?;
        let pinned = task["target"].as_str().context("Bad task")?.to_owned();
        preset = item;
        item = store.transaction(|db| db::lookup(db, &pinned))?;
    }
    let mut flow_doc = Value::Null;
    let mut refs = BTreeSet::new();
    if item.get("flow").is_some() {
        let def: flow::Published = serde_json::from_value(item.clone())?;
        for step in &def.flow.steps {
            portable(&json!(step.input))?;
            refs.insert(step.uses.clone());
        }
        flow_doc = item;
    } else {
        refs.insert(
            item["revision"]
                .as_str()
                .context("Expected revision")?
                .to_owned(),
        );
    }
    let mut scripts = Vec::new();
    for reference in refs {
        let mut spec = store.transaction(|db| flow::script(db, &reference))?;
        verify(store, &spec)?;
        let root = store.home.join("snapshots").join(&spec.snapshot);
        let files = sources(&root.join("source"))?;
        let binary = if source_only {
            None
        } else {
            Some(STANDARD.encode(fs::read(catalog::executable(&root))?))
        };
        spec.snapshot.clear();
        scripts.push(json!({"spec":spec,"files":files,"binary":binary}));
    }
    let data = json!({"protocol":1,"scripts":scripts,"flow":flow_doc,"preset":preset});
    let digest = hash(&data)?;
    store.transaction(|db| {
        db::event(
            db,
            None,
            "package.exported",
            json!({"actor":actor,"target":target,"digest":digest}),
        )
    })?;
    Ok(json!({"digest":digest,"data":data}))
}

fn unpack(root: &Path, files: Files) -> Result<()> {
    ensure!(files.len() <= 4096, "TOO_MANY_FILES");
    for key in [
        "src/main.rs",
        "sdk/Cargo.toml",
        "script.json",
        "Cargo.toml",
        "Cargo.lock",
    ] {
        ensure!(files.contains_key(key), "MISSING_SOURCE {key}");
    }
    let mut seen = BTreeSet::new();
    for (name, data) in files {
        ensure!(
            (name.starts_with("sdk/")
                || name.starts_with("src/")
                || matches!(name.as_str(), "script.json" | "Cargo.toml" | "Cargo.lock"))
                && name.len() <= 1024
                && seen.insert(name.to_lowercase()),
            "INVALID_SOURCE_PATH"
        );
        for part in name.split('/') {
            ensure!(
                !part.is_empty()
                    && !part.ends_with([' ', '.'])
                    && !part.contains(['\\', ':', '\0'])
                    && !matches!(part, ".git" | "target"),
                "INVALID_SOURCE_PATH"
            );
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase();
            ensure!(
                !matches!(stem.as_str(), "CON" | "AUX" | "NUL" | "PRN")
                    && !(stem.len() == 4
                        && (stem.starts_with("COM") || stem.starts_with("LPT"))
                        && stem.as_bytes()[3].is_ascii_digit()),
                "INVALID_SOURCE_PATH"
            );
        }
        let path = root.join(&name);
        fs::create_dir_all(path.parent().context("Missing parent")?)?;
        let mut file = fs::File::create_new(path)?;
        std::io::Write::write_all(&mut file, &STANDARD.decode(data)?)?;
    }
    Ok(())
}

fn split(reference: &str) -> Result<(&str, i64)> {
    let (name, n) = reference
        .rsplit_once('@')
        .context("PINNED_VERSION_REQUIRED")?;
    validate_name(name.strip_prefix("preset:").unwrap_or(name))?;
    let rev = n.parse::<i64>()?;
    ensure!(
        rev > 0 && rev < i64::MAX && rev.to_string() == n,
        "INVALID_REVISION"
    );
    Ok((name, rev))
}

fn existing(db: &Connection, reference: &str) -> Result<Option<Value>> {
    let (name, _) = split(reference)?;
    let raw = db
        .query_row("SELECT doc FROM catalog WHERE ref=?", [reference], |r| {
            r.get::<_, String>(0)
        })
        .optional()?;
    if let Some(raw) = raw {
        return Ok(Some(serde_json::from_str(&raw)?));
    }
    if db::next_revision(db, name)? > 1 {
        let current = db::lookup(db, name)?;
        ensure!(
            current.get("task").is_some() == name.starts_with("preset:"),
            "CATALOG_KIND_CONFLICT"
        );
    }
    Ok(None)
}

fn insert(db: &Connection, reference: &str, doc: &Value) -> Result<bool> {
    let (name, rev) = split(reference)?;
    if let Some(prior) = existing(db, reference)? {
        if doc.get("manifest").is_some() {
            let old: Release = serde_json::from_value(prior)?;
            let new: Release = serde_json::from_value(doc.clone())?;
            ensure!(
                old.source_digest == new.source_digest
                    && old.digest == new.digest
                    && old.host_target == new.host_target,
                "VERSION_CONFLICT {reference}"
            );
        } else {
            ensure!(prior == *doc, "VERSION_CONFLICT {reference}");
        }
        return Ok(false);
    }
    if db::next_revision(db, name)? > 1 {
        let current = db::lookup(db, name)?;
        ensure!(
            current.get("flow").is_some() == doc.get("flow").is_some(),
            "CATALOG_KIND_CONFLICT"
        );
    }
    db::register(db, name, rev, doc)?;
    Ok(true)
}

pub fn import(
    store: &Store,
    request: &Mutation<'_>,
    mut package: Value,
    rebuild: bool,
) -> Result<Value> {
    let digest = package["digest"]
        .as_str()
        .context("Expected digest")?
        .to_string();
    let data = &mut package["data"];
    ensure!(
        data["protocol"] == 1 && digest == hash(data)?,
        "PACKAGE_MISMATCH"
    );
    let preset = data["preset"].take();
    let flow_doc = data["flow"].take();
    let mut refs = BTreeSet::new();
    let mut target = String::new();
    if !flow_doc.is_null() {
        let f: flow::Published = serde_json::from_value(flow_doc.clone())?;
        ensure!(
            split(&f.revision)?.0 == f.flow.name && hash(&f.flow)? == f.digest,
            "FLOW_MISMATCH"
        );
        target = f.revision;
        for step in f.flow.steps {
            split(&step.uses)?;
            refs.insert(step.uses);
        }
    }
    let scripts = data["scripts"].as_array_mut().context("Missing scripts")?;
    ensure!(
        !scripts.is_empty() && scripts.len() <= 128 && scripts.len() == refs.len().max(1),
        "INVALID_SCRIPTS"
    );
    let parent = store.home.join("snapshots");
    fs::create_dir_all(&parent)?;
    let mut staged = vec![];
    for entry in scripts {
        let mut s: Release = serde_json::from_value(entry["spec"].take())?;
        ensure!(s.command.is_none(), "INVALID_PACKAGE_COMMAND");
        ensure!(split(&s.revision)?.0 == s.manifest.name, "SCRIPT_MISMATCH");
        if flow_doc.is_null() {
            target = s.revision.clone()
        } else {
            ensure!(refs.remove(&s.revision), "UNEXPECTED_SCRIPT");
        }
        catalog::validate_manifest(&s.manifest)?;
        let temp = tempfile::tempdir_in(&parent)?;
        let project = temp.path().join("source");
        unpack(&project, serde_json::from_value(entry["files"].take())?)?;
        let spec: smp::Manifest = serde_json::from_slice(&fs::read(project.join("script.json"))?)?;
        ensure!(
            json!(spec) == json!(s.manifest) && source_digest(&project)? == s.source_digest,
            "SOURCE_MISMATCH"
        );
        if let Some(binary) = entry["binary"].as_str() {
            let bytes = STANDARD.decode(binary)?;
            ensure!(
                format!("{:x}", Sha256::digest(&bytes)) == s.digest,
                "BINARY_MISMATCH"
            );
            if !rebuild && s.host_target == TARGET {
                let exe = catalog::executable(temp.path());
                fs::write(&exe, bytes)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(exe, fs::Permissions::from_mode(0o700))?;
                }
            }
        }
        s.snapshot = Uuid::new_v4().to_string();
        staged.push((s, temp));
    }
    let root = if preset.is_null() {
        target.clone()
    } else {
        let task: Task = serde_json::from_value(preset["task"].clone())?;
        let name = preset["ref"].as_str().context("Invalid preset")?;
        ensure!(
            split(name)?.0.starts_with("preset:") && task.target == target,
            "PRESET_MISMATCH"
        );
        if let Some(repeat) = task.repeat {
            repeat.validate()?;
        }
        portable(&preset["task"])?;
        name.to_string()
    };
    // Compiling a trusted package is opt-in, even if this host lacks a binary.
    for (spec, temp) in &mut staged {
        if rebuild {
            (spec.digest, spec.compiler) = catalog::compile(store, temp.path())?;
            ensure!(
                source_digest(&temp.path().join("source"))? == spec.source_digest,
                "SOURCE_CHANGED_DURING_BUILD"
            );
            spec.host_target = TARGET.into();
        } else {
            ensure!(
                catalog::executable(temp.path()).is_file(),
                "BUILD_UNAVAILABLE {TARGET} (use --rebuild with trusted source)"
            );
        }
    }
    request.commit(store,|db|{
        let mut added=vec![];
        let mut moved=vec![];
        for (spec,temp) in &staged {
            if insert(db,&spec.revision,&json!(spec))?{
                moved.push((temp.path(),parent.join(&spec.snapshot)));
                added.push(spec.revision.clone());
            }else{
                verify(store,&flow::script(db,&spec.revision)?)?;
            }
        }
        if !flow_doc.is_null() {
            let f:flow::Published=serde_json::from_value(flow_doc.clone())?;
            let resolved=flow::prepare(db,f.flow)?;
            ensure!(resolved.digest==f.digest,"UNPINNED_FLOW");
            if insert(db,&target,&flow_doc)?{added.push(target.clone())}
        }
        if !preset.is_null() && insert(db,&root,&preset)?{added.push(root.clone())}
        for (from,to) in moved {fs::rename(from,to)?;}
        let result=json!({"target":root,"added":added,"digest":digest,"hostTarget":TARGET,"rebuilt":rebuild});
        db::event(db,None,"package.imported",json!({"actor":request.actor,"result":result}))?;
        Ok(result)
    })
}

// Load only the sample distributed alongside this service. Never rebind an
// existing user directory, overwrite an input file, or implicitly start a run.
pub fn example(store: &Store, request: &Mutation<'_>) -> Result<Value> {
    let file = std::env::current_exe()?.with_file_name("example.smp");
    let package: Value = serde_json::from_reader(
        fs::File::open(file).context("请使用含 example.smp 的完整发行包")?,
    )?;
    ensure!(
        package["data"]["preset"]["ref"] == "preset:daily-report@1",
        "INVALID_EXAMPLE"
    );
    let dir = store.home.join("example");
    fs::create_dir_all(&dir)?;
    let mut bindings = vec![];
    for name in ["inbox", "archive", "backup"] {
        let path = dir.join(name);
        fs::create_dir_all(&path)?;
        ensure!(path.canonicalize()? == path, "EXAMPLE_DIRECTORY_CHANGED");
        bindings.push((
            format!("example.{name}"),
            path.to_str().context("Invalid sample path")?.to_owned(),
        ));
    }
    let sample = dir.join("inbox/daily.csv");
    if !sample.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        std::io::Write::write_all(&mut tmp, b"region,orders\nEast,128\nNorth,87\n")?;
        tmp.persist_noclobber(&sample)?;
    }
    store.transaction(|db| {
        for (name, path) in &bindings {
            db.execute(
                "INSERT OR IGNORE INTO bindings(name,path) VALUES(?,?)",
                rusqlite::params![name, path],
            )?;
            let existing: String =
                db.query_row("SELECT path FROM bindings WHERE name=?", [name], |r| {
                    r.get(0)
                })?;
            ensure!(&existing == path, "BINDING_CONFLICT {name}");
        }
        db::event(
            db,
            None,
            "example.prepared",
            json!({"actor":request.actor,"directory":dir}),
        )?;
        Ok(())
    })?;
    import(store, request, package, false)
}
