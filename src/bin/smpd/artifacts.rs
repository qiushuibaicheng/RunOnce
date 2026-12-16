use crate::{
    catalog,
    db::{self, Store},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn authorized(store: &Store, path: &Path) -> Result<bool> {
    let roots = store.transaction(|db| {
        let mut q = db.prepare("SELECT path FROM bindings")?;
        Ok(q.query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    Ok(roots.iter().any(|r| {
        let root = Path::new(r);
        path.starts_with(root) && root.canonicalize().as_deref().ok() == Some(root)
    }))
}

pub fn register(store: &Store, run_id: &str, step: &str, frame: Value) -> Result<()> {
    let id = frame["artifactId"]
        .as_str()
        .context("Missing artifact ID")?;
    let name = frame["name"].as_str().context("Missing artifact name")?;
    ensure!(
        !name.is_empty() && name.len() <= 128 && id.len() <= 128,
        "Invalid artifact metadata"
    );
    let raw = PathBuf::from(frame["path"].as_str().context("Missing artifact path")?);
    let path = raw.canonicalize()?;
    ensure!(
        raw.is_absolute() && path.is_file() && authorized(store, &path)?,
        "ARTIFACT_OUTSIDE_BINDINGS"
    );
    let digest = catalog::digest(&path)?;
    let size = path.metadata()?.len();
    store.transaction(|db|{
        let mut run=db::load(db,run_id)?;
        run.step=Some(step.into());
        ensure!(matches!(run.phase,db::Phase::Running),"STALE_ARTIFACT");
        let doc=json!({"artifactId":id,"name":name,"runId":run_id,"step":run.step,"round":run.round,"at":db::now(),"size":size,"path":path,"sha256":digest});
        db.execute("INSERT INTO artifacts VALUES(?,?,?)",params![id,run_id,doc.to_string()])?;
        db::write_run(db,&mut run,"artifact.registered",doc)
    })
}

pub fn get(store: &Store, id: &str) -> Result<Value> {
    let mut doc: Value = store.transaction(|db| {
        let raw: String = db
            .query_row("SELECT doc FROM artifacts WHERE id=?", [id], |r| r.get(0))
            .optional()?
            .context("ARTIFACT_NOT_FOUND")?;
        Ok(serde_json::from_str(&raw)?)
    })?;
    let path = PathBuf::from(doc["path"].as_str().context("Missing path")?);
    let status = if !authorized(store, &path)? {
        "unbound"
    } else if !path.try_exists()? {
        "missing"
    } else if path.canonicalize()? != path
        || !path.is_file()
        || doc["size"] != path.metadata()?.len()
        || doc["sha256"] != catalog::digest(&path)?
    {
        "changed"
    } else {
        "verified"
    };
    doc["status"] = json!(status);
    Ok(doc)
}

pub fn list(store: &Store, id: &str) -> Result<Value> {
    store.transaction(|db| {
        db::load(db, id)?;
        let mut q =
            db.prepare("SELECT doc FROM artifacts WHERE run_id=? ORDER BY rowid DESC LIMIT 200")?;
        let mut items = vec![];
        for row in q.query_map([id], |r| r.get::<_, String>(0))? {
            items.push(serde_json::from_str::<Value>(&row?)?);
        }
        Ok(json!(items))
    })
}

pub fn resolve(store: &Store, id: &Value) -> Result<Value> {
    let doc = get(store, id.as_str().context("ARTIFACT_ID_REQUIRED")?)?;
    ensure!(
        doc["status"] == "verified",
        "ARTIFACT_UNAVAILABLE {}",
        doc["status"]
    );
    Ok(doc["path"].clone())
}
