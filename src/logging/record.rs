use super::{REDACTED, message};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use tracing::{
    Event,
    field::{Field, Visit},
};

#[derive(Serialize, Deserialize)]
pub struct Entry {
    #[serde(skip)]
    pub key: u64,
    pub timestamp: String,
    pub pid: u32,
    pub level: String,
    pub module: String,
    pub message: String,
    pub fields: Map<String, Value>,
}

impl Entry {
    pub(super) fn capture(event: &Event<'_>) -> Self {
        let meta = event.metadata();
        let mut entry = Self {
            key: 0,
            timestamp: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            pid: std::process::id(),
            level: meta.level().as_str().into(),
            module: meta.target().trim_start_matches("ciel::").into(),
            message: String::new(),
            fields: Map::new(),
        };
        event.record(&mut entry);
        entry
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).expect("log entries contain only JSON values")
    }

    pub(super) fn restore(line: &[u8]) -> Option<Self> {
        let mut row: Self = serde_json::from_slice(line).ok()?;
        // Apply the current policy to previous runs before showing or exporting them.
        row.message = message(&row.message).into();
        row.module = message(&row.module).into();
        row.fields.retain(|key, value| {
            if message(key) != key {
                return false;
            }
            if sensitive_field(key) || value.is_object() || value.is_array() {
                *value = REDACTED.into();
            } else if let Value::String(text) = value {
                *text = message(text).into();
            }
            true
        });
        Some(row)
    }

    fn insert(&mut self, field: &Field, value: Value) {
        let key = field.name();
        let value = if sensitive_field(key) {
            REDACTED.into()
        } else {
            value
        };
        self.fields.insert(key.into(), value);
    }
}

fn sensitive_field(key: &str) -> bool {
    let name = key.to_ascii_lowercase();
    [
        "input",
        "prompt",
        "params",
        "payload",
        "token",
        "answers",
        "output",
        "authorization",
        "password",
        "secret",
        "cookie",
        "api_key",
        "apikey",
        "api-key",
        "private_key",
        "privatekey",
    ]
    .iter()
    .any(|marker| name.contains(marker))
}

impl Visit for Entry {
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.insert(field, value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.insert(field, value.into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.insert(field, value.into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let value = message(value);
        if field.name() == "message" {
            self.message = value.into();
        } else {
            self.insert(field, value.into());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
}
