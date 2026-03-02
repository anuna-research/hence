// SPDX-License-Identifier: AGPL-3.0-or-later

use spindle_core::body::BodyLiteral;
use spindle_core::rule::RuleType;
use spindle_core::theory::MetaValue;

use crate::error::CliError;
use crate::plan;

pub fn run(file: &str, labels: &[String], json: bool) -> Result<(), CliError> {
    let sync_status = crate::p2p::maybe_pre_sync(file)?;

    let result = plan::load_and_reason(file)?;

    let results: Vec<serde_json::Value> = labels
        .iter()
        .map(|label| describe_one(&result, label))
        .collect();

    if json {
        if results.len() == 1 {
            println!("{}", serde_json::to_string_pretty(&results[0])?);
        } else {
            println!("{}", serde_json::to_string_pretty(&results)?);
        }
    } else {
        let thin_sep = if crate::tty::is_stdout_tty() {
            "\u{2500}"
        } else {
            "-"
        };
        for (i, (label, info)) in labels.iter().zip(results.iter()).enumerate() {
            if i > 0 {
                println!("{}", thin_sep.repeat(63));
            }
            display_one_human(label, info);
        }
    }

    if let Some(status) = sync_status {
        crate::p2p::print_sync_status(&status);
    }

    Ok(())
}

/// Format a literal name for SPL output, without wrapping in unnecessary parens.
fn format_literal_spl(lit: &spindle_core::literal::Literal) -> String {
    let name = lit.name();
    if lit.negation {
        format!("(not {name})")
    } else {
        name.to_string()
    }
}

/// Format a body literal for SPL output.
fn format_body_literal_spl(lit: &BodyLiteral) -> String {
    let name = lit.name();
    if lit.is_negated() {
        format!("(not {name})")
    } else {
        name.to_string()
    }
}

/// Format a rule in SPL style without extra parens on simple literals.
fn format_rule_spl(r: &spindle_core::rule::Rule) -> String {
    let keyword = match r.rule_type {
        RuleType::Fact => "given",
        spindle_core::rule::RuleType::Strict => "always",
        spindle_core::rule::RuleType::Defeasible => "normally",
        spindle_core::rule::RuleType::Defeater => "except",
    };

    if r.is_fact() {
        format!("({keyword} {})", format_literal_spl(&r.head[0]))
    } else {
        let body_spl = if r.body.len() == 1 {
            format_body_literal_spl(&r.body[0])
        } else {
            let parts: Vec<String> = r.body.iter().map(format_body_literal_spl).collect();
            format!("(and {})", parts.join(" "))
        };
        format!(
            "({keyword} {} {} {})",
            r.label,
            body_spl,
            format_literal_spl(&r.head[0])
        )
    }
}

fn describe_one(result: &plan::PlanResult, label: &str) -> serde_json::Value {
    // Find rules with matching label (non-facts)
    let matching_rules: Vec<_> = result
        .theory
        .rules()
        .filter(|r| r.label == label && r.rule_type != RuleType::Fact)
        .collect();

    // Find facts with matching head literal
    let matching_facts: Vec<_> = result
        .theory
        .facts()
        .filter(|r| r.head_literal().name() == label)
        .collect();

    // Check if this is a concluded literal
    let concluded = result
        .conclusions
        .iter()
        .find(|c| c.is_positive() && !c.literal.negation && c.literal.name() == label);

    // Find rules that conclude this literal
    let rules_concluding: Vec<_> =
        if matching_rules.is_empty() && matching_facts.is_empty() && concluded.is_some() {
            result
                .theory
                .rules()
                .filter(|r| r.rule_type != RuleType::Fact && r.head_literal().name() == label)
                .collect()
        } else {
            vec![]
        };

    // Get metadata
    let meta = result.theory.get_meta(label);
    let meta_json = meta_to_json(meta);

    if !matching_rules.is_empty() {
        let rules: Vec<serde_json::Value> = matching_rules
            .iter()
            .map(|r| {
                serde_json::json!({
                    "definition": format_rule_spl(r),
                    "meta": meta_json
                })
            })
            .collect();
        serde_json::json!({
            "label": label,
            "type": "rule",
            "rules": rules
        })
    } else if !matching_facts.is_empty() {
        let facts: Vec<serde_json::Value> = matching_facts
            .iter()
            .map(|r| {
                serde_json::json!({
                    "definition": format_rule_spl(r),
                    "meta": meta_json
                })
            })
            .collect();
        serde_json::json!({
            "label": label,
            "type": "fact",
            "facts": facts
        })
    } else if !rules_concluding.is_empty() {
        let derivations: Vec<serde_json::Value> = rules_concluding
            .iter()
            .map(|r| {
                serde_json::json!({
                    "definition": format_rule_spl(r),
                    "meta": meta_json
                })
            })
            .collect();
        serde_json::json!({
            "label": label,
            "type": "literal",
            "derivations": derivations
        })
    } else if !meta_json.is_null() {
        serde_json::json!({
            "label": label,
            "type": "literal",
            "meta": meta_json
        })
    } else {
        serde_json::json!({
            "label": label,
            "error": "Not found"
        })
    }
}

