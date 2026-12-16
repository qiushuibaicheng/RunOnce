use crate::{
    catalog,
    db::{self, Mutation, Release, Store},
    package,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use smp::{Manifest, TARGET, validate_name};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Spec {
    pub cwd: PathBuf,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub entry: Option<PathBuf>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub json_output: bool,
    #[serde(default)]
    pub clean_env: bool,
    #[serde(default)]
    pub pin: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    program: PathBuf,
    program_sha256: Option<String>,
    entry: Option<PathBuf>,
    entry_sha256: Option<String>,
}
impl Spec {
    pub fn inspect(&self) -> Result<Fingerprint> {
        ensure!(self.cwd.is_dir(), "CWD_MISSING {}", self.cwd.display());
        let program = smp_client::resolve_program(&self.cwd, &self.program)
            .with_context(|| format!("PROGRAM_MISSING {}", self.program))?;
        let entry = self.entry.as_ref().map(|file| self.cwd.join(file));
        if let Some(path) = &entry {
            ensure!(path.is_file(), "ENTRY_MISSING {}", path.display());
        }
        let entry_sha256 = entry
            .as_deref()
            .map(catalog::digest)
            .transpose()
            .context("ENTRY_UNREADABLE")?;
        let program_sha256 = match catalog::digest(&program) {
            Ok(hash) => Some(hash),
            // Windows App Execution Aliases can launch but are not readable files.
            #[cfg(windows)]
            Err(e)
                if !self.pin
                    && e.downcast_ref::<std::io::Error>()
                        .and_then(|e| e.raw_os_error())
                        == Some(1920) =>
            {
                None
            }
            #[cfg(windows)]
            Err(e)
                if self.pin
                    && e.downcast_ref::<std::io::Error>()
                        .and_then(|e| e.raw_os_error())
                        == Some(1920) =>
            {
                return Err(e.context(format!("PROGRAM_UNREADABLE {}. --pin needs a readable executable. Specify the trusted interpreter's full path instead of a Windows app alias (for Python, check sys.executable).",program.display())));
            }
            Err(e) => return Err(e.context("PROGRAM_UNREADABLE")),
        };
        Ok(Fingerprint {
            program,
            program_sha256,
            entry,
            entry_sha256,
        })
    }

    pub fn invocation(
        &self,
        expected: &Fingerprint,
        input: &Value,
        secrets: &super::secrets::Secrets,
    ) -> Result<Value> {
        let current = self.inspect()?;
        ensure!(
            &current == expected,
            "COMMAND_CHANGED review the entry and restart explicitly"
        );
        let mut args = Vec::new();
        for token in &self.args {
            if let Some(name) = parameter(token) {
                let value = input.get(name).context("MISSING_PARAMETER")?;
                args.push(
                    value
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| value.to_string()),
                );
            } else {
                args.push(token.clone());
            }
        }
        let mut env = self.env.clone();
        env.extend(secrets.0.clone());
        Ok(json!({"program":current.program,"args":args,"cleanEnv":self.clean_env,"env":env}))
    }
}

