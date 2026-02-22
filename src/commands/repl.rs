// SPDX-License-Identifier: AGPL-3.0-or-later

use std::path::Path;

use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;

use spindle_core::conclusion::ConclusionType;
use spindle_core::literal::Literal;
use spindle_core::reason;
use spindle_core::theory::Theory;

use crate::error::CliError;
use crate::plan;

pub fn run(file: Option<&Path>) -> Result<(), CliError> {
    eprintln!("Hence Interactive REPL");
    eprintln!("Type 'help' for available commands, 'quit' to exit.");
    eprintln!("Enter SPL statements directly: (given fact), (normally label body head), etc.");
    eprintln!();

    let mut rl = DefaultEditor::new()
        .map_err(|e| CliError::new(format!("Failed to initialize readline: {e}")))?;

    // Load history if available
    let history_path = crate::identity::config_dir()
        .ok()
        .map(|d| d.join("repl_history"));
    if let Some(ref hp) = history_path {
        let _ = rl.load_history(hp);
    }

    // Accumulate SPL statements
    let mut spl_buffer = String::new();

    // Load initial file if provided
    if let Some(f) = file {
        let path_str = f.to_string_lossy();
        match std::fs::read_to_string(f) {
            Ok(content) => {
                spl_buffer.push_str(&content);
                spl_buffer.push('\n');
                eprintln!("Loaded: {path_str}");
                // Show initial status
                show_status(&spl_buffer);
            }
            Err(e) => {
                eprintln!("Warning: Could not load {path_str}: {e}");
            }
        }
    }

    loop {
        match rl.readline("hence> ") {
            Ok(line) => {
                let input = line.trim();
                if input.is_empty() {
                    continue;
                }

                let _ = rl.add_history_entry(input);

                match input {
                    "quit" | "exit" | "(quit)" | "(exit)" => {
                        eprintln!("Goodbye!");
                        break;
                    }
                    "help" | "(help)" => {
                        print_help();
                    }
                    "status" | "(status)" => {
                        show_status(&spl_buffer);
                    }
                    "clear" | "(clear)" => {
                        spl_buffer.clear();
                        eprintln!("Theory cleared.");
                    }
                    "show" | "(show)" => {
                        if spl_buffer.is_empty() {
                            println!("(empty theory)");
                        } else {
                            println!("{spl_buffer}");
                        }
                    }
                    _ if input.starts_with("load ") => {
                        let path = input.strip_prefix("load ").unwrap().trim();
                        match std::fs::read_to_string(path) {
                            Ok(content) => {
                                spl_buffer.push_str(&content);
                                spl_buffer.push('\n');
                                eprintln!("Loaded: {path}");
                                show_status(&spl_buffer);
                            }
                            Err(e) => eprintln!("Error loading {path}: {e}"),
                        }
                    }
                    _ if input.starts_with("explain ") => {
                        let literal = input.strip_prefix("explain ").unwrap().trim();
                        run_explain(&spl_buffer, literal);
                    }
                    _ if input.starts_with("why-not ") => {
                        let literal = input.strip_prefix("why-not ").unwrap().trim();
                        run_why_not(&spl_buffer, literal);
                    }
                    _ if input.starts_with("? ") => {
                        let literal = input.strip_prefix("? ").unwrap().trim();
                        run_query(&spl_buffer, literal);
                    }
                    _ if input.starts_with("require ") => {
                        let literal = input.strip_prefix("require ").unwrap().trim();
                        run_require(&spl_buffer, literal);
                    }
                    _ if input.starts_with("what-if ") => {
                        let facts_str = input.strip_prefix("what-if ").unwrap().trim();
                        let facts: Vec<String> =
                            facts_str.split(',').map(|s| s.trim().to_string()).collect();
                        run_what_if(&spl_buffer, &facts);
                    }
                    _ if input.starts_with('(') => {
                        // SPL statement - add to buffer
                        spl_buffer.push_str(input);
                        spl_buffer.push('\n');
                        // Verify it parses
                        match plan::parse_spl_string(&spl_buffer) {
                            Ok(_) => eprintln!("Added."),
                            Err(e) => {
                                // Remove the bad line
                                let lines: Vec<&str> = spl_buffer.lines().collect();
                                spl_buffer = lines[..lines.len() - 1].join("\n");
                                if !spl_buffer.is_empty() {
                                    spl_buffer.push('\n');
                                }
                                eprintln!("Parse error: {e}");
                            }
                        }
                    }
                    _ => {
                        eprintln!("Unknown command: {input}");
                        eprintln!("Type 'help' for available commands.");
                    }
                }
            }
            Err(ReadlineError::Interrupted) => {
                eprintln!("^C");
                continue;
            }
            Err(ReadlineError::Eof) => {
                eprintln!("\nGoodbye!");
                break;
            }
            Err(e) => {
                eprintln!("Error: {e}");
                break;
            }
        }
    }

    // Save history
    if let Some(ref hp) = history_path {
        if let Some(parent) = hp.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = rl.save_history(hp);
    }

    Ok(())
}

fn print_help() {
    eprintln!("SPL Statements:");
    eprintln!("  (given fact)                    Add a fact");
    eprintln!("  (normally label body head)      Add a defeasible rule");
    eprintln!("  (always label body head)        Add a strict rule");
    eprintln!("  (except label body head)        Add a defeater");
    eprintln!("  (prefer r2 r1)                  Add superiority");
    eprintln!();
    eprintln!("Theory Management:");
    eprintln!("  load <file>                     Load SPL file");
    eprintln!("  show                            Show current theory");
    eprintln!("  clear                           Clear all statements");
    eprintln!("  status                          Show all conclusions");
    eprintln!();
    eprintln!("Queries:");
    eprintln!("  ? <literal>                     Query if literal is provable");
    eprintln!("  explain <literal>               Show derivation");
    eprintln!("  why-not <literal>               Explain why not provable");
    eprintln!("  require <literal>               What facts are needed?");
    eprintln!("  what-if <fact1>, <fact2>, ...    Hypothetical reasoning");
    eprintln!();
    eprintln!("Other:");
    eprintln!("  help                            Show this help");
    eprintln!("  quit / exit                     Exit REPL");
}

