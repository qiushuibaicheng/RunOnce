use crate::{
    catalog::{self, Definition},
    db::{self, Mutation, Store},
    package,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub fn verified_trial(store: &Store, id: &str) -> Result<Definition> {
    let run = store.run(id)?;
    ensure!(
        run.revision.starts_with("trial:") && run.outcome.as_deref() == Some("succeeded"),
        "SUCCESSFUL_TRIAL_REQUIRED"
    );
    let doc: String = store.transaction(|db| {
        db.query_row(
            "SELECT doc FROM trials WHERE revision=?",
            [&run.revision],
            |r| r.get(0),
        )
        .context("TRIAL_SNAPSHOT_NOT_FOUND")
    })?;
    let def: Definition = serde_json::from_str(&doc)?;
    match &def {
        Definition::Script(s) => {
            ensure!(s.digest == run.digest, "TRIAL_MISMATCH");
            package::verify(store, s)?;
        }
        Definition::Flow(f) => {
            ensure!(
                f.digest == run.digest && f.flow.steps.len() == run.steps.len(),
                "TRIAL_MISMATCH"
            );
            for (step, executed) in f.flow.steps.iter().zip(&run.steps) {
                let script = store.transaction(|db| crate::flow::script(db, &step.uses))?;
                ensure!(
                    script.digest == executed.digest
                        && step.id == executed.id
                        && step.uses == executed.revision,
                    "TRIAL_MISMATCH"
                );
                package::verify(store, &script)?;
            }
        }
    }
    Ok(def)
}

pub fn publish(
    store: &Store,
    request: &Mutation<'_>,
    mut def: Definition,
    trial: Option<&str>,
) -> Result<Value> {
    request.commit(store,|db| {
        let (name,revision,is_flow)=match &mut def {
            Definition::Flow(f)=>(&f.flow.name,&mut f.revision,true),
            catalog::Definition::Script(s)=>(&s.manifest.name,&mut s.revision,false)
        };
        let rev=db::next_revision(db,name)?;
        if rev>1 {
            ensure!(db::lookup(db,name)?.get("flow").is_some()==is_flow,"CATALOG_KIND_CONFLICT");
        }
        *revision=format!("{name}@{rev}");
        let name=name.clone();
        let receipt=json!(def);
        db::register(db,&name,rev,&receipt)?;
        db::event(db,None,if is_flow {"flow.published"}else{"release.published"},
            json!({"actor":request.actor,"key":request.key,"revision":receipt["revision"],"digest":receipt["digest"],"fromRun":trial}))?;
        Ok(receipt)
    })
}
