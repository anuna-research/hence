// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP client for hence.run API.
//!
//! Endpoints:
//! - POST /create — create a new plan
//! - GET /p/{token}/log — fetch log entries
//! - POST /p/{token}/append — append signed forms
//! - POST /p/{token}/archive — archive a plan (admin only)

use std::collections::BTreeMap;
use std::path::PathBuf;

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};

use crate::error::CliError;
use crate::identity;

const BASE_URL: &str = "https://hence.run";
const PLANS_FILE: &str = "plans.json";

// ── URL helpers ──────────────────────────────────────────

/// Extract the capability token from a hence.run URL.
/// e.g. `https://hence.run/p/abc123` → `Some("abc123")`
pub fn extract_token(url: &str) -> Option<String> {
    let re = regex::Regex::new(r"hence\.run/p/([A-Za-z0-9_-]+)").unwrap();
    re.captures(url).map(|c| c[1].to_string())
}

// ── HTTP helpers ─────────────────────────────────────────

/// Make a GET request and return parsed JSON.
fn api_get(path: &str) -> Result<serde_json::Value, CliError> {
    let url = format!("{BASE_URL}{path}");
    let response = ureq::get(&url)
        .header("Accept", "application/json")
        .call();

    match response {
        Ok(mut resp) => {
            let body: serde_json::Value = resp.body_mut().read_json()
                .map_err(|e| CliError::new(format!("Failed to parse response: {e}")))?;
            Ok(body)
        }
        Err(ureq::Error::StatusCode(code)) => {
            Err(map_status_error("GET", code, path))
        }
        Err(e) => Err(CliError::new(format!("HTTP request failed: {e}"))),
    }
}

/// Make a POST request with JSON body and return parsed JSON.
fn api_post(path: &str, body: &serde_json::Value) -> Result<serde_json::Value, CliError> {
    let url = format!("{BASE_URL}{path}");
    let response = ureq::post(&url)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .send_json(body);

    match response {
        Ok(mut resp) => {
            let body: serde_json::Value = resp.body_mut().read_json()
                .map_err(|e| CliError::new(format!("Failed to parse response: {e}")))?;
            Ok(body)
        }
        Err(ureq::Error::StatusCode(code)) => {
            Err(map_status_error("POST", code, path))
        }
        Err(e) => Err(CliError::new(format!("HTTP request failed: {e}"))),
    }
}

/// Map HTTP status codes to descriptive errors.
fn map_status_error(method: &str, code: u16, path: &str) -> CliError {
    let msg = match code {
        400 => "Bad request: invalid payload",
        401 => "Invalid signature",
        403 => "Forbidden: token invalid, expired, or insufficient scope",
        404 => "Plan not found",
        410 => "Plan has been archived",
        429 => "Rate limited. Try again later.",
        _ => "",
    };
    if msg.is_empty() {
        CliError::new(format!("{method} {path}: HTTP {code}"))
    } else {
        CliError::new(msg)
    }
}

// ── Signing ──────────────────────────────────────────────

/// Canonicalize a JSON value for signing (sorted keys, no extra whitespace).
fn canonicalize_json(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Object(map) => {
            let mut sorted: BTreeMap<&str, &serde_json::Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.as_str(), v);
            }
            let pairs: Vec<String> = sorted
                .iter()
                .map(|(k, v)| format!("\"{}\":{}", k, canonicalize_json(v)))
                .collect();
            format!("{{{}}}", pairs.join(","))
        }
        serde_json::Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(|v| canonicalize_json(v)).collect();
            format!("[{}]", items.join(","))
        }
        serde_json::Value::String(s) => format!("\"{}\"", s),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Null => "null".to_string(),
    }
}

/// Sign a payload with Ed25519 and return the signed envelope.
fn sign_payload(
    payload: &serde_json::Value,
    key: &SigningKey,
) -> serde_json::Value {
    let canonical = canonicalize_json(payload);
    let signature = key.sign(canonical.as_bytes());
    let pub_bytes = key.verifying_key().to_bytes();

    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;

    serde_json::json!({
        "payload": payload,
        "sig": b64.encode(signature.to_bytes()),
        "pubkey": b64.encode(pub_bytes),
    })
}

