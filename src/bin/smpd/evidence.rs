use crate::db::{self, Mutation, StepStatus, Store};
use anyhow::{Result, ensure};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

pub fn diagnosis(store: &Store, id: &str) -> Result<Value> {
    store.transaction(|db|{
        let run=db::load(db,id)?;
        let current=run.steps.iter().find(|s| Some(&s.id)==run.step.as_ref());
        let skipped:Vec<_>=run.steps.iter().filter(|s|s.status==StepStatus::Skipped).map(|s|&s.id).collect();
        let start:i64=db.query_row("SELECT COALESCE(MAX(seq),0) FROM events WHERE run_id=? AND kind='round.started'",[id],|r|r.get(0))?;
        let previous:Option<String>=db.query_row("SELECT payload FROM events WHERE run_id=?1 AND kind='round.result' AND seq<?2 ORDER BY seq DESC LIMIT 1",rusqlite::params![id,start],|r|r.get(0)).optional()?;
        let previous=previous.map(|s|serde_json::from_str::<Value>(&s)).transpose()?;
        let mut q=db.prepare("SELECT seq,at,kind,payload FROM events WHERE run_id=? AND seq>=? ORDER BY seq")?;
        let mut rows=q.query(rusqlite::params![id,start])?;
        let mut unknown=vec![];
        let mut completed=vec![];
        let mut last_success=Value::Null;
        let mut failure=Value::Null;
        let mut pending=std::collections::BTreeMap::new();
        let mut last=Value::Null;
        let mut artifacts=vec![];
        let mut processes=vec![];
        let mut external=false;
        let mut latest=run.cursor;
        while let Some(row)=rows.next()? {
            let seq:i64=row.get(0)?;
            latest=latest.max(seq);
            let at:u64=row.get(1)?;
            let kind:String=row.get(2)?;
            let frame:Value=serde_json::from_str(&row.get::<_,String>(3)?)?;
            let data=&frame["data"];
            match kind.as_str() {
                "command.started"=>external=true,
                "process.exited" if frame["external"]==true=>{
                    processes.push(frame);
                }
                "action.started"=>{
                    let entry=json!({"seq":seq,"at":at,"step":frame["step"],"action":data["action"],
                        "effect":data["effect"],"source":data["source"]});
                    last=entry.clone();
                    pending.insert(frame["step"].to_string(),entry);
                }
                "action.succeeded"|"action.failed"=>{
                    let mut entry=pending.remove(&frame["step"].to_string()).unwrap_or_else(||data.clone());
                    entry["durationMs"]=json!(at.saturating_sub(entry["at"].as_u64().unwrap_or(at)));
                    entry["endSeq"]=json!(seq);
                    if kind=="action.succeeded"{
                        if entry["effect"]=="write"{completed.push(entry.clone())}
                        last_success=entry;
                    }else{
                        entry["error"]=data["error"].clone();
                        if entry["effect"]=="write"{unknown.push(entry.clone())}
                        if failure.is_null(){failure=entry;}
                    }
                }
                "step.started"=>last=Value::Null,
                "artifact.registered"=>artifacts.push(data["artifactId"].clone()),
                _=>()
            }
        }
        for entry in pending.into_values(){if entry["effect"]=="write" {unknown.push(entry);}}
        let cause=if failure.is_null() {&last}else{&failure};
        let message=run.detail["error"].as_str().unwrap_or_default();
        let code=if run.outcome.as_deref()==Some("cancelled") {"CANCELLED"}
            else if !message.is_empty(){
                message.split([' ',':','\n']).find(|w|w.len()>2 && w.chars().all(|c|c.is_ascii_uppercase()||c=='_')).unwrap_or("SCRIPT_FAILED")
            }else{""};
        Ok(json!({
            "runId":id,"round":run.round,"revision":run.revision,"phase":run.phase,
            "outcome":run.outcome,"roundOutcome":run.round_outcome,"step":run.step,
            "stepRevision":current.map(|s| &s.revision),"skippedSteps":skipped,
            "action":cause["action"],"source":cause["source"],"detail":run.detail,
            "code":code,"firstFailure":failure,"lastSuccess":last_success,
            "previousRound":previous.map(|p|json!({"round":p["round"],"outcome":p["data"]["outcome"]})),
            "processes":processes,"externalEffects":if external{"unknown"}else{"see_actions"},
            "unknownWrite":!unknown.is_empty(),"unknownWrites":unknown,"confirmedWrites":completed,
            "artifactIds":artifacts,"eventRange":[start,latest],"cursor":latest,
            "needsReview":run.detail["needsReview"]==true || !unknown.is_empty() || (external && matches!(run.outcome.as_deref(),Some("failed"|"cancelled"|"interrupted"))),
            "blockedBy":run.blocked_by
        }))
    })
}

pub fn storage(store: &Store) -> Result<Value> {
    store.transaction(|db| {
        let mut report = json!({"home":store.home});
        for table in ["runs", "artifacts", "events", "catalog", "trials", "leases"] {
            let count: u64 =
                db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
            report[table] = json!(count);
        }
        let mut q = db.prepare("SELECT name,path FROM bindings ORDER BY name")?;
        let bindings = q
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<std::collections::BTreeMap<_, _>>>()?;
        let size: u64 = db.query_row(
            "SELECT page_count*page_size FROM pragma_page_count(),pragma_page_size()",
            [],
            |r| r.get(0),
        )?;
        report["databaseBytes"] = json!(size);
        report["bindings"] = json!(bindings);
        Ok(report)
    })
}

// Only log contents are eligible. Metadata, event cursors, failure evidence,
// catalog versions, user files and active runs are never pruned.
pub fn prune(store: &Store, req: &Mutation<'_>, days: u64, apply: bool) -> Result<Value> {
    ensure!(days <= 36500, "Invalid retention period");
    let cutoff = db::now().saturating_sub(days * 86_400_000);
    req.commit(store,|db|{
        let mut q=db.prepare("SELECT seq,payload FROM events e JOIN runs r ON r.id=e.run_id
            WHERE r.active=0 AND e.kind='process.exited' AND e.at<=? AND json_extract(e.payload,'$.prunedAt') IS NULL
            AND (length(json_extract(e.payload,'$.stdout.text'))>0 OR length(json_extract(e.payload,'$.stderr.text'))>0)
            ORDER BY seq LIMIT 500")?;
        let rows=q.query_map([cutoff],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut total=0;
        for (seq,payload) in &rows{
            let mut doc:Value=serde_json::from_str(payload)?;
            for stream in ["stdout","stderr"]{
                total+=doc[stream]["text"].as_str().unwrap_or_default().len();
                doc[stream]["text"]=json!("");
            }
            if apply {
                doc["prunedAt"]=json!(db::now());
                db.execute("UPDATE events SET payload=? WHERE seq=?",rusqlite::params![doc.to_string(),seq])?;
            }
        }
        let result=json!({"applied":apply,"logRecords":rows.len(),"textBytes":total,"batchLimit":500,"cutoff":cutoff});
        if apply{db::event(db,None,"logs.pruned",json!({"actor":req.actor,"result":result}))?;}
        Ok(result)
    })
}