fn reason_buffer(buffer: &str) -> Option<(Theory, Vec<spindle_core::conclusion::Conclusion>)> {
    if buffer.is_empty() {
        eprintln!("(empty theory)");
        return None;
    }
    match plan::parse_spl_string(buffer) {
        Ok(theory) => match reason(&theory) {
            Ok(conclusions) => Some((theory, conclusions)),
            Err(e) => {
                eprintln!("Reasoning error: {e}");
                None
            }
        },
        Err(e) => {
            eprintln!("Parse error: {e}");
            None
        }
    }
}

fn show_status(buffer: &str) {
    if let Some((_theory, conclusions)) = reason_buffer(buffer) {
        let positive: Vec<_> = conclusions.iter().filter(|c| c.is_positive()).collect();

        if positive.is_empty() {
            println!("No positive conclusions.");
        } else {
            for c in &positive {
                let sym = c.conclusion_type.symbol();
                let name = c.literal.name();
                if c.literal.negation {
                    println!("  {sym} ~{name}");
                } else {
                    println!("  {sym} {name}");
                }
            }
        }
    }
}

fn run_query(buffer: &str, literal_str: &str) {
    if let Some((_theory, conclusions)) = reason_buffer(buffer) {
        let found = conclusions
            .iter()
            .find(|c| c.is_positive() && !c.literal.negation && c.literal.name() == literal_str);

        match found {
            Some(c) => {
                let status = match c.conclusion_type {
                    ConclusionType::DefinitelyProvable => "definitely provable (+D)",
                    ConclusionType::DefeasiblyProvable => "defeasibly provable (+d)",
                    _ => "provable",
                };
                println!("{literal_str}: {status}");
            }
            None => {
                println!("{literal_str}: not provable");
            }
        }
    }
}

fn run_explain(buffer: &str, literal_str: &str) {
    if let Some((theory, _conclusions)) = reason_buffer(buffer) {
        let target = Literal::simple(literal_str);
        match spindle_core::explanation::explain(&theory, &target) {
            Ok(Some(expl)) => print!("{}", expl.to_natural_language()),
            Ok(None) => eprintln!("{literal_str}: no explanation available"),
            Err(e) => eprintln!("Explain error: {e}"),
        }
    }
}

fn run_why_not(buffer: &str, literal_str: &str) {
    if let Some((theory, _conclusions)) = reason_buffer(buffer) {
        let target = Literal::simple(literal_str);
        match spindle_core::query::why_not(&theory, &target) {
            Ok(result) => {
                if result.blocked_by.is_empty() {
                    println!("No rules found that could conclude {literal_str}.");
                } else {
                    for (i, b) in result.blocked_by.iter().enumerate() {
                        println!("  {}. {}", i + 1, b.explanation);
                        for lit in &b.missing_literals {
                            println!("     missing: {lit}");
                        }
                    }
                }
            }
            Err(e) => eprintln!("Why-not error: {e}"),
        }
    }
}

fn run_require(buffer: &str, literal_str: &str) {
    if let Some((theory, _conclusions)) = reason_buffer(buffer) {
        let target = Literal::simple(literal_str);
        match spindle_core::query::abduce(&theory, &target, 10) {
            Ok(result) => {
                if !result.has_solutions() {
                    println!("No hypotheses found for {literal_str}.");
                } else {
                    for (i, s) in result.solutions.iter().enumerate() {
                        let facts: Vec<String> = s.facts.iter().map(|l| l.to_string()).collect();
                        println!("  Path {}: {}", i + 1, facts.join(", "));
                    }
                }
            }
            Err(e) => eprintln!("Require error: {e}"),
        }
    }
}

fn run_what_if(buffer: &str, facts: &[String]) {
    if let Some((theory, conclusions)) = reason_buffer(buffer) {
        let mut hyp_theory = theory.clone();
        for (i, f) in facts.iter().enumerate() {
            let clean = f
                .trim()
                .strip_prefix("(given ")
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(f.trim());
            hyp_theory.add_rule(spindle_core::rule::Rule::fact(
                format!("hyp_{}", i + 1),
                Literal::simple(clean),
            ));
        }

        match reason(&hyp_theory) {
            Ok(new_conclusions) => {
                let orig_set: std::collections::HashSet<String> = conclusions
                    .iter()
                    .filter(|c| c.is_positive())
                    .map(|c| {
                        let n = c.literal.name();
                        if c.literal.negation {
                            format!("~{n}")
                        } else {
                            n.to_string()
                        }
                    })
                    .collect();

                let new_only: Vec<_> = new_conclusions
                    .iter()
                    .filter(|c| {
                        if !c.is_positive() {
                            return false;
                        }
                        let n = c.literal.name();
                        let key = if c.literal.negation {
                            format!("~{n}")
                        } else {
                            n.to_string()
                        };
                        !orig_set.contains(&key)
                    })
                    .collect();

                if new_only.is_empty() {
                    println!("No new conclusions.");
                } else {
                    println!("New conclusions:");
                    for c in &new_only {
                        let sym = c.conclusion_type.symbol();
                        let n = c.literal.name();
                        if c.literal.negation {
                            println!("  {sym} ~{n}");
                        } else {
                            println!("  {sym} {n}");
                        }
                    }
                }
            }
            Err(e) => eprintln!("Reasoning error: {e}"),
        }
    }
}
