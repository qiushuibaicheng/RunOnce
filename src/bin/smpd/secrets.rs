use anyhow::{Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

pub struct Secrets(pub BTreeMap<String, String>);
pub fn value(key: &str) -> Option<String> {
    std::env::var(format!("SMP_SECRET_{key}"))
        .ok()
        .filter(|s| !s.is_empty())
}
impl Secrets {
    pub fn load(names: &[String]) -> Result<Self> {
        let mut items = BTreeMap::new();
        for key in names {
            let secret = value(key);
            ensure!(secret.is_some(), "SECRET_MISSING {key}");
            items.insert(key.clone(), secret.unwrap_or_default());
        }
        Ok(Self(items))
    }

    pub fn redact(&self, item: &mut Value) {
        if self.0.is_empty() {
            return;
        }
        match item {
            Value::String(s) => self.scrub(s),
            Value::Array(values) => {
                for v in values {
                    self.redact(v)
                }
            }
            Value::Object(map) => {
                for (mut k, mut v) in std::mem::take(map) {
                    self.scrub(&mut k);
                    self.redact(&mut v);
                    map.insert(k, v);
                }
            }
            _ => (),
        }
    }
    fn scrub(&self, s: &mut String) {
        let mut values = self.0.values().collect::<Vec<_>>();
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        for v in values {
            if s.contains(v) {
                *s = s.replace(v, "[REDACTED]");
            }
        }
    }
}

pub fn clear(cmd: &mut std::process::Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("SMP_SECRET_")
        {
            cmd.env_remove(key);
        }
    }
}
