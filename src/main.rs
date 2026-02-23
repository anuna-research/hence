// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! hence — CLI for multi-agent LLM plan coordination using defeasible logic
//!
//! Agents generate plans in SPL format. This tool reasons about next steps,
//! assignments, and completion. Multiple agents query the same plan and
//! accumulate facts as work progresses.

mod afs;
#[allow(dead_code)]
mod auth;
#[allow(dead_code)]
mod color;
mod commands;
mod config;
mod container;
mod context;
mod error;
mod events;
mod filelock;
#[allow(dead_code)]
mod headless;
mod hooks;
mod identity;
mod lifecycle;
mod locator;
#[allow(dead_code)]
mod p2p;
mod passphrase;
mod plan;
mod quiet;
mod plugin;
mod providers;
mod session;
#[allow(dead_code)]
mod storage;
#[allow(dead_code)]
mod swarm;
#[allow(dead_code)]
mod sync;
mod task;
mod translate;
mod validators;

use clap::Parser;

use commands::app::{Cli, Commands};

/// Signal handler: exit with 128+N (async-signal-safe via `_exit`).
#[cfg(unix)]
extern "C" fn signal_exit_handler(sig: libc::c_int) {
    unsafe { libc::_exit(error::EXIT_SIGNAL_BASE + sig) };
}

/// Install signal handlers so SIGINT/SIGTERM produce exit code 128+N.
///
/// Tokio-based commands (serve) override this via `sigaction` once their
/// runtime starts, getting graceful shutdown instead.
#[cfg(unix)]
fn install_signal_handlers() {
    unsafe {
        // Ensure SIGINT/SIGTERM are not blocked (may be inherited from parent).
        let mut unblock: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut unblock);
        libc::sigaddset(&mut unblock, libc::SIGINT);
        libc::sigaddset(&mut unblock, libc::SIGTERM);
        libc::sigprocmask(libc::SIG_UNBLOCK, &unblock, std::ptr::null_mut());

        libc::signal(
            libc::SIGINT,
            signal_exit_handler as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            signal_exit_handler as *const () as libc::sighandler_t,
        );
    }
}