fn parameter(token: &str) -> Option<&str> {
    token.strip_prefix("{{")?.strip_suffix("}}")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Registration {
    name: String,
    #[serde(default)]
    description: String,
    command: Spec,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    resources: Vec<String>,
    #[serde(default)]
    secrets: Vec<String>,
    #[serde(default)]
    expected: Option<i64>,
    #[serde(default)]
    input_schema: Option<Value>,
    #[serde(default)]
    output_schema: Option<Value>,
}

fn prepare(reg: Registration) -> Result<(Release, Option<i64>)> {
    let mut spec = reg.command;
    ensure!(
        spec.aliases.len() <= 32
            && spec
                .aliases
                .iter()
                .all(|s| !s.trim().is_empty() && s.len() <= 256),
        "INVALID_ALIASES"
    );
    ensure!(spec.cwd.is_absolute(), "ABSOLUTE_CWD_REQUIRED");
    ensure!(
        !spec.program.is_empty() && !spec.program.contains('\0'),
        "INVALID_PROGRAM"
    );
    ensure!(
        reg.description.chars().count() <= 1024,
        "Description too long"
    );
    for (name, value) in &spec.env {
        ensure!(
            !name.is_empty()
                && !name.contains(['=', '\0'])
                && !value.contains('\0')
                && !name.to_ascii_uppercase().starts_with("SMP_"),
            "INVALID_ENV {name}"
        );
    }
    if let Some(path) = smp_client::resolve_program(&spec.cwd, &spec.program) {
        spec.program = path.to_str().context("Invalid UTF-8 path")?.to_string();
    }
    let mut fields = serde_json::Map::new();
    for arg in &spec.args {
        ensure!(!arg.contains('\0'), "INVALID_ARGUMENT");
        if let Some(name) = parameter(arg) {
            validate_name(name)?;
            ensure!(!name.contains('.'), "Invalid parameter {name}");
            fields.insert(name.to_owned(), json!({"type":"string"}));
        }
    }
    let input_schema=reg.input_schema.unwrap_or_else(||json!({
        "type":"object","properties":fields,"required":fields.keys().collect::<Vec<_>>(),"additionalProperties":false
    }));
    for name in fields.keys() {
        ensure!(
            input_schema["required"]
                .as_array()
                .is_some_and(|r| r.iter().any(|v| v == name)),
            "Unbound argument {name}"
        );
    }
    let output_schema=reg.output_schema.unwrap_or_else(||if spec.json_output{json!({})}else{json!({"type":"object","properties":{"exitCode":{"type":"integer"},"stdout":{"type":"string"},"truncated":{"type":"boolean"}}})});
    let manifest = Manifest {
        name: reg.name,
        description: reg.description,
        input_schema,
        output_schema,
        timeout_ms: reg.timeout_ms.unwrap_or(3_600_000),
        path_inputs: vec![],
        targets: vec![],
        resources: reg.resources,
        secrets: reg.secrets,
        artifact_inputs: vec![],
    };
    catalog::validate_manifest(&manifest)?;
    let source_digest = match spec.inspect() {
        Ok(fp) => package::hash(&fp)?,
        Err(e) if spec.pin => return Err(e),
        Err(_) => String::new(),
    };
    let digest = package::hash(&(&spec, &manifest, &source_digest))?;
    Ok((
        Release {
            manifest,
            command: Some(Box::new(spec)),
            revision: String::new(),
            host_target: TARGET.into(),
            digest,
            snapshot: String::new(),
            compiler: String::new(),
            source_digest,
        },
        reg.expected,
    ))
}

fn save(
    db: &rusqlite::Connection,
    request: &Mutation<'_>,
    mut release: Release,
    expected: Option<i64>,
) -> Result<Value> {
    let name = &release.manifest.name;
    let rev = db::next_revision(db, name)?;
    ensure!(
        expected.is_none_or(|n| n == rev - 1),
        "REVISION_CONFLICT current={name}@{}",
        rev - 1
    );
    if rev > 1 {
        ensure!(
            db::lookup(db, name)?.get("command").is_some(),
            "CATALOG_KIND_CONFLICT {name}"
        );
    }
    release.revision = format!("{name}@{rev}");
    let receipt = json!({"revision":release.revision,"digest":release.digest,"entryDigest":release.source_digest,"actor":request.actor});
    db::register(db, name, rev, &json!(release))?;
    db::event(db, None, "command.registered", receipt.clone())?;
    Ok(receipt)
}

pub fn register(store: &Store, request: &Mutation<'_>, body: Value) -> Result<Value> {
    if let Some(items) = body.as_array() {
        ensure!(
            !items.is_empty() && items.len() <= 500,
            "Expected 1..500 commands"
        );
        let batch = items
            .iter()
            .map(|v| prepare(serde_json::from_value(v.clone())?))
            .collect::<Result<Vec<_>>>()?;
        request.commit(store, |db| {
            let mut result = vec![];
            for (release, expected) in batch {
                result.push(save(db, request, release, expected)?);
            }
            Ok(Value::Array(result))
        })
    } else {
        let (release, expected) = prepare(serde_json::from_value(body)?)?;
        request.commit(store, |db| save(db, request, release, expected))
    }
}

pub fn disabled(store: &Store, target: &str) -> Result<bool> {
    let name = target.split('@').next().unwrap_or_default();
    store.transaction(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM disabled WHERE name=?)",
            [name],
            |r| r.get(0),
        )?)
    })
}

