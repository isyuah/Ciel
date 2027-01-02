mod commands;
mod lifecycle;
mod workspace;

use super::*;
use crate::{
    terminal::{FOCUS, Screen, Size},
    test_support,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Env, Ime, Key};
use serde_json::json;

fn output(id: u64, text: &str) -> Value {
    json!({"method":"process/outputDelta","params":{"processHandle":format!("ciel-{id}"),"deltaBase64":STANDARD.encode(text)}})
}