// ── Public API ───────────────────────────────────────────

/// Create a new plan on hence.run.
/// Returns the full response with plan_id, capabilities, and URLs.
pub fn create_plan(forms: &[String]) -> Result<serde_json::Value, CliError> {
    let body = if forms.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::json!({ "forms": forms })
    };
    api_post("/create", &body)
}

/// Fetch log entries from a remote plan.
/// Returns the list of form strings from all entries.
pub fn fetch_log(token: &str) -> Result<Vec<String>, CliError> {
    let resp = api_get(&format!("/p/{token}/log"))?;
    let empty = vec![];
    let entries = resp["entries"]
        .as_array()
        .unwrap_or(&empty);

    let mut forms = Vec::new();
    for entry in entries {
        if let Some(entry_forms) = entry["forms"].as_array() {
            for f in entry_forms {
                if let Some(s) = f.as_str() {
                    forms.push(s.to_string());
                }
            }
        }
    }
    Ok(forms)
}

/// Append signed forms to a remote plan.
pub fn append_forms(token: &str, forms: &[String]) -> Result<serde_json::Value, CliError> {
    let key = identity::load_or_create_identity()?;

    let payload = serde_json::json!({
        "forms": forms,
        "type": "append",
    });

    let signed = sign_payload(&payload, &key);
    api_post(&format!("/p/{token}/append"), &signed)
}

/// Archive a remote plan (requires admin token).
pub fn archive_plan(token: &str) -> Result<serde_json::Value, CliError> {
    api_post(&format!("/p/{token}/archive"), &serde_json::json!({}))
}

// ── Capability storage ───────────────────────────────────

/// Path to plans.json: ~/.config/hence/plans.json
fn plans_path() -> Result<PathBuf, CliError> {
    let config_dir = dirs::config_dir()
        .ok_or_else(|| CliError::new("Could not determine config directory"))?;
    Ok(config_dir.join("hence").join(PLANS_FILE))
}

/// Load stored plan capabilities from plans.json.
pub fn load_plans() -> Result<serde_json::Value, CliError> {
    let path = plans_path()?;
    if !path.exists() {
        return Ok(serde_json::json!({}));
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|e| CliError::new(format!("Failed to read plans.json: {e}")))?;
    serde_json::from_str(&content)
        .map_err(|e| CliError::new(format!("Invalid plans.json: {e}")))
}

/// Save plan capabilities to plans.json.
fn save_plans(plans: &serde_json::Value) -> Result<(), CliError> {
    let path = plans_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CliError::new(format!("Failed to create config dir: {e}")))?;
    }
    std::fs::write(&path, serde_json::to_string_pretty(plans)?)
        .map_err(|e| CliError::new(format!("Failed to write plans.json: {e}")))?;
    Ok(())
}

/// Store capabilities for a plan.
pub fn store_capabilities(
    plan_id: &str,
    admin: &str,
    append: &str,
    read: &str,
) -> Result<(), CliError> {
    let mut plans = load_plans()?;
    plans[plan_id] = serde_json::json!({
        "admin": admin,
        "append": append,
        "read": read,
        "created": chrono::Utc::now().to_rfc3339(),
    });
    save_plans(&plans)
}

/// Remove stored capabilities for a plan.
pub fn remove_capabilities(plan_id: &str) -> Result<(), CliError> {
    let mut plans = load_plans()?;
    if let Some(obj) = plans.as_object_mut() {
        obj.remove(plan_id);
    }
    save_plans(&plans)
}

/// Find the admin token for a given append/read token.
pub fn find_admin_token(token: &str) -> Result<Option<String>, CliError> {
    let plans = load_plans()?;
    if let Some(obj) = plans.as_object() {
        for (_id, caps) in obj {
            if caps["admin"].as_str() == Some(token)
                || caps["append"].as_str() == Some(token)
                || caps["read"].as_str() == Some(token)
            {
                return Ok(caps["admin"].as_str().map(|s| s.to_string()));
            }
        }
    }
    Ok(None)
}
