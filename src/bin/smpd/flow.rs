use crate::db::{self, Release};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use smp::{Binding, Flow, FlowStep, validate_name};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
pub struct Published {
    pub revision: String,
    pub digest: String,
    pub flow: Flow,
}

pub fn script(db: &Connection, reference: &str) -> Result<Release> {
    let item = db::lookup(db, reference)?;
    serde_json::from_value(item).with_context(|| format!("Expected a script at {reference}"))
}

pub fn prepare(db: &Connection, mut flow: Flow) -> Result<Published> {
    validate_name(&flow.name)?;
    ensure!(!flow.steps.is_empty(), "EMPTY_FLOW");
    for schema in std::iter::once(&flow.input_schema).chain(flow.output_schema.iter()) {
        jsonschema::validator_for(schema).map_err(|e| anyhow::anyhow!("INVALID_SCHEMA {e}"))?;
    }
    let mut schemas = BTreeMap::new();
    let mut group = None;
    let mut parallel = std::collections::BTreeSet::new();
    let mut used = std::collections::BTreeSet::new();
    let mut resources = std::collections::BTreeSet::new();
    let mut before = BTreeMap::new();
    for step in &mut flow.steps {
        if step.parallel != group {
            group = step.parallel.clone();
            parallel.clear();
            resources.clear();
            if let Some(name) = &group {
                validate_name(name)?;
                ensure!(used.insert(name.clone()), "NONCONTIGUOUS_GROUP {name}");
                before = schemas.clone();
            }
        }
        validate_name(&step.id)?;
        ensure!(
            !step.id.contains('.'),
            "Step ID cannot contain dots: {}",
            step.id
        );
        ensure!(
            !schemas.contains_key(&step.id),
            "DUPLICATE_STEP {}",
            step.id
        );
        let release = script(db, &step.uses).with_context(|| format!("Step {}", step.id))?;
        let visible = if group.is_some() {
            parallel.insert(step.id.clone());
            ensure!(parallel.len() <= 16, "PARALLEL_LIMIT");
            for resource in &release.manifest.resources {
                ensure!(
                    resources.insert(resource.clone()),
                    "PARALLEL_RESOURCE_CONFLICT {resource}"
                );
            }
            &before
        } else {
            &schemas
        };
        if let Some(test) = &step.when {
            check_binding(
                &Binding::From {
                    from: test.from.clone(),
                },
                &flow.input_schema,
                visible,
                None,
            )?;
        }
        validate_step(step, &release, &flow.input_schema, visible)
            .with_context(|| format!("Step {}", step.id))?;
        step.uses = release.revision;
        schemas.insert(step.id.clone(), release.manifest.output_schema);
    }
    check_binding(
        &flow.output,
        &flow.input_schema,
        &schemas,
        flow.output_schema.as_ref(),
    )
    .context("Flow output")?;
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&flow)?));
    let revision = format!("trial:flow:{digest}");
    Ok(Published {
        flow,
        revision,
        digest,
    })
}

fn validate_step(
    step: &FlowStep,
    script: &Release,
    input: &Value,
    outputs: &BTreeMap<String, Value>,
) -> Result<()> {
    let schema = &script.manifest.input_schema;
    let object = resolve(schema, schema)?;
    for field in object["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        ensure!(step.input.contains_key(field), "MISSING_BINDING {field}");
    }
    for (name, binding) in &step.input {
        let dest = object["properties"].get(name);
        ensure!(
            dest.is_some() || object["additionalProperties"] != false,
            "UNKNOWN_INPUT {name}"
        );
        let expected = dest.map(|v| resolve(schema, v)).transpose()?;
        check_binding(binding, input, outputs, expected)
            .with_context(|| format!("input.{name}"))?;
    }
    Ok(())
}

// Follow local references when comparing declared types. The JSON Schema
// validator still checks the complete resolved object before every dispatch.
fn resolve<'a>(root: &'a Value, mut schema: &'a Value) -> Result<&'a Value> {
    for _ in 0..32 {
        let Some(reference) = schema["$ref"].as_str() else {
            return Ok(schema);
        };
        let pointer = reference
            .strip_prefix('#')
            .context("Expected a local schema reference")?;
        schema = root
            .pointer(pointer)
            .with_context(|| format!("Unknown schema reference {reference}"))?;
    }
    bail!("Cyclic schema reference")
}

fn check_binding(
    binding: &Binding,
    input: &Value,
    outputs: &BTreeMap<String, Value>,
    expected: Option<&Value>,
) -> Result<()> {
    let actual = match binding {
        Binding::Literal { value } => {
            if let Some(dest) = expected
                && let Err(e) = jsonschema::validate(dest, value)
            {
                bail!("INVALID_CONSTANT {e}")
            }
            return Ok(());
        }
        Binding::From { from } => {
            let (schema, path) = reference(from, input, outputs)?;
            let mut current = resolve(schema, schema)?;
            for name in path {
                let field = current["properties"]
                    .get(name)
                    .with_context(|| format!("UNKNOWN_FIELD {from}"))?;
                current = resolve(schema, field)?;
            }
            current
        }
    };
    if let (Some(left), Some(right)) = (
        actual["type"].as_str(),
        expected.and_then(|v| v["type"].as_str()),
    ) {
        ensure!(
            left == right || (left == "integer" && right == "number"),
            "TYPE_MISMATCH {left} -> {right}"
        );
    }
    Ok(())
}

// Resolve the same reference grammar against schema roots and actual JSON values.
fn reference<'a, 'b>(
    from: &'b str,
    input: &'a Value,
    outputs: &'a BTreeMap<String, Value>,
) -> Result<(&'a Value, std::str::Split<'b, char>)> {
    let mut parts = from.split('.');
    match parts.next() {
        Some("input") => Ok((input, parts)),
        Some("steps") => {
            let id = parts.next().context("Missing step ID")?;
            ensure!(parts.next() == Some("output"), "INVALID_REFERENCE {from}");
            let source = outputs
                .get(id)
                .with_context(|| format!("UNKNOWN_OR_FORWARD_STEP {id}"))?;
            Ok((source, parts))
        }
        _ => bail!("INVALID_REFERENCE {from}"),
    }
}

pub fn select_output(
    binding: &Binding,
    input: &Value,
    outputs: &BTreeMap<String, Value>,
    schema: Option<&Value>,
) -> Result<Value> {
    let value = bind(binding, input, outputs).context("Flow output")?;
    if let Some(schema) = schema
        && let Err(error) = jsonschema::validate(schema, &value)
    {
        bail!("INVALID_FLOW_OUTPUT {error}")
    }
    Ok(value)
}

pub fn bind(binding: &Binding, input: &Value, outputs: &BTreeMap<String, Value>) -> Result<Value> {
    match binding {
        Binding::Literal { value } => Ok(value.clone()),
        Binding::From { from } => {
            let (mut value, path) = reference(from, input, outputs)?;
            for name in path {
                value = value
                    .get(name)
                    .with_context(|| format!("MISSING_VALUE {from}"))?;
            }
            Ok(value.clone())
        }
    }
}
