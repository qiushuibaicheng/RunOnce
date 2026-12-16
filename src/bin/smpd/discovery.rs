use crate::db;
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde_json::{Value, json};

// Always resolve a preset against its pinned revision. Never index saved inputs.
fn summary(db: &Connection, doc: &Value, include_schema: bool) -> Result<Value> {
    let preset = doc.get("task").is_some();
    let pinned;
    let item = if preset {
        pinned = db::lookup(
            db,
            doc["task"]["target"].as_str().context("Invalid preset")?,
        )?;
        &pinned
    } else {
        doc
    };
    let (kind, spec) = if let Some(flow) = item.get("flow") {
        ("flow", flow)
    } else {
        (
            if item.get("command").is_some() {
                "command"
            } else {
                "script"
            },
            &item["manifest"],
        )
    };
    let mut result = json!({
        "kind":if preset{"preset"}else{kind},
        "target":if preset{&doc["ref"]}else{&item["revision"]},
        "description":spec["description"]
    });
    if preset {
        result["revision"] = item["revision"].clone();
        result["repeat"] = doc["task"]["repeat"].clone();
        if let Some(note) = doc.get("description") {
            result["note"] = note.clone();
        }
    }
    if let Some(cmd) = item.get("command") {
        result["aliases"] = cmd["aliases"].clone();
        result["pinnedFiles"] = cmd["pin"].clone();
    }
    if include_schema {
        result["inputSchema"] = spec["inputSchema"].clone();
        result["outputSchema"] = spec["outputSchema"].clone();
    }
    Ok(result)
}
pub fn describe(db: &Connection, target: &str) -> Result<Value> {
    summary(db, &db::lookup(db, target)?, true)
}

fn score(item: &Value, q: &str) -> usize {
    let name = item["target"].as_str().unwrap_or_default().to_lowercase();
    if q.is_empty() {
        return 1;
    }
    if name == q || name.split('@').next() == Some(q) {
        return 10000;
    }
    let mut text = ["target", "revision", "description", "note"]
        .iter()
        .filter_map(|k| item[k].as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if let Some(aliases) = item["aliases"].as_array() {
        for alias in aliases.iter().filter_map(Value::as_str) {
            text.push(' ');
            text.push_str(&alias.to_lowercase());
        }
    }
    // Avoid matching an unrelated operation solely because its object is shared.
    for verb in [
        "删除",
        "恢复",
        "清空",
        "移除",
        "卸载",
        "delete",
        "restore",
        "erase",
        "uninstall",
    ] {
        if q.contains(verb) && !text.contains(verb) {
            return 0;
        }
    }
    if text.contains(q) {
        return 1000;
    }
    let mut score = 0;
    for word in q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if text.contains(word) {
            score += 10;
        } else if !word.is_ascii() {
            // Adjacent characters keep Chinese searches useful without a dictionary.
            for pair in word.chars().collect::<Vec<_>>().windows(2) {
                if !pair[0].is_ascii()
                    && !pair[1].is_ascii()
                    && text.contains(&String::from_iter(pair))
                {
                    score += 1;
                }
            }
        }
    }
    score
}

pub fn search(db: &Connection, query: &str, limit: usize) -> Result<Value> {
    ensure!((1..=50).contains(&limit), "Expected limit 1..50");
    ensure!(query.chars().count() <= 256, "Query too long");
    let query = query.trim().to_lowercase();
    let mut stmt=db.prepare("SELECT doc FROM catalog c WHERE name NOT IN (SELECT name FROM disabled) AND rev=(SELECT MAX(rev) FROM catalog WHERE name=c.name) ORDER BY name")?;
    let mut results = vec![];
    for row in stmt.query_map([], |row| row.get::<_, String>(0))? {
        let item = summary(db, &serde_json::from_str(&row?)?, false)?;
        let rank = score(&item, &query);
        if rank > 0 {
            results.push(((rank, item["kind"] == "preset"), item));
        }
    }
    results.sort_by_key(|v| std::cmp::Reverse(v.0));
    Ok(Value::Array(
        results.into_iter().take(limit).map(|v| v.1).collect(),
    ))
}