fn main() {
    #[cfg(unix)]
    install_signal_handlers();

    let cli = Cli::parse();
    color::init(cli.no_color);
    quiet::init(cli.quiet);
    let agent = cli.agent();

    let result = match cli.command {
        // --- Display commands ---
        Commands::Status {
            ref file,
            json,
            trust,
            at,
            policy,
        } => commands::status::run(
            file,
            json,
            trust,
            at.as_deref(),
            policy.as_deref(),
            agent.as_deref(),
        ),
        Commands::Next { ref file, json } => commands::next::run(file, json, agent.as_deref()),
        Commands::Board {
            ref file,
            json,
            verbose,
            tree,
            dag,
            agent: ref board_agent,
            ref format,
        } => {
            let effective_agent = board_agent.as_deref().or(agent.as_deref());
            commands::board::run(
                file,
                json,
                verbose,
                tree,
                dag,
                effective_agent,
                format.as_deref(),
            )
        }
        Commands::Assign { ref file, json } => commands::assign::run(file, json, agent.as_deref()),
        Commands::Summary { ref file, json } => commands::summary::run(file, json),

        // --- Task lifecycle ---
        Commands::Complete { ref file, ref task } => {
            commands::complete::run(file, task, agent.as_deref())
        }
        Commands::Claim {
            ref file,
            ref task,
            force,
        } => commands::claim::run(file, task, agent.as_deref(), force),
        Commands::Unclaim { ref file, ref task } => {
            commands::unclaim::run(file, task, agent.as_deref())
        }
        Commands::Block {
            ref file,
            ref task,
            ref reason,
        } => commands::block::run(file, task, reason, agent.as_deref()),
        Commands::Unblock { ref file, ref task } => {
            commands::unblock::run(file, task, agent.as_deref())
        }
        Commands::Assert {
            ref file,
            ref spl,
            ref task,
        } => commands::assert::run(file, spl, agent.as_deref(), task.as_deref()),

        // --- Explanation commands ---
        Commands::Explain {
            ref file,
            ref literal,
            json,
        } => commands::explain::run(file, literal, json),
        Commands::WhyNot {
            ref file,
            ref literal,
            json,
        } => commands::why_not::run(file, literal, json),
        Commands::Require {
            ref file,
            ref literal,
            verbose,
            ref assume,
            json,
        } => commands::require::run(file, literal, verbose, assume.as_deref(), json),
        Commands::WhatIf {
            ref file,
            ref facts,
            json,
        } => commands::what_if::run(file, facts, json),
        Commands::Describe {
            ref file,
            ref labels,
            json,
        } => commands::describe::run(file, labels, json),

        // --- Utility commands ---
        Commands::Validate {
            ref file,
            strict,
            json,
        } => commands::validate::run(file, strict, json),
        Commands::Trace { ref file } => commands::trace::run(file),
        Commands::Info { ref file, json } => commands::info::run(file, json),
        Commands::Init { ref file } => commands::init::run(file),
        Commands::Llm { ref format } => commands::llm::run(format.as_deref()),
        Commands::Whoami { json } => commands::whoami::run(json),

        // --- Shell completions ---
        Commands::Completions { shell } => commands::completions::run(shell),

        // --- Skill management ---
        Commands::Skill { ref action } => {
            if action == "init" {
                commands::skill::run()
            } else {
                Err(error::CliError::new(format!(
                    "Unknown skill action: {action}. Use: hence skill init"
                )))
            }
        }

        // --- Remote plan commands ---
        Commands::New { ref file } => commands::remote::new::run(file.as_deref()),
        Commands::Cp {
            ref src,
            ref dst,
            p2p,
        } => commands::remote::cp::run(src, dst.as_deref(), p2p),
        Commands::Ls { verbose, json } => commands::remote::ls::run(verbose, json),
        Commands::Rm { ref url, dry_run } => commands::remote::rm::run(url, dry_run),
        Commands::Serve { ref listen } => commands::serve::run(listen),
        Commands::Forget {
            ref passphrase,
            dry_run,
        } => match passphrase {
            Some(p) => commands::forget::run(p, dry_run),
            None => passphrase::read_passphrase()
                .and_then(|pp| commands::forget::run(&pp, dry_run)),
        },

        // --- Process mining ---
        Commands::ExtractLog {
            ref files,
            ref format,
        } => commands::mining::extract_log::run(files, format.as_deref()),
        Commands::Learn {
            ref files,
            ref format,
            min_support,
            min_confidence,
        } => commands::mining::learn::run(files, format.as_deref(), min_support, min_confidence),
        Commands::ValidateRules {
            ref traces,
            ref against,
            ref format,
        } => commands::mining::validate_rules::run(traces, against, format.as_deref()),

        // --- Translation ---
        Commands::Translate {
            ref spec,
            agent: ref translate_agent,
            ref output,
            ref context,
        } => {
            let effective_agent = translate_agent.as_deref().or(agent.as_deref());
            commands::translate::run(spec, effective_agent, output.as_deref(), context.as_deref())
        }

        // --- Plan review ---
        Commands::Review {
            ref file,
            agent: ref review_agent,
            ref context,
            json,
        } => {
            let effective_agent = review_agent.as_deref().or(agent.as_deref());
            commands::review::run(file, effective_agent, context.as_deref(), json)
        }

        // --- Session management ---
        Commands::Session { ref name, json } => commands::session::run_show(name, json),
        Commands::Sessions { json } => commands::session::run_list(json),

        // --- Agent spawn ---
        Commands::Spawn {
            ref file,
            agent: ref spawn_agent,
            ref task,
            cleanup,
            no_merge,
            show_prompt,
            dry_run,
            token_budget,
            trust_plan_checks,
            ref events,
            ref session,
            json,
        } => {
            // Validate: --events - and --json both write to stdout
            if json && events.as_deref() == Some("-") {
                Err(error::CliError::new(
                    "--events - and --json both write to stdout; \
                     use --events <file> to separate event output from JSON result",
                ))
            } else {
                // For spawn, --agent flag on the Spawn variant takes precedence,
                // then the global --agent / HENCE_AGENT.
                let effective_agent = spawn_agent.as_deref().or(agent.as_deref());
                let spawn_ctx = commands::spawn::SpawnContext {
                    file,
                    agent_name: effective_agent,
                    task_override: task.as_deref(),
                    cleanup,
                    no_merge,
                    show_prompt,
                    dry_run,
                    token_budget,
                    trust_plan_checks,
                    json,
                };

                // Create/resume session record if --session is specified.
                if let Some(session_name) = session {
                    let store = session::SessionStore::open()
                        .and_then(|s| s.get_or_create(session_name, file).map(|_| s));
                    if let Err(e) = store {
                        eprintln!("warning: failed to open session store: {e}");
                    }
                }

                events::EventSink::open(events.as_deref(), session.clone())
                    .and_then(|mut sink| commands::spawn::run(&spawn_ctx, &mut sink))
            }
        }

        // --- Watch ---
        Commands::Watch {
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
            // Validate: --events - and --json both write to stdout
            if json && events.as_deref() == Some("-") {
                Err(error::CliError::new(
                    "--events - and --json both write to stdout; \
                     use --events <file> to separate event output from JSON result",
                ))
            } else {
                // Create/resume session record if --session is specified.
                if let Some(session_name) = session {
                    let store = session::SessionStore::open()
                        .and_then(|s| s.get_or_create(session_name, file).map(|_| s));
                    if let Err(e) = store {
                        eprintln!("warning: failed to open session store: {e}");
                    }
                }

                let result = events::EventSink::open(events.as_deref(), session.clone()).and_then(
                    |mut sink| {
                        commands::watch::run(
                            file,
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
                    },
                );

                // When watch completes successfully, mark the session as completed.
                if result.is_ok()
                    && let Some(session_name) = session
                    && let Ok(store) = session::SessionStore::open()
                    && let Ok(Some(mut sess)) = store.get_by_name(session_name)
                {
                    sess.status = session::SessionStatus::Completed;
                    let _ = store.update(&sess);
                }

                result
            }
        }

        // --- Interactive ---
        Commands::Repl { ref file } => commands::repl::run(file.as_deref()),

        // --- External plugin commands ---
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