fn meta_to_json(meta: Option<&spindle_core::theory::Meta>) -> serde_json::Value {
    match meta {
        None => serde_json::Value::Null,
        Some(m) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in &m.properties {
                match v {
                    MetaValue::String(s) => {
                        obj.insert(k.clone(), serde_json::Value::String(s.clone()));
                    }
                    MetaValue::List(items) => {
                        obj.insert(
                            k.clone(),
                            serde_json::Value::Array(
                                items
                                    .iter()
                                    .map(|s| serde_json::Value::String(s.clone()))
                                    .collect(),
                            ),
                        );
                    }
                }
            }
            serde_json::Value::Object(obj)
        }
    }
}

fn display_one_human(label: &str, info: &serde_json::Value) {
    if let Some(error) = info.get("error") {
        println!("{label}: {}", error.as_str().unwrap_or("not found"));
        return;
    }

    let found_type = info["type"].as_str().unwrap_or("unknown");
    let type_label = match found_type {
        "rule" => "Label",
        "fact" => "Fact",
        _ => "Literal",
    };
    println!("{type_label}: {label}");
    println!();

    // Show definitions
    let items_key = match found_type {
        "rule" => "rules",
        "fact" => "facts",
        _ => "derivations",
    };

    if let Some(items) = info.get(items_key).and_then(|v| v.as_array()) {
        let def_label = match found_type {
            "rule" => "Rule",
            "fact" => "Definition",
            _ => "Derived by",
        };
        for item in items {
            if let Some(def) = item.get("definition").and_then(|v| v.as_str()) {
                println!("{def_label}: {def}");
            }
            println!();
            display_meta_human(item.get("meta"));
        }
    } else if let Some(meta) = info.get("meta") {
        display_meta_human(Some(meta));
    } else {
        println!("Meta: (none)");
    }
}

fn display_meta_human(meta: Option<&serde_json::Value>) {
    match meta {
        None | Some(serde_json::Value::Null) => {
            println!("Meta: (none)");
        }
        Some(serde_json::Value::Object(obj)) if obj.is_empty() => {
            println!("Meta: (none)");
        }
        Some(serde_json::Value::Object(obj)) => {
            println!("Meta:");
            // Standard keys first
            let standard = ["description", "source", "confidence", "justification"];
            for key in &standard {
                if let Some(v) = obj.get(*key)
                    && let Some(s) = v.as_str()
                {
                    println!("  {key}: {s}");
                }
            }
            // Extra keys
            let standard_set: std::collections::HashSet<&str> = standard.iter().copied().collect();
            for (k, v) in obj {
                if !standard_set.contains(k.as_str())
                    && let Some(s) = v.as_str()
                {
                    println!("  {k}: {s}");
                }
            }
        }
        _ => {
            println!("Meta: (none)");
        }
    }
}