pub fn set_enabled(
    store: &Store,
    request: &Mutation<'_>,
    name: &str,
    enabled: bool,
) -> Result<Value> {
    validate_name(name.strip_prefix("preset:").unwrap_or(name))?;
    request.commit(store, |db| {
        db::lookup(db, name)?;
        if enabled {
            db.execute("DELETE FROM disabled WHERE name=?", [name])?;
        } else {
            db.execute(
                "INSERT OR REPLACE INTO disabled VALUES(?,?)",
                rusqlite::params![name, db::now()],
            )?;
        }
        let receipt = json!({"name":name,"enabled":enabled,"actor":request.actor});
        db::event(db, None, "task.access", receipt.clone())?;
        Ok(receipt)
    })
}

pub fn rollback(store: &Store, request: &Mutation<'_>, reference: &str) -> Result<Value> {
    let (name, _) = reference
        .rsplit_once('@')
        .context("PINNED_VERSION_REQUIRED")?;
    request.commit(store, |db| {
        let mut doc = db::lookup(db, reference)?;
        let rev = db::next_revision(db, name)?;
        let new_ref = format!("{name}@{rev}");
        let field = if doc.get("ref").is_some() {
            "ref"
        } else {
            "revision"
        };
        doc[field] = json!(new_ref);
        db::register(db, name, rev, &doc)?;
        let receipt = json!({"revision":new_ref,"from":reference,"actor":request.actor});
        db::event(db, None, "task.rollback", receipt.clone())?;
        Ok(receipt)
    })
}

// Wait for the parent to attach our process group/job before spawning any user code.
// The actual program gets its original argv, never the SDK handshake or a shell string.
pub fn child() -> Result<()> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Invocation {
        clean_env: bool,
        program: PathBuf,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    }
    let spec: Invocation = serde_json::from_reader(std::io::stdin().lock())?;
    ensure!(Path::new(&spec.program).is_absolute(), "Missing program");
    let mut cmd = Command::new(spec.program);
    if spec.clean_env {
        cmd.env_clear();
        for key in [
            "SYSTEMROOT",
            "WINDIR",
            "TEMP",
            "TMP",
            "TMPDIR",
            "PATH",
            "LANG",
            "LC_ALL",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
    }
    cmd.args(spec.args).envs(spec.env).stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec().into())
    }
    #[cfg(windows)]
    {
        let status = cmd.status().context("PROGRAM_START_FAILED")?;
        std::process::exit(status.code().unwrap_or(1));
    }
}
pub fn list(store: &Store) -> Result<Value> {
    store.transaction(|db|{
        let mut q=db.prepare("SELECT doc FROM catalog c WHERE name NOT IN (SELECT name FROM disabled) AND rev=(SELECT MAX(rev) FROM catalog WHERE name=c.name) ORDER BY name")?;
        let mut list=vec![];
        for row in q.query_map([],|r|r.get::<_,String>(0))?{
            let item:Value=serde_json::from_str(&row?)?;
            if let Some(cmd)=item.get("command"){
                let args=item["manifest"]["inputSchema"]["required"].as_array().cloned().unwrap_or_default();
                list.push(json!({"ref":item["revision"],"target":cmd["program"],"description":item["manifest"]["description"],
                    "entry":cmd["entry"],"cwd":cmd["cwd"],"input":args}));
            }
        }
        Ok(Value::Array(list))
    })
}
