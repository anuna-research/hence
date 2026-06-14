// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! hence — CLI for multi-agent LLM plan coordination using defeasible logic
//!
//! Agents generate plans in SPL format. This tool reasons about next steps,
//! assignments, and completion. Multiple agents query the same plan and
//! accumulate facts as work progresses.

mod afs;
// SPAKE2 handshake (CON-007.3) is implemented but not yet wired into the
// sync session; remove this allow once it is.
#[allow(dead_code)]
mod auth;
mod color;
mod commands;
mod config;
mod container;
mod context;
mod debug;
mod error;
mod events;
mod filelock;
mod headless;
mod hooks;
mod identity;
mod lifecycle;
mod locator;
mod p2p;
mod passphrase;
mod plan;
mod plugin;
mod progress;
mod providers;
mod quiet;
mod session;
mod signal;
mod storage;
mod swarm;
mod sync;
mod task;
mod translate;
mod tty;
mod validators;

use clap::Parser;

use commands::app::{
    AgentCommands, Cli, Commands, LearnCommands, PlanCommands, QueryCommands, RemoteCommands,
    TaskCommands,
};

/// Read a passphrase from stdin (one line, trimmed).
fn read_passphrase_stdin() -> Result<String, error::CliError> {
    use std::io::BufRead;
    let stdin = std::io::stdin();
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    let passphrase = line.trim().to_string();
    if passphrase.is_empty() {
        return Err(error::CliError::validation(
            "No passphrase provided on stdin",
        ));
    }
    Ok(passphrase)
}

/// Resolve plan file: positional arg > --file/-f flag > HENCE_PLAN env var.
fn resolve_file(
    positional: &Option<String>,
    global: &Option<String>,
) -> Result<String, error::CliError> {
    positional
        .clone()
        .or_else(|| global.clone())
        .ok_or_else(|| {
            error::CliError::validation(
                "No plan file specified. Provide a positional argument, --file/-f flag, or set HENCE_PLAN",
            )
        })
}

/// Resolve watch file arguments: use positional args if provided, else fall
/// back to global --file / HENCE_PLAN.
fn resolve_watch_files(
    positional: &[String],
    global: &Option<String>,
) -> Result<Vec<String>, error::CliError> {
    if positional.is_empty() {
        resolve_file(&None, global).map(|f| vec![f])
    } else {
        Ok(positional.to_vec())
    }
}

