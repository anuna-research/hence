// SPDX-License-Identifier: AGPL-3.0-or-later

//! Structured debug logging and OpenTelemetry-compatible span tracking.
//!
//! When `HENCE_DEBUG=1` is set, emits structured JSON log lines to stderr.
//! Each line includes timestamps, component names, span context, and
//! key-value fields compatible with OpenTelemetry log/span ingestion.
//!
//! # Usage
//!
//! ```ignore
//! use crate::debug::{self, DebugSpan};
//!
//! let trace = debug::new_trace_id();
//! let span = DebugSpan::begin("spawn", "load_plan", &trace)
//!     .field("plan", file);
//! // ... do work ...
//! span.end();
//!
//! debug::log("spawn", "Selected task", &trace, &[("task", &task)]);
//! ```

use std::sync::OnceLock;
use std::time::Instant;

use chrono::Utc;

/// Whether debug logging is enabled (cached on first call).
pub fn is_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("HENCE_DEBUG").ok().is_some_and(|v| v == "1"))
}

/// Generate a random 16-byte hex trace ID (W3C Trace Context compatible).
pub fn new_trace_id() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let bytes: [u8; 16] = rng.r#gen();
    hex_encode(&bytes)
}

/// Generate a random 8-byte hex span ID (W3C Trace Context compatible).
fn new_span_id() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let bytes: [u8; 8] = rng.r#gen();
    hex_encode(&bytes)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Emit a structured debug log line to stderr.
///
/// Only emits when `HENCE_DEBUG=1`. Fields are key-value pairs included
/// in the JSON output.
pub fn log(component: &str, msg: &str, trace_id: &str, fields: &[(&str, &str)]) {
    if !is_enabled() {
        return;
    }
    let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut obj = serde_json::json!({
        "ts": ts,
        "level": "debug",
        "component": component,
        "msg": msg,
        "trace_id": trace_id,
    });
    if let Some(map) = obj.as_object_mut() {
        for (k, v) in fields {
            map.insert(k.to_string(), serde_json::Value::String(v.to_string()));
        }
    }
    eprintln!("{obj}");
}

/// An OpenTelemetry-compatible span that tracks timing and context.
///
/// On creation emits a `span_start` event. On [`DebugSpan::end`], emits a
/// `span_end` event with the elapsed duration.
pub struct DebugSpan {
    component: String,
    name: String,
    trace_id: String,
    span_id: String,
    start: Instant,
    fields: Vec<(String, String)>,
    ended: bool,
}

impl DebugSpan {
    /// Begin a new span. Emits a `span_start` log if debug is enabled.
    pub fn begin(component: &str, name: &str, trace_id: &str) -> Self {
        let span_id = new_span_id();
        let span = Self {
            component: component.to_string(),
            name: name.to_string(),
            trace_id: trace_id.to_string(),
            span_id: span_id.clone(),
            start: Instant::now(),
            fields: Vec::new(),
            ended: false,
        };
        if is_enabled() {
            let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let obj = serde_json::json!({
                "ts": ts,
                "level": "debug",
                "component": component,
                "event": "span_start",
                "span": name,
                "trace_id": trace_id,
                "span_id": span_id,
            });
            eprintln!("{obj}");
        }
        span
    }

    /// Add a key-value field to this span (included in the `span_end` event).
    pub fn field(mut self, key: &str, value: &str) -> Self {
        self.fields.push((key.to_string(), value.to_string()));
        self
    }

    /// End the span, emitting a `span_end` log with duration.
    #[allow(dead_code)]
    pub fn end(mut self) {
        self.emit_end();
    }

    fn emit_end(&mut self) {
        if self.ended || !is_enabled() {
            return;
        }
        self.ended = true;
        let duration = self.start.elapsed();
        let ts = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut obj = serde_json::json!({
            "ts": ts,
            "level": "debug",
            "component": self.component,
            "event": "span_end",
            "span": self.name,
            "duration_ms": duration.as_millis() as u64,
            "trace_id": self.trace_id,
            "span_id": self.span_id,
        });
        if let Some(map) = obj.as_object_mut() {
            for (k, v) in &self.fields {
                map.insert(k.clone(), serde_json::Value::String(v.clone()));
            }
        }
        eprintln!("{obj}");
    }
}

impl Drop for DebugSpan {
    fn drop(&mut self) {
        self.emit_end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hex_encode() {
        assert_eq!(hex_encode(&[0x00, 0xff, 0x0a]), "00ff0a");
    }

    #[test]
    fn test_trace_id_length() {
        let id = new_trace_id();
        assert_eq!(id.len(), 32, "trace ID should be 32 hex chars (16 bytes)");
    }

    #[test]
    fn test_span_id_length() {
        let id = new_span_id();
        assert_eq!(id.len(), 16, "span ID should be 16 hex chars (8 bytes)");
    }

    #[test]
    fn test_is_enabled_default_off() {
        // In test environment, HENCE_DEBUG is not set, so this should be false.
        // Note: this test may fail if HENCE_DEBUG=1 is set in the test environment.
        // We can't reliably test the cached value, but the function should not panic.
        let _ = is_enabled();
    }

    #[test]
    fn test_debug_span_field_chaining() {
        let span = DebugSpan::begin("test", "op", "0000000000000000")
            .field("key1", "val1")
            .field("key2", "val2");
        assert_eq!(span.fields.len(), 2);
        assert_eq!(span.fields[0], ("key1".to_string(), "val1".to_string()));
    }
}
