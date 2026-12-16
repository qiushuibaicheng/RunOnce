use crate::db::{self, Phase, Run, Store};
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

// Called inside the round-claim transaction. Tickets for ALL resources are
// inserted together. No cycle is possible because every wait points to a
// strictly earlier ticket. A blocked ticket never owns a partial set.
pub fn claim(db: &Connection, run: &mut Run) -> Result<bool> {
    if run.resources.is_empty() {
        return Ok(true);
    }
    let mut blocked = Vec::new();
    for resource in &run.resources {
        db.execute(
            "INSERT OR IGNORE INTO leases(resource,owner,held) VALUES(?,?,0)",
            params![resource, run.run_id],
        )?;
        let (owner, held): (String, bool) = db.query_row(
            "SELECT owner,held FROM leases WHERE resource=? ORDER BY rowid LIMIT 1",
            [resource],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if owner != run.run_id {
            blocked.push(json!({"resource":resource,"runId":owner,"held":held}));
        }
    }
    if !blocked.is_empty() {
        let info = Value::Array(blocked);
        if run.blocked_by != info {
            run.blocked_by = info.clone();
            run.phase = Phase::Queued;
            run.next_at = None;
            db::write_run(db, run, "resources.queued", info)?;
        }
        return Ok(false);
    }
    run.blocked_by = Value::Null;
    let count = db.execute("UPDATE leases SET held=1 WHERE owner=?", [&run.run_id])?;
    ensure!(count == run.resources.len(), "INCOMPLETE_LEASE");
    Ok(true)
}

pub fn held(db: &Connection, id: &str) -> Result<Vec<String>> {
    let mut q =
        db.prepare("SELECT resource FROM leases WHERE owner=? AND held=1 ORDER BY resource")?;
    Ok(q.query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn release(db: &Connection, id: &str) -> Result<()> {
    db.execute("DELETE FROM leases WHERE owner=?", [id])?;
    Ok(())
}

pub fn resolve(store: &Store, id: &str, note: &str, actor: &str) -> Result<Value> {
    ensure!(
        !note.trim().is_empty() && note.len() <= 2048,
        "REVIEW_NOTE_REQUIRED"
    );
    store.transaction(|db| {
        let mut run = db::load(db, id)?;
        ensure!(
            run.detail["needsReview"] == true
                && (matches!(run.phase, Phase::Cleaning)
                    || run.outcome.as_deref() == Some("interrupted")),
            "REVIEW_NOT_REQUIRED"
        );
        let data = json!({"released":held(db,id)?,"actor":actor,"note":note,"at":db::now()});
        release(db, id)?;
        run.finish("interrupted");
        run.detail["needsReview"] = json!(false);
        run.detail["review"] = data.clone();
        db::write_run(db, &mut run, "review.confirmed", data)?;
        Ok(run.view())
    })
}