fn main() {
    signal::install_handlers();

    let cli = Cli::parse();
    color::init(cli.no_color);
    quiet::init(cli.quiet);
    let agent = cli.agent();
    let global_file = cli.file();

    let command = match cli.command {
        Some(cmd) => cmd,
        None => {
            print_bare_help();
            return;
        }
    };

    let result = match command {
        // ── Namespace: plan ──────────────────────────────────
        Commands::Plan(sub) => match sub {
            PlanCommands::Init {
                ref file,
                ref template,
            } => commands::init::run(file, template),
            PlanCommands::Validate {
                ref file,
                strict,
                json,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::validate::run(&f, strict, json)),
            PlanCommands::Info { ref file, json } => {
                resolve_file(file, &global_file).and_then(|f| commands::info::run(&f, json))
            }
            PlanCommands::Status {
                ref file,
                json,
                trust,
                ref at,
                ref policy,
            } => resolve_file(file, &global_file).and_then(|f| {
                commands::status::run(
                    &f,
                    json,
                    trust,
                    at.as_deref(),
                    policy.as_deref(),
                    agent.as_deref(),
                )
            }),
            PlanCommands::Board {
                ref file,
                json,
                verbose,
                tree,
                dag,
                agent: ref board_agent,
                ref format,
            } => resolve_file(file, &global_file).and_then(|f| {
                let effective_agent = board_agent.as_deref().or(agent.as_deref());
                commands::board::run(
                    &f,
                    json,
                    verbose,
                    tree,
                    dag,
                    effective_agent,
                    format.as_deref(),
                )
            }),
            PlanCommands::Summary { ref file, json } => {
                resolve_file(file, &global_file).and_then(|f| commands::summary::run(&f, json))
            }
            PlanCommands::Translate {
                ref spec,
                agent: ref translate_agent,
                ref output,
                ref context,
            } => {
                let effective_agent = translate_agent.as_deref().or(agent.as_deref());
                commands::translate::run(
                    spec,
                    effective_agent,
                    output.as_deref(),
                    context.as_deref(),
                )
            }
            PlanCommands::Review {
                ref file,
                agent: ref review_agent,
                ref context,
                json,
            } => resolve_file(file, &global_file).and_then(|f| {
                let effective_agent = review_agent.as_deref().or(agent.as_deref());
                commands::review::run(&f, effective_agent, context.as_deref(), json)
            }),
            PlanCommands::Decompose {
                ref file,
                ref task,
                agent: ref decompose_agent,
                ref output,
                merge,
                ref context,
                json,
                max_subtasks,
                prompt_only,
                stdin_mode,
            } => resolve_file(file, &global_file).and_then(|f| {
                let effective_agent = decompose_agent.as_deref().or(agent.as_deref());
                commands::decompose::run(
                    &f,
                    task,
                    effective_agent,
                    output.as_deref(),
                    merge,
                    context.as_deref(),
                    json,
                    max_subtasks,
                    prompt_only,
                    stdin_mode,
                )
            }),
            PlanCommands::Journal {
                ref file,
                exploration,
                ref finding,
                ref description,
                ref confidence,
                ref approach,
                ref builds_on,
                ref supersedes,
                ref defeat,
                promising,
                ref insight,
                ref partial,
            } => resolve_file(file, &global_file).and_then(|f| {
                commands::journal::run(
                    &f,
                    exploration,
                    finding.as_deref(),
                    insight.as_deref(),
                    partial.as_deref(),
                    description,
                    confidence.as_deref(),
                    approach.as_deref(),
                    builds_on.as_deref(),
                    supersedes.as_deref(),
                    defeat.as_deref(),
                    promising,
                    agent.as_deref(),
                )
            }),
            PlanCommands::Findings { file, json } => {
                resolve_file(&file, &global_file).and_then(|f| commands::findings::run(&f, json))
            }
        },

        // ── Namespace: task ──────────────────────────────────
        Commands::Task(sub) => match sub {
            TaskCommands::Next { ref file, json } => resolve_file(file, &global_file)
                .and_then(|f| commands::next::run(&f, json, agent.as_deref())),
            TaskCommands::Assign { ref file, json } => resolve_file(file, &global_file)
                .and_then(|f| commands::assign::run(&f, json, agent.as_deref())),
            TaskCommands::Complete { ref file, ref task } => resolve_file(file, &global_file)
                .and_then(|f| commands::complete::run(&f, task, agent.as_deref())),
            TaskCommands::Claim {
                ref file,
                ref task,
                force,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::claim::run(&f, task, agent.as_deref(), force)),
            TaskCommands::Unclaim { ref file, ref task } => resolve_file(file, &global_file)
                .and_then(|f| commands::unclaim::run(&f, task, agent.as_deref())),
            TaskCommands::Block {
                ref file,
                ref task,
                ref reason,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::block::run(&f, task, reason, agent.as_deref())),
            TaskCommands::Unblock { ref file, ref task } => resolve_file(file, &global_file)
                .and_then(|f| commands::unblock::run(&f, task, agent.as_deref())),
            TaskCommands::Assert {
                ref file,
                ref spl,
                ref task,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::assert::run(&f, spl, agent.as_deref(), task.as_deref())),
        },

        // ── Namespace: agent ─────────────────────────────────
        Commands::Agent(sub) => match sub {
            AgentCommands::Spawn {
                ref file,
                agent: ref spawn_agent,
                ref task,
                cleanup,
                no_merge,
                show_prompt,
                dry_run,
                token_budget,
                trust_plan_checks,
                ref lease_ttl,
                ref idle_timeout,
                ref timeout,
                ref events,
                ref session,
                json,
            } => {
                if json && events.as_deref() == Some("-") {
                    Err(error::CliError::new(
                        "--events - and --json both write to stdout; \
                         use --events <file> to separate event output from JSON result",
                    ))
                } else {
                    resolve_file(file, &global_file).and_then(|f| {
                        let effective_agent = spawn_agent.as_deref().or(agent.as_deref());
                        let spawn_ctx = commands::spawn::SpawnContext {
                            file: &f,
                            agent_name: effective_agent,
                            task_override: task.as_deref(),
                            cleanup,
                            no_merge,
                            show_prompt,
                            dry_run,
                            token_budget,
                            trust_plan_checks,
                            lease_ttl: lease_ttl.as_deref(),
                            idle_timeout: idle_timeout.as_deref(),
                            timeout: timeout.as_deref(),
                            json,
                        };

                        if let Some(session_name) = session {
                            let store = session::SessionStore::open()
                                .and_then(|s| s.get_or_create(session_name, &f).map(|_| s));
                            if let Err(e) = store {
                                let warn = color::warn_prefix_lower(color::use_color_stderr());
                                eprintln!("{warn} failed to open session store: {e}");
                            }
                        }

                        events::EventSink::open(events.as_deref(), session.clone())
                            .and_then(|mut sink| commands::spawn::run(&spawn_ctx, &mut sink))
                    })
                }
            }
            AgentCommands::Watch {
                ref file,
                spawn,
                cleanup,
                max_tasks,
                delay,
                pool,
                dry_run,
                ref events,
                ref session,
                json,
            } => {
                if json && events.as_deref() == Some("-") {
                    Err(error::CliError::new(
                        "--events - and --json both write to stdout; \
                         use --events <file> to separate event output from JSON result",
                    ))
                } else {
                    // Resolve files: use positional args if provided, else
                    // fall back to global --file / HENCE_PLAN.
                    resolve_watch_files(file, &global_file).and_then(|files| {
                        let primary = files[0].clone();

                        if let Some(session_name) = session {
                            let store = session::SessionStore::open()
                                .and_then(|s| s.get_or_create(session_name, &primary).map(|_| s));
                            if let Err(e) = store {
                                let warn = color::warn_prefix_lower(color::use_color_stderr());
                                eprintln!("{warn} failed to open session store: {e}");
                            }
                        }

                        let file_refs: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
                        let result = events::EventSink::open(events.as_deref(), session.clone())
                            .and_then(|mut sink| {
                                commands::watch::run(
                                    &file_refs,
                                    spawn,
                                    agent.as_deref(),
                                    cleanup,
                                    max_tasks,
                                    delay,
                                    pool,
                                    dry_run,
                                    json,
                                    &mut sink,
                                )
                            });

                        if result.is_ok()
                            && let Some(session_name) = session
                            && let Ok(store) = session::SessionStore::open()
                            && let Ok(Some(mut sess)) = store.get_by_name(session_name)
                        {
                            sess.status = session::SessionStatus::Completed;
                            let _ = store.update(&sess);
                        }

                        result
                    })
                }
            }
            AgentCommands::Whoami { json } => commands::whoami::run(json),
        },

        // ── Namespace: remote ────────────────────────────────
        Commands::Remote(sub) => match sub {
            RemoteCommands::New { ref file } => commands::remote::new::run(file.as_deref()),
            RemoteCommands::Cp {
                ref src,
                ref dst,
                p2p,
            } => {
                if src == "-" && dst.as_deref() == Some("-") {
                    Err(error::CliError::new(
                        "Cannot read both src and dst from stdin",
                    ))
                } else {
                    let resolved_src = if src == "-" {
                        read_passphrase_stdin()
                    } else {
                        Ok(src.clone())
                    };
                    let resolved_dst = match dst {
                        Some(d) if d == "-" => read_passphrase_stdin().map(Some),
                        other => Ok(other.clone()),
                    };
                    resolved_src.and_then(|s| {
                        resolved_dst.and_then(|d| commands::remote::cp::run(&s, d.as_deref(), p2p))
                    })
                }
            }
            RemoteCommands::Ls { verbose, json } => commands::remote::ls::run(verbose, json),
            RemoteCommands::Rm { ref url, dry_run } => commands::remote::rm::run(url, dry_run),
            RemoteCommands::Serve { ref listen } => commands::serve::run(listen),
            RemoteCommands::Forget {
                ref passphrase,
                dry_run,
            } => match passphrase {
                Some(p) => commands::forget::run(p, dry_run),
                None => {
                    passphrase::read_passphrase().and_then(|p| commands::forget::run(&p, dry_run))
                }
            },
        },

        // ── Namespace: query ─────────────────────────────────
        Commands::Query(sub) => match sub {
            QueryCommands::Explain {
                ref file,
                ref literal,
                json,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::explain::run(&f, literal, json)),
            QueryCommands::WhyNot {
                ref file,
                ref literal,
                json,
            } => resolve_file(file, &global_file)
                .and_then(|f| commands::why_not::run(&f, literal, json)),
            QueryCommands::Require {
                ref file,
                ref literal,
                verbose,
                ref assume,
                json,
            } => resolve_file(file, &global_file).and_then(|f| {
                commands::require::run(&f, literal, verbose, assume.as_deref(), json)
            }),
            QueryCommands::WhatIf {
                ref file,
                ref facts,
                json,
            } => commands::what_if::run(file, facts, json),
            QueryCommands::Describe {
                ref file,
                ref labels,
                json,
            } => commands::describe::run(file, labels, json),
            QueryCommands::Trace { ref file } => {
                resolve_file(file, &global_file).and_then(|f| commands::trace::run(&f))
            }
        },

        // ── Namespace: learn ─────────────────────────────────
        Commands::Learn(sub) => match sub {
            LearnCommands::ExtractLog {
                ref files,
                ref format,
            } => commands::mining::extract_log::run(files, format.as_deref()),
            LearnCommands::Rules {
                ref files,
                ref format,
                min_support,
                min_confidence,
            } => {
                commands::mining::learn::run(files, format.as_deref(), min_support, min_confidence)
            }
            LearnCommands::ValidateRules {
                ref traces,
                ref against,
                ref format,
            } => commands::mining::validate_rules::run(traces, against, format.as_deref()),
        },

        // ── Top-level commands ───────────────────────────────
        Commands::Llm { ref format } => commands::llm::run(format.as_deref()),
        Commands::Completions { shell } => commands::completions::run(shell),
        Commands::Skill { ref action } => {
            if action == "init" {
                commands::skill::run()
            } else {
                Err(error::CliError::new(format!(
                    "Unknown skill action: {action}. Use: hence skill init"
                )))
            }
        }
        Commands::Session { ref name, json } => commands::session::run_show(name, json),
        Commands::Sessions { json } => commands::session::run_list(json),
        Commands::Repl { ref file } => {
            let effective: Option<std::path::PathBuf> = file
                .clone()
                .map(Some)
                .unwrap_or_else(|| global_file.as_ref().map(std::path::PathBuf::from));
            commands::repl::run(effective.as_deref())
        }

        // ── External plugin commands ─────────────────────────
        Commands::External(ref args) => {
            if args.is_empty() {
                Err(error::CliError::new("No external command specified"))
            } else {
                let name = &args[0];
                let rest: Vec<String> = args[1..].to_vec();
                plugin::exec_external_command(name, &rest)
            }
        }
    };

    if let Err(e) = result {
        e.exit();
    }
}

fn print_bare_help() {
    println!(
        "\
hence — multi-agent plan coordination using defeasible logic

Commands:
  hence plan    init | validate | info | status | board | summary | translate | review | decompose
  hence task    next | assign | complete | claim | unclaim | block | unblock | assert
  hence agent   spawn | watch | whoami
  hence remote  new | cp | ls | rm | serve | forget
  hence query   explain | why-not | require | what-if | describe | trace
  hence learn   extract-log | rules | validate-rules

Quick start:
  hence plan init plan.spl        Create a new plan
  hence plan board plan.spl       View task board
  hence task next plan.spl        See available tasks
  hence task claim auth plan.spl  Claim a task

Set HENCE_PLAN or use -f/--file to avoid repeating the plan path:
  export HENCE_PLAN=plan.spl
  hence plan board                View task board
  hence task next                 See available tasks

Run 'hence --help' for all commands, or 'hence llm' for the SPL reference.
Docs: https://hence.run/docs"
    );
}
