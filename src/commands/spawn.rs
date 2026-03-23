// SPDX-License-Identifier: AGPL-3.0-or-later

//! Spawn command — launch an agent to execute a task from a plan.
//!
//! Implements the full spawn lifecycle:
//! 1. Load plan and reason
//! 2. Detect/resolve agent provider
//! 3. Select a ready, unclaimed task
//! 4. Claim the task with agent-scoped versioned claims
//! 5. Create a worktree container
//! 6. Assemble context prompt
//! 7. Run lifecycle setup
//! 8. Spawn agent via PTY
//! 9. Evaluate results
//! 10. Write learnings to memory
//! 11. Merge and report (unless --no-merge)
//! 12. Optional cleanup

use std::path::{Path, PathBuf};
use std::time::Duration;

use regex::Regex;
use spindle_core::conclusion::Conclusion;
use spindle_core::theory::{MetaValue, Theory};

use crate::config::{self, ProvisionMode};
use crate::container::activity;
use crate::container::lifecycle_scripts;
use crate::container::prompt;
use crate::container::pty::{self, HenceEnvVars, PtyConfig};
use crate::container::supervisor::{self, ExitReason, SupervisorConfig};
use crate::container::worktree::{self, ContainerConfig};
use crate::context::constructor::{self, ConstructorConfig, MemoryContext, TaskMeta};
use crate::context::evaluator::{self, EvaluateCheck, EvaluatorConfig};
use crate::context::merge::{self, MergeConfig, MergeStatus};
use crate::debug::{self, DebugSpan};
use crate::error::CliError;
use crate::events::{EventBuilder, EventSink};
use crate::lifecycle;
use crate::plan::{self, Format, PlanResult};
use crate::providers::registry::ProviderDefinition;
#[allow(unused_imports)]
use crate::status;

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Immutable configuration for a spawn invocation.
pub struct SpawnContext<'a> {
    pub file: &'a str,
    pub agent_name: Option<&'a str>,
    pub task_override: Option<&'a str>,
    pub cleanup: bool,
    pub no_merge: bool,
    pub show_prompt: bool,
    pub dry_run: bool,
    pub token_budget: Option<usize>,
    pub trust_plan_checks: bool,
    pub lease_ttl: Option<&'a str>,
    pub idle_timeout: Option<&'a str>,
    pub timeout: Option<&'a str>,
    pub json: bool,
}

/// Run the spawn lifecycle.
pub fn run(ctx: &SpawnContext<'_>, sink: &mut EventSink) -> Result<(), CliError> {
    run_with_events(ctx, sink)
}

/// Inner spawn lifecycle with event emission.
///
/// Wraps the lifecycle so that failures emit `spawn_failed` before returning.
fn run_with_events(ctx: &SpawnContext<'_>, sink: &mut EventSink) -> Result<(), CliError> {
    match run_lifecycle(ctx, sink) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Best-effort spawn_failed event — we may not have a builder yet
            // if the error occurred before task selection, so build a minimal one.
            let eb = EventBuilder::new(ctx.file, None, None);
            let _ = sink.emit(&eb.spawn_failed(&e.message));
            Err(e)
        }
    }
}

/// Core spawn lifecycle with full event instrumentation.
fn run_lifecycle(ctx: &SpawnContext<'_>, sink: &mut EventSink) -> Result<(), CliError> {
    let file = ctx.file;
    let agent_name = ctx.agent_name;
    let task_override = ctx.task_override;
    let cleanup = ctx.cleanup;
    let no_merge = ctx.no_merge;
    let show_prompt = ctx.show_prompt;
    let token_budget = ctx.token_budget;
    let trust_plan_checks = ctx.trust_plan_checks;

    let trace_id = debug::new_trace_id();
    let _spawn_span = DebugSpan::begin("spawn", "lifecycle", &trace_id).field("plan", file);

    // ── 0. Pre-sync P2P plan ──────────────────────────────────────────────
    {
        let _span = DebugSpan::begin("spawn", "pre_sync", &trace_id);
        let sync_status = crate::p2p::maybe_pre_sync(file)?;
        if let Some(ref status) = sync_status {
            debug::log(
                "spawn",
                "P2P pre-sync completed",
                &trace_id,
                &[("peers", &status.peer_count.to_string())],
            );
            crate::p2p::print_sync_status(status);
        }
    }

    // ── 1. Load plan ─────────────────────────────────────────────────────
    let plan_result;
    let fmt;
    {
        let sp = crate::progress::spinner(&format!("Loading plan: {file}"));
        let _span = DebugSpan::begin("spawn", "load_plan", &trace_id).field("plan", file);
        plan_result = plan::load_and_reason_with_options(file, plan::now_options())
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        fmt = plan_result.format;
        debug::log(
            "spawn",
            "Plan loaded and reasoned",
            &trace_id,
            &[("conclusions", &plan_result.conclusions.len().to_string())],
        );
        crate::progress::finish(&sp, &format!("Plan loaded: {file}"));
    }

    // ── 2. Detect agent, supervisor, and evaluator identity ─────────────
    let agent_id = lifecycle::require_agent(agent_name)?;
    let supervisor_id = lifecycle::require_supervisor()?;
    let evaluator_id = lifecycle::require_evaluator()?;
    let provider = resolve_provider(agent_name)?;
    status!("Agent: {} (provider: {})", agent_id, provider.name);
    status!("Supervisor: supervisor:{supervisor_id}");
    status!("Evaluator: evaluator:{evaluator_id}");
    debug::log(
        "spawn",
        "Agent resolved",
        &trace_id,
        &[
            ("agent_id", &agent_id),
            ("supervisor_id", &supervisor_id),
            ("evaluator_id", &evaluator_id),
            ("provider", provider.name),
            ("cli", provider.cli),
        ],
    );

    // ── 3. Select task ───────────────────────────────────────────────────
    let tasks = lifecycle::available_tasks(&plan_result.conclusions, fmt);
    debug::log(
        "spawn",
        "Available tasks enumerated",
        &trace_id,
        &[("count", &tasks.len().to_string())],
    );
    let selected = select_task(&plan_result.conclusions, &tasks, task_override, fmt)?;
    let task = match selected {
        Some(t) => t,
        None => {
            status!("No ready tasks found in plan.");
            debug::log("spawn", "No ready tasks found, exiting", &trace_id, &[]);
            return Ok(());
        }
    };
    status!("Selected task: {task}");
    debug::log("spawn", "Task selected", &trace_id, &[("task", &task)]);

    // ── Event builder (now that we know plan + task + agent) ─────────────
    let agent_short = &agent_id[..8.min(agent_id.len())];
    let eb = EventBuilder::new(file, Some(task.clone()), Some(agent_short.to_string()));

    // ── spawn_start ─────────────────────────────────────────────────────
    let new_ver = find_max_task_version(&plan_result.conclusions, &task, fmt) + 1;
    sink.emit(&eb.spawn_start(true, provider.name, new_ver))?;

    // ── 4. Claim task ────────────────────────────────────────────────────
    // Resolve lease TTL, idle timeout, wall-clock timeout, and max retries:
    // plan metadata > CLI flag > default
    // (task_meta is extracted later, so we peek at it early for these values)
    let (ttl_meta, idle_meta, timeout_meta, max_retries, is_repeatable) = {
        let meta = extract_task_meta(&plan_result.theory, &task);
        (
            meta.lease_ttl,
            meta.idle_timeout,
            meta.timeout,
            meta.max_retries.unwrap_or(lifecycle::DEFAULT_MAX_RETRIES),
            meta.repeatable,
        )
    };

    // ── Retry limit check ─────────────────────────────────────────────
    // For non-repeatable tasks: version number encodes attempt count.
    //   v1 = 1st attempt, v2 = 2nd, etc.  Exhausted when new_ver > max_retries + 1.
    // For repeatable tasks: count only *consecutive* failures since the last
    //   successful completion.  A success resets the counter to 0, giving the
    //   task another max_retries chances before permanent failure.
    //
    // Capture consecutive failure count once (avoid redundant recomputation).
    let consecutive_count = if is_repeatable {
        count_consecutive_failures(&plan_result.conclusions, &task, fmt)
    } else {
        0
    };

    let retries_exhausted = if is_repeatable {
        consecutive_count >= max_retries + 1
    } else {
        new_ver > max_retries + 1
    };

    if retries_exhausted {
        let permanently_failed_spl = generate_permanently_failed_spl(&supervisor_id, &task, fmt);

        if plan::is_p2p_locator(file) {
            lifecycle::append_to_plan(file, &permanently_failed_spl)?;
        } else if plan::is_remote_url(file) {
            append_to_remote(file, &permanently_failed_spl)?;
        } else {
            let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
            lock.append(&permanently_failed_spl)?;
        }

        if is_repeatable {
            status!(
                "Task '{task}' permanently failed: {consecutive_count} consecutive failures \
                 (max_retries: {max_retries})"
            );
        } else {
            status!(
                "Task '{task}' permanently failed: exhausted {max_retries} retries \
                 ({} total attempts)",
                max_retries + 1
            );
        }
        debug::log(
            "spawn",
            "Task permanently failed — retry limit exceeded",
            &trace_id,
            &[("task", &task), ("max_retries", &max_retries.to_string())],
        );
        return Ok(());
    }

    let effective_ttl = lifecycle::resolve_lease_ttl(ttl_meta.as_deref(), ctx.lease_ttl);
    let effective_idle = lifecycle::resolve_idle_timeout(idle_meta.as_deref(), ctx.idle_timeout);
    let effective_timeout =
        lifecycle::resolve_wall_clock_timeout(timeout_meta.as_deref(), ctx.timeout);
    {
        let _span = DebugSpan::begin("spawn", "claim_task", &trace_id)
            .field("task", &task)
            .field("version", &new_ver.to_string());
        let timestamp = lifecycle::iso_timestamp();

        let duration = lifecycle::parse_iso8601_duration(effective_ttl)?;
        let lease_end = lifecycle::compute_lease_end(&timestamp, duration)?;

        // ADR-006.4: scan for prior stale/timeout versions so the retry claim
        // can include preferences that defeat them.
        let (prior_stale, prior_timeout) =
            find_prior_stale_timeout_versions(&plan_result.conclusions, &task, fmt);

        let claim_spl = generate_agent_claim_spl(
            &supervisor_id,
            &task,
            new_ver,
            agent_short,
            fmt,
            &timestamp,
            &lease_end,
            &prior_stale,
            &prior_timeout,
        );

        // Generate failure propagation rules for the claimed task's dependents
        let propagation_spl =
            lifecycle::generate_propagation_rules(&plan_result.theory, &task, new_ver, fmt);

        let combined_spl = if propagation_spl.is_empty() {
            claim_spl
        } else {
            format!("{claim_spl}{propagation_spl}")
        };

        if plan::is_p2p_locator(file) {
            lifecycle::append_to_plan(file, &combined_spl)?;
        } else if plan::is_remote_url(file) {
            append_to_remote(file, &combined_spl)?;
        } else {
            let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
            lock.append(&combined_spl)?;
        }
    }
    status!("Claimed task '{task}' (v{new_ver}) as agent {agent_short}");

    // ── spawn_claimed ───────────────────────────────────────────────────
    let claim_id = format!("claim-v{new_ver}-{task}-by-{agent_short}");
    sink.emit(&eb.spawn_claimed(&claim_id))?;

    // ── 5. Determine project root and plan ID ────────────────────────────
    let project_root = find_project_root()?;
    let plan_id = extract_plan_id(file, &plan_result);
    ensure_initial_commit(&project_root)?;
    let base_ref = detect_base_ref(&project_root);
    let repo_id = detect_repo_identity(&project_root);

    // ── 6. Create worktree ───────────────────────────────────────────────
    let container;
    let provision_files;
    {
        let sp = crate::progress::spinner(&format!(
            "Creating worktree for task '{task}' v{new_ver}..."
        ));
        let _span = DebugSpan::begin("spawn", "create_worktree", &trace_id)
            .field("task", &task)
            .field("version", &new_ver.to_string());
        let preserve_patterns = load_preserve_patterns(&project_root);
        let cfg = config::load().inspect_err(|_| crate::progress::abandon(&sp))?;
        provision_files = cfg.worktree.provision.files.clone();
        let container_config = ContainerConfig {
            plan_id: plan_id.clone(),
            task_id: task.clone(),
            version: new_ver,
            base_ref,
            project_root: project_root.clone(),
            preserve_patterns,
            provision_files: provision_files.clone(),
        };
        container = worktree::create_worktree(&container_config)
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        crate::progress::finish(
            &sp,
            &format!("Worktree created at: {}", container.worktree_path.display()),
        );
    }
    // Register worktree for signal-based cleanup. The guard deregisters on
    // drop (normal return), while the signal handler removes the directory
    // if SIGINT/SIGTERM arrives mid-lifecycle.
    let _signal_guard = crate::signal::WorktreeGuard::new(container.worktree_path.clone());
    debug::log(
        "spawn",
        "Worktree created",
        &trace_id,
        &[
            ("path", &container.worktree_path.to_string_lossy()),
            ("branch", &container.branch_name),
        ],
    );

    // ── worktree_created ────────────────────────────────────────────────
    sink.emit(&eb.worktree_created(&container.worktree_path.to_string_lossy()))?;

    // ── 6b. Emit provision events ───────────────────────────────────────
    emit_provision_events(&provision_files, &container.worktree_path, &eb, sink)?;

    // ── 7. Read task meta ────────────────────────────────────────────────
    let task_meta = extract_task_meta(&plan_result.theory, &task);

    // ── 8. Assemble context ──────────────────────────────────────────────
    let prompt_text;
    let manifest;
    {
        let sp = crate::progress::spinner("Assembling context...");
        let _span = DebugSpan::begin("spawn", "assemble_context", &trace_id).field("task", &task);
        let memory_entries = load_memory_entries(&agent_id, file, &repo_id);
        let effective_budget = token_budget.or(task_meta.token_budget);
        debug::log(
            "spawn",
            "Context config ready",
            &trace_id,
            &[
                ("memory_entries", &memory_entries.len().to_string()),
                (
                    "token_budget",
                    &effective_budget
                        .map(|b| b.to_string())
                        .unwrap_or("default".to_string()),
                ),
            ],
        );

        let constructor_config = ConstructorConfig {
            task_id: task.clone(),
            worktree_path: container.worktree_path.clone(),
            agent_fingerprint: agent_id.clone(),
            token_budget: effective_budget,
            task_meta: task_meta.clone(),
            memory_entries,
            plan_ref: file.to_string(),
        };
        (prompt_text, manifest) = constructor::assemble_prompt(&constructor_config)
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        constructor::write_manifest(&manifest, &container.worktree_path)
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        crate::progress::finish(
            &sp,
            &format!(
                "Context assembled: {} tokens used / {} budget",
                manifest.tokens_used, manifest.token_budget
            ),
        );
    }

    if show_prompt && !ctx.dry_run {
        eprintln!("--- ASSEMBLED PROMPT ---");
        eprintln!("{prompt_text}");
        eprintln!("--- END PROMPT ---");
    }

    // ── context_assembled ───────────────────────────────────────────────
    let layers: Vec<&str> = manifest
        .elements_selected
        .iter()
        .map(|e| match e.priority {
            constructor::ContextLayer::PlanMeta => "plan_meta",
            constructor::ContextLayer::AgentMemory => "agent_memory",
            constructor::ContextLayer::RepoContext => "repo_context",
            constructor::ContextLayer::LiveEvents => "live_events",
        })
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    sink.emit(&eb.context_assembled(manifest.tokens_used as u64, &layers))?;

    // ── Dry-run exit point ──────────────────────────────────────────────
    if ctx.dry_run {
        // --cleanup is incompatible with --dry-run; warn and ignore.
        if cleanup {
            status!("--cleanup ignored: dry-run retains worktree for inspection");
        }

        // Print summary to stderr
        eprintln!("--- DRY RUN ---");
        eprintln!("Task:      {task}");
        eprintln!("Agent:     {agent_id} (provider: {})", provider.name);
        eprintln!("Worktree:  {}", container.worktree_path.display());
        eprintln!(
            "Tokens:    {} / {}",
            manifest.tokens_used, manifest.token_budget
        );
        eprintln!("Layers:    {}", layers.join(", "));
        eprintln!("--- END DRY RUN ---");

        // With --show-prompt, print the assembled context prompt to stdout
        if show_prompt {
            println!("{prompt_text}");
        }

        // Emit dry_run_complete event (if --events)
        sink.emit(&eb.dry_run_complete(
            manifest.tokens_used as u64,
            &container.worktree_path.to_string_lossy(),
        ))?;

        // Defeat the claim so the task returns to ready state.
        // Appends (given unclaimed-{task}) plus chain-cancellation rules
        // matching hence unclaim semantics (see src/commands/unclaim.rs).
        let unclaim_ts = lifecycle::iso_timestamp();
        let unclaim_spl = generate_dry_run_unclaim_spl(
            &supervisor_id,
            &task,
            new_ver,
            agent_short,
            fmt,
            &unclaim_ts,
        );

        if plan::is_p2p_locator(file) {
            lifecycle::append_to_plan(file, &unclaim_spl)?;
        } else if plan::is_remote_url(file) {
            append_to_remote(file, &unclaim_spl)?;
        } else {
            let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
            lock.append(&unclaim_spl)?;
        }
        status!("Defeated claim on '{task}' (dry-run complete)");

        // Worktree is retained for inspection (not cleaned up)
        return Ok(());
    }

    // ── 9. Run lifecycle setup ───────────────────────────────────────────
    // Resolve the plan file to an absolute path for HENCE_PLAN.
    let plan_path_abs = if !crate::plan::is_remote_url(file) {
        std::path::Path::new(file)
            .canonicalize()
            .ok()
            .map(|p| p.to_string_lossy().to_string())
    } else {
        None
    };
    let plan_name = extract_plan_id(file, &plan_result);
    let hence_env = pty::build_hence_env(&HenceEnvVars {
        task_id: task.clone(),
        task_name: task.clone(),
        plan_ref: file.to_string(),
        worktree_path: container.worktree_path.to_string_lossy().to_string(),
        agent_id: agent_id.clone(),
        plan_path: plan_path_abs,
        plan_name: Some(plan_name),
        experiment_metric: task_meta.experiment_metric.clone(),
        metric_direction: task_meta.metric_direction.clone(),
        time_budget: task_meta.time_budget.clone(),
        modifiable_file: task_meta.modifiable_file.clone(),
    });

    let lifecycle_config = lifecycle_scripts::load_config(&container.worktree_path)?;
    if let Some(config) = lifecycle_config.as_ref() {
        status!("Running lifecycle setup...");
        let setup_code =
            lifecycle_scripts::run_setup(config, &container.worktree_path, &hence_env)?;
        if setup_code != 0 {
            eprintln!("Warning: lifecycle setup exited with code {setup_code}");
        }
    }

    // ── 10. Determine prompt delivery and build command args ─────────────
    let delivery = prompt::plan_delivery(provider, &prompt_text);
    let args = prompt::build_command_args(provider, &delivery);

    // ── 11. Spawn agent via PTY ──────────────────────────────────────────
    let command_line = format!("{} {}", provider.cli, args.join(" "));
    status!("Spawning agent: {command_line}");
    debug::log(
        "spawn",
        "Spawning agent via PTY",
        &trace_id,
        &[
            ("command", &command_line),
            ("working_dir", &container.worktree_path.to_string_lossy()),
        ],
    );
    let pty_config = PtyConfig {
        command: provider.cli.to_string(),
        args,
        working_dir: container.worktree_path.clone(),
        env_vars: hence_env.clone(),
        ..PtyConfig::default()
    };

    // ── agent_launched ──────────────────────────────────────────────────
    sink.emit(&eb.agent_launched(0, &command_line))?;

    let supervisor_result;
    {
        let sp = crate::progress::spinner(&format!("Running agent: {command_line}"));
        let _span =
            DebugSpan::begin("spawn", "agent_execution", &trace_id).field("command", &command_line);
        let handle =
            pty::spawn_agent(&pty_config).inspect_err(|_| crate::progress::abandon(&sp))?;

        // Set up passive activity monitoring (REQ-006.4).
        let monitor = activity::ActivityMonitor::new(container.worktree_path.clone());

        // Configure the supervisor loop timers.
        let lease_duration = lifecycle::parse_iso8601_duration(effective_ttl)?;
        let idle_duration = lifecycle::parse_iso8601_duration(effective_idle)?;
        let timeout_duration = lifecycle::parse_iso8601_duration(effective_timeout)?;
        let supervisor_config = SupervisorConfig {
            lease_ttl: Duration::from_secs(lease_duration.num_seconds().max(0) as u64),
            idle_timeout: Duration::from_secs(idle_duration.num_seconds().max(0) as u64),
            wall_clock_timeout: Duration::from_secs(timeout_duration.num_seconds().max(0) as u64),
            ..SupervisorConfig::default()
        };

        // Build the lease renewal callback (REQ-006.3).
        // Captures plan file, supervisor identity, task, version, agent, and format
        // to append renewed lease claims at 50% TTL intervals.
        let renewal_file = file.to_string();
        let renewal_sup_id = supervisor_id.clone();
        let renewal_task = task.clone();
        let renewal_agent = agent_short.to_string();
        let renewal_fmt = fmt;
        let renewal_ver = new_ver;
        let renewal_ttl_str = effective_ttl.to_string();
        let on_lease_renew: supervisor::LeaseRenewFn<'_> = Box::new(move |renewal_index| {
            let ts = lifecycle::iso_timestamp();
            let dur = lifecycle::parse_iso8601_duration(&renewal_ttl_str)?;
            let end = lifecycle::compute_lease_end(&ts, dur)?;
            let spl = supervisor::generate_lease_renewal_spl(
                &renewal_sup_id,
                &renewal_task,
                renewal_ver,
                &renewal_agent,
                renewal_fmt,
                renewal_index,
                &ts,
                &end,
            );

            if plan::is_p2p_locator(&renewal_file) {
                lifecycle::append_to_plan(&renewal_file, &spl)?;
            } else if plan::is_remote_url(&renewal_file) {
                append_to_remote(&renewal_file, &spl)?;
            } else {
                let lock = crate::filelock::PlanFileLock::acquire(Path::new(&renewal_file))?;
                lock.append(&spl)?;
            }
            Ok(())
        });

        // Run the event-driven supervisor loop (REQ-006).
        supervisor_result =
            supervisor::run_supervisor_loop(handle, monitor, &supervisor_config, on_lease_renew)
                .inspect_err(|_| crate::progress::abandon(&sp))?;

        let exit_suffix = match supervisor_result.exit_reason {
            ExitReason::ProcessExited => String::new(),
            ExitReason::IdleTimeout => " (idle timeout)".to_string(),
            ExitReason::WallClockTimeout => " (wall-clock timeout)".to_string(),
        };
        crate::progress::finish(
            &sp,
            &format!(
                "Agent exited with code: {} ({:.1}s){}",
                supervisor_result.pty_result.exit_code,
                supervisor_result.duration.as_secs_f64(),
                exit_suffix,
            ),
        );
    }

    let pty_result = &supervisor_result.pty_result;
    let agent_duration = supervisor_result.duration;
    let idle_secs = supervisor_result.idle_secs;

    debug::log(
        "spawn",
        "Agent exited",
        &trace_id,
        &[
            ("exit_code", &pty_result.exit_code.to_string()),
            (
                "duration_secs",
                &format!("{:.2}", agent_duration.as_secs_f64()),
            ),
            ("idle_secs", &format!("{idle_secs:.1}")),
            (
                "exit_reason",
                &format!("{:?}", supervisor_result.exit_reason),
            ),
            (
                "lease_renewals",
                &supervisor_result.lease_renewals.to_string(),
            ),
        ],
    );

    // ── agent_exited ────────────────────────────────────────────────────
    sink.emit(&eb.agent_exited(Some(pty_result.exit_code), agent_duration.as_secs_f64()))?;

    // ── Append stale/timeout assertion if agent was killed by supervisor ─
    match supervisor_result.exit_reason {
        ExitReason::IdleTimeout => {
            let ts = lifecycle::iso_timestamp();
            let stale_spl =
                generate_stale_spl(&supervisor_id, &task, new_ver, agent_short, fmt, &ts);
            if plan::is_p2p_locator(file) {
                lifecycle::append_to_plan(file, &stale_spl)?;
            } else if plan::is_remote_url(file) {
                append_to_remote(file, &stale_spl)?;
            } else {
                let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
                lock.append(&stale_spl)?;
            }
            status!("Appended stale assertion for '{task}' (idle timeout)");
        }
        ExitReason::WallClockTimeout => {
            let ts = lifecycle::iso_timestamp();
            let timeout_spl =
                generate_timeout_spl(&supervisor_id, &task, new_ver, agent_short, fmt, &ts);
            if plan::is_p2p_locator(file) {
                lifecycle::append_to_plan(file, &timeout_spl)?;
            } else if plan::is_remote_url(file) {
                append_to_remote(file, &timeout_spl)?;
            } else {
                let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
                lock.append(&timeout_spl)?;
            }
            status!("Appended timeout assertion for '{task}' (wall-clock timeout)");
        }
        ExitReason::ProcessExited => {} // Normal exit — no assertion needed
    }

    // ── 12. Run lifecycle teardown ───────────────────────────────────────
    if let Some(config) = lifecycle_config.as_ref() {
        let _ = lifecycle_scripts::run_teardown(config, &container.worktree_path, &hence_env);
    }

    // ── 13. Evaluate results ─────────────────────────────────────────────
    let evaluate_threshold = task_meta.evaluate_threshold.unwrap_or(0.7);
    let eval_result;
    {
        let sp = crate::progress::spinner("Evaluating results...");
        let _span = DebugSpan::begin("spawn", "evaluate", &trace_id).field("task", &task);
        let evaluate_checks =
            build_evaluate_checks(&task_meta, trust_plan_checks, &lifecycle_config);
        debug::log(
            "spawn",
            "Running evaluation",
            &trace_id,
            &[
                ("checks_count", &evaluate_checks.len().to_string()),
                ("threshold", &format!("{evaluate_threshold:.2}")),
            ],
        );

        let eval_config = EvaluatorConfig {
            worktree_path: container.worktree_path.clone(),
            branch_name: container.branch_name.clone(),
            integration_branch: container.integration_branch.clone(),
            exit_code: pty_result.exit_code,
            task_id: task.clone(),
            evaluate_checks,
            evaluate_threshold,
            env: hence_env.clone(),
        };
        eval_result =
            evaluator::evaluate(&eval_config).inspect_err(|_| crate::progress::abandon(&sp))?;
        evaluator::write_eval_result(&eval_result, &container.worktree_path)
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        crate::progress::finish(
            &sp,
            &format!(
                "Evaluation: status={}, confidence={:.2}",
                eval_result.recommended_status, eval_result.confidence
            ),
        );
    }
    debug::log(
        "spawn",
        "Evaluation complete",
        &trace_id,
        &[
            ("status", &eval_result.recommended_status),
            ("confidence", &format!("{:.2}", eval_result.confidence)),
            ("passed", &eval_result.checks_passed.to_string()),
            ("failed", &eval_result.checks_failed.to_string()),
        ],
    );

    // ── evaluation_complete ─────────────────────────────────────────────
    sink.emit(&eb.evaluation_complete(
        eval_result.confidence,
        eval_result.checks_passed,
        eval_result.checks_failed,
    ))?;

    // ── 14. Write learnings to memory ────────────────────────────────────
    if let Err(e) = write_learnings_to_memory(&agent_id, &task, file, &repo_id, &eval_result) {
        eprintln!("Warning: failed to write learnings to memory: {e}");
    }

    // ── 15. Auto-commit any uncommitted work in the worktree ────────────
    auto_commit_worktree(&container.worktree_path, &task)?;

    // ── 16. Merge and report (unless --no-merge or auto-merge "false") ──
    if !no_merge && task_meta.auto_merge {
        let _span = DebugSpan::begin("spawn", "merge", &trace_id)
            .field("task", &task)
            .field("branch", &container.branch_name);

        // Acquire merge lock
        let _merge_lock = merge::acquire_merge_lock(&project_root)?;

        let merge_config = MergeConfig {
            project_root: project_root.clone(),
            task_id: task.clone(),
            branch_name: container.branch_name.clone(),
            integration_branch: container.integration_branch.clone(),
            eval_result: eval_result.clone(),
            threshold: evaluate_threshold,
        };

        let sp = crate::progress::spinner("Merging task branch...");
        let merge_result = merge::merge_task_branch(&merge_config)
            .inspect_err(|_| crate::progress::abandon(&sp))?;
        crate::progress::finish(
            &sp,
            &format!(
                "Merge: {:?} - {}",
                merge_result.status, merge_result.message
            ),
        );
        debug::log(
            "spawn",
            "Merge completed",
            &trace_id,
            &[("status", &format!("{:?}", merge_result.status))],
        );

        // ── merge_complete ──────────────────────────────────────────────
        if merge_result.status == MergeStatus::Merged {
            sink.emit(&eb.merge_complete(&container.branch_name, &container.integration_branch))?;
        }

        // Append evaluator result claim to plan log (REQ-006: evaluator claims)
        // The evaluator — not the supervisor or agent — decides task completion.
        let status_spl = generate_evaluator_claim_spl(
            &evaluator_id,
            &task,
            new_ver,
            agent_short,
            fmt,
            &eval_result.recommended_status,
            eval_result.confidence,
        );

        if plan::is_p2p_locator(file) {
            if let Err(e) = lifecycle::append_to_plan(file, &status_spl) {
                eprintln!("Warning: failed to append status to P2P plan: {e}");
            }
        } else if plan::is_remote_url(file) {
            if let Err(e) = append_to_remote(file, &status_spl) {
                eprintln!("Warning: failed to append status to remote plan: {e}");
            }
        } else {
            let lock = crate::filelock::PlanFileLock::acquire(Path::new(file))?;
            lock.append(&status_spl)?;
        }

        // Report results and clean up on successful merge
        match merge_result.status {
            MergeStatus::Merged | MergeStatus::AlreadyMerged => {
                if merge_result.status == MergeStatus::Merged {
                    status!(
                        "Task '{task}' completed and merged into '{}'",
                        container.integration_branch
                    );
                } else {
                    status!("Task '{task}' branch was already merged");
                }

                // Clean up worktree and branch after successful merge
                status!("Cleaning up worktree and branch...");
                worktree::cleanup_worktree(&container.worktree_path)?;
                if let Err(e) = worktree::delete_branch(&project_root, &container.branch_name) {
                    eprintln!(
                        "Warning: failed to delete branch '{}': {e}",
                        container.branch_name
                    );
                }
                status!("Worktree and branch cleaned up.");
            }
            MergeStatus::Skipped => {
                status!(
                    "Task '{task}' result: {} (merge skipped)",
                    eval_result.recommended_status
                );
            }
            MergeStatus::Conflict => {
                status!(
                    "Task '{task}' completed but merge has conflicts (manual resolution needed)"
                );
            }
        }
    } else if !task_meta.auto_merge {
        status!(
            "auto-merge disabled for task '{task}': branch '{}' preserved for inspection",
            container.branch_name
        );
    } else {
        status!("--no-merge: skipping merge and result reporting");
    }

    // ── 17. Post-sync P2P plan ──────────────────────────────────────────
    {
        let _span = DebugSpan::begin("spawn", "post_sync", &trace_id);
        let post_status = crate::p2p::maybe_post_sync(file)?;
        if let Some(ref status) = post_status {
            debug::log(
                "spawn",
                "P2P post-sync completed",
                &trace_id,
                &[("peers", &status.peer_count.to_string())],
            );
            crate::p2p::print_sync_status(status);
        }
    }

    // ── 18. Optional cleanup (non-merge cases) ──────────────────────────
    if cleanup {
        // Only clean up if the worktree still exists (it may have been
        // removed already by the post-merge cleanup above).
        if container.worktree_path.exists() {
            status!("Cleaning up worktree...");
            worktree::cleanup_worktree(&container.worktree_path)?;
            status!("Worktree cleaned up.");
        }
    }

    // ── spawn_complete / spawn exit ─────────────────────────────────────
    let outcome = &eval_result.recommended_status;
    sink.emit(&eb.spawn_complete(outcome))?;

    // Output JSON result to stdout if --json
    if ctx.json {
        let json_result = serde_json::json!({
            "task": task,
            "status": eval_result.recommended_status,
            "confidence": eval_result.confidence,
            "exit_code": pty_result.exit_code,
            "duration_secs": agent_duration.as_secs_f64(),
            "checks_passed": eval_result.checks_passed,
            "checks_failed": eval_result.checks_failed,
            "branch": container.branch_name,
            "worktree": container.worktree_path.to_string_lossy(),
        });
        println!("{}", serde_json::to_string_pretty(&json_result)?);
    }

    // Exit code based on agent result
    if pty_result.exit_code != 0 {
        return Err(CliError {
            message: format!("Agent exited with code {}", pty_result.exit_code),
            code: 1,
        });
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Provider resolution
// ---------------------------------------------------------------------------

/// Resolve the provider definition from an explicit name or by auto-detection.
/// Checks custom providers from config first, then built-in registry.
fn resolve_provider(agent_name: Option<&str>) -> Result<&'static ProviderDefinition, CliError> {
    use crate::providers::custom;

    // Ensure custom providers are initialized
    custom::init_custom_providers();

    if let Some(name) = agent_name {
        custom::get_provider(name).ok_or_else(|| {
            let available: Vec<&str> = custom::all_providers().iter().map(|p| p.id).collect();
            CliError::validation(format!(
                "Unknown provider: '{name}'. Available: {}",
                available.join(", ")
            ))
        })
    } else {
        // Auto-detect: try each provider in priority order (custom first, then built-in)
        for provider in custom::all_providers() {
            let result = crate::providers::detect::detect_provider(provider);
            if result.installed {
                status!(
                    "Auto-detected provider: {} ({})",
                    provider.name,
                    provider.cli
                );
                return Ok(provider);
            }
        }
        Err(CliError::validation(
            "No agent provider detected. Install one (e.g. 'claude') or use --agent <provider>.",
        ))
    }
}

// ---------------------------------------------------------------------------
// Task selection
// ---------------------------------------------------------------------------

/// Select a task to execute. If `task_override` is provided, use it directly.
/// Otherwise, find the first ready and unclaimed task.
fn select_task(
    conclusions: &[Conclusion],
    tasks: &[String],
    task_override: Option<&str>,
    fmt: Format,
) -> Result<Option<String>, CliError> {
    if let Some(override_task) = task_override {
        let stripped = lifecycle::strip_task_prefix(override_task, fmt);
        if !lifecycle::task_exists(conclusions, &stripped, fmt) {
            return Err(CliError::new(format!(
                "Specified task '{stripped}' not found in plan"
            )));
        }
        return Ok(Some(stripped));
    }

    // Find the first ready and unclaimed task (excluding upstream-blocked)
    for t in tasks {
        let ready_lit = lifecycle::format_literal("ready", t, fmt);
        let claimed_lit = lifecycle::format_literal("claimed", t, fmt);
        let completed_lit = lifecycle::format_literal("completed", t, fmt);
        let upstream_blocked_lit = format!(
            "upstream{}blocked{}{t}",
            lifecycle::sep(fmt),
            lifecycle::sep(fmt)
        );

        if lifecycle::is_concluded(conclusions, &ready_lit)
            && !lifecycle::is_concluded(conclusions, &claimed_lit)
            && !lifecycle::is_concluded(conclusions, &completed_lit)
            && !lifecycle::is_concluded(conclusions, &upstream_blocked_lit)
        {
            return Ok(Some(t.clone()));
        }
    }

    Ok(None)
}

// ---------------------------------------------------------------------------
// Versioned claim helpers
// ---------------------------------------------------------------------------

/// Find the maximum version number across ALL agents for a task.
/// Scans for patterns like claim-vN-{task}-by-* and unclaim-vN-{task}-by-*
/// as well as the existing task-global claim/unclaim patterns.
pub fn find_max_task_version(conclusions: &[Conclusion], task: &str, fmt: Format) -> u32 {
    let s = lifecycle::sep(fmt);

    // Agent-scoped patterns: claim-vN-{task}-by-*
    let claim_re = Regex::new(&format!(
        r"^claim{}v(\d+){}{}{}by{}",
        s,
        s,
        regex::escape(task),
        s,
        s
    ))
    .unwrap();
    let unclaim_re = Regex::new(&format!(
        r"^unclaim{}v(\d+){}{}{}by{}",
        s,
        s,
        regex::escape(task),
        s,
        s
    ))
    .unwrap();

    let mut max_ver: u32 = 0;
    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();
        if let Some(caps) = claim_re.captures(name)
            && let Ok(v) = caps[1].parse::<u32>()
        {
            max_ver = max_ver.max(v);
        }
        if let Some(caps) = unclaim_re.captures(name)
            && let Ok(v) = caps[1].parse::<u32>()
        {
            max_ver = max_ver.max(v);
        }
    }

    // Also check task-global claims from existing lifecycle
    let ver_info = lifecycle::find_versions(conclusions, "claim", "unclaim", task, fmt);
    max_ver.max(ver_info.max_ver)
}

/// Find prior stale and timeout version numbers for a task by scanning conclusions.
///
/// Returns `(stale_versions, timeout_versions)` — the version numbers of all
/// `stale-v{N}-{task}` and `timeout-v{N}-{task}` facts that have been concluded.
/// These are needed when generating retry claims so the new chain rule can
/// include preferences that defeat prior stale/timeout assertions (ADR-006.4).
pub fn find_prior_stale_timeout_versions(
    conclusions: &[Conclusion],
    task: &str,
    fmt: Format,
) -> (Vec<u32>, Vec<u32>) {
    let s = lifecycle::sep(fmt);

    let stale_re = Regex::new(&format!(r"^stale{}v(\d+){}{}$", s, s, regex::escape(task))).unwrap();
    let timeout_re = Regex::new(&format!(
        r"^timeout{}v(\d+){}{}$",
        s,
        s,
        regex::escape(task)
    ))
    .unwrap();

    let mut stale_set = std::collections::BTreeSet::new();
    let mut timeout_set = std::collections::BTreeSet::new();

    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();
        if let Some(caps) = stale_re.captures(name)
            && let Ok(v) = caps[1].parse::<u32>()
        {
            stale_set.insert(v);
        }
        if let Some(caps) = timeout_re.captures(name)
            && let Ok(v) = caps[1].parse::<u32>()
        {
            timeout_set.insert(v);
        }
    }

    (
        stale_set.into_iter().collect(),
        timeout_set.into_iter().collect(),
    )
}

/// Count consecutive failures for a repeatable task since its last successful completion.
///
/// Scans conclusions for versioned outcome facts:
/// - Success: `completed-v{N}-{task}` (emitted by evaluator on successful completion)
/// - Failure: `failed-v{N}-{task}`, `stale-v{N}-{task}`, `timeout-v{N}-{task}`
///
/// Returns the number of failure versions with version number greater than the
/// highest success version. If no successes exist, all failures are counted.
///
/// This enables repeatable tasks to respect `max_retries` for consecutive failures
/// while resetting the counter after each successful completion.
pub fn count_consecutive_failures(conclusions: &[Conclusion], task: &str, fmt: Format) -> u32 {
    let s = lifecycle::sep(fmt);
    let escaped = regex::escape(task);

    let completed_re =
        Regex::new(&format!(r"^completed{}v(\d+){}{}$", s, s, escaped)).unwrap();
    let failed_re =
        Regex::new(&format!(r"^failed{}v(\d+){}{}$", s, s, escaped)).unwrap();
    let stale_re =
        Regex::new(&format!(r"^stale{}v(\d+){}{}$", s, s, escaped)).unwrap();
    let timeout_re =
        Regex::new(&format!(r"^timeout{}v(\d+){}{}$", s, s, escaped)).unwrap();

    let mut max_success_ver: u32 = 0;
    let mut failure_vers = std::collections::BTreeSet::new();

    for c in conclusions {
        if !c.is_positive() || c.literal.negation {
            continue;
        }
        let name = c.literal.name();

        if let Some(caps) = completed_re.captures(name)
            && let Ok(v) = caps[1].parse::<u32>()
        {
            max_success_ver = max_success_ver.max(v);
        }
        for re in [&failed_re, &stale_re, &timeout_re] {
            if let Some(caps) = re.captures(name)
                && let Ok(v) = caps[1].parse::<u32>()
            {
                failure_vers.insert(v);
            }
        }
    }

    // Count failures that occurred after the last success
    failure_vers
        .iter()
        .filter(|&&v| v > max_success_ver)
        .count() as u32
}

/// Generate the supervisor-scoped claim SPL with chain cancellation (REQ-006.1).
///
/// Lifecycle claims (lease, renewal, stale, delegation) are attributed to the
/// supervisor identity using `(claims supervisor:{supervisor_id} ...)` to
/// distinguish them from agent claims (worktree commits).
///
/// When retrying a task after stale/timeout, the new claim's chain rule must
/// include preferences defeating all prior stale and timeout rules (ADR-006.4).
/// Without these preferences, the reasoner sees conflicting conclusions for
/// `claimed-{task}` and concludes neither — leaving the task permanently
/// ambiguous.
#[allow(clippy::too_many_arguments)]
pub fn generate_agent_claim_spl(
    supervisor_id: &str,
    task: &str,
    new_ver: u32,
    agent_short: &str,
    fmt: Format,
    timestamp: &str,
    lease_end: &str,
    prior_stale_vers: &[u32],
    prior_timeout_vers: &[u32],
) -> String {
    let s = lifecycle::sep(fmt);
    let n = new_ver;

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    // Delegation fact: links supervisor identity, agent identity, task, and version (REQ-006.2)
    lines.push(format!(
        "  (given delegated{s}v{n}{s}{task}{s}to{s}agent:{agent_short})"
    ));
    // Lease fact with temporal bounds (REQ-006.3): start = claim timestamp, end = start + TTL
    lines.push(format!(
        "  (given (during (leased{s}v{n}{s}{task}) (moment \"{timestamp}\") (moment \"{lease_end}\")))"
    ));
    // Trigger fact
    lines.push(format!(
        "  (given claim{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));
    // State rule: trigger -> state-claimed
    lines.push(format!(
        "  (normally r{s}cl{s}state{s}v{n}{s}{task}{s}by{s}{agent_short} claim{s}v{n}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));
    // Chain rule: state-claimed -> claimed-task
    lines.push(format!(
        "  (normally r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short} state{s}claimed{s}v{n}{s}{task}{s}by{s}{agent_short} claimed{s}{task})"
    ));

    // ADR-006.4: Retry preferences — chain rule defeats prior stale/timeout rules
    for &sv in prior_stale_vers {
        lines.push(format!(
            "  (prefer r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short} r{s}stale{s}v{sv}{s}{task})"
        ));
    }
    for &tv in prior_timeout_vers {
        lines.push(format!(
            "  (prefer r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short} r{s}timeout{s}v{tv}{s}{task})"
        ));
    }

    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

/// Generate SPL to defeat a supervisor-scoped claim after a dry-run (REQ-006.1).
///
/// Appends `(given unclaimed-{task})` plus chain-cancellation rules that defeat
/// the claim's state and chain rules via specificity preferences, matching
/// `hence unclaim` semantics (see `lifecycle::generate_counter_spl`).
fn generate_dry_run_unclaim_spl(
    supervisor_id: &str,
    task: &str,
    claim_ver: u32,
    agent_short: &str,
    fmt: Format,
    timestamp: &str,
) -> String {
    let s = lifecycle::sep(fmt);
    let n = claim_ver;

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    // Trigger fact — matches task description's `(given unclaimed-{task})`
    lines.push(format!("  (given unclaimed{s}{task})"));
    // Cancel the claim's intermediate state
    lines.push(format!(
        "  (normally r{s}ucl{s}defeat{s}v{n}{s}{task}{s}by{s}{agent_short} unclaimed{s}{task} (not state{s}claimed{s}v{n}{s}{task}{s}by{s}{agent_short}))"
    ));
    lines.push(format!(
        "  (prefer r{s}ucl{s}defeat{s}v{n}{s}{task}{s}by{s}{agent_short} r{s}cl{s}state{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));
    // Negate the main `claimed-{task}` conclusion
    lines.push(format!(
        "  (normally r{s}ucl{s}unchain{s}v{n}{s}{task}{s}by{s}{agent_short} unclaimed{s}{task} (not claimed{s}{task}))"
    ));
    lines.push(format!(
        "  (prefer r{s}ucl{s}unchain{s}v{n}{s}{task}{s}by{s}{agent_short} r{s}cl{s}chain{s}v{n}{s}{task}{s}by{s}{agent_short})"
    ));
    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

/// Generate SPL to record task completion or failure status (REQ-006.1).
///
/// Completion claims are supervisor lifecycle operations — the supervisor
/// observes the agent's result and records it in the plan.
///
/// Retained for backwards compatibility and test coverage. Production code
/// now uses [`generate_evaluator_claim_spl`] for result claims.
#[cfg(test)]
fn generate_completion_spl(
    supervisor_id: &str,
    task: &str,
    ver: u32,
    agent_short: &str,
    fmt: Format,
    status: &str,
) -> String {
    let s = lifecycle::sep(fmt);
    let timestamp = lifecycle::iso_timestamp();

    let status_literal = match status {
        "completed" => format!("completed{s}{task}"),
        "failed" => format!("failed{s}{task}"),
        _ => format!("needs{s}review{s}{task}"),
    };

    let versioned_status = match status {
        "completed" => format!("completed{s}v{ver}{s}{task}"),
        "failed" => format!("failed{s}v{ver}{s}{task}"),
        _ => format!("needs{s}review{s}v{ver}{s}{task}"),
    };

    format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\"\n  (given {status_literal})\n  (given {versioned_status})\n  (given spawn{s}result{s}v{ver}{s}{task}{s}by{s}{agent_short})\n)\n"
    )
}

/// Generate SPL to record evaluator assessment result (REQ-006: evaluator claims).
///
/// The evaluator — distinct from both supervisor and agent — assesses agent output
/// and signs the result claim with its own Ed25519 key. The agent cannot claim its
/// own work is complete; only the evaluator decides.
///
/// The claim records:
/// - Assessment result (recommended status: completed, failed, needs-review)
/// - Confidence score (0.0–1.0)
/// - Status conclusion fact (e.g., `completed-{task}`)
pub fn generate_evaluator_claim_spl(
    evaluator_id: &str,
    task: &str,
    ver: u32,
    agent_short: &str,
    fmt: Format,
    status: &str,
    confidence: f64,
) -> String {
    let s = lifecycle::sep(fmt);
    let timestamp = lifecycle::iso_timestamp();

    let status_literal = match status {
        "completed" => format!("completed{s}{task}"),
        "failed" => format!("failed{s}{task}"),
        _ => format!("needs{s}review{s}{task}"),
    };

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims evaluator:{evaluator_id}\n  :at \"{timestamp}\""
    ));
    // Status conclusion fact (unversioned — drives downstream dependencies)
    lines.push(format!("  (given {status_literal})"));
    // Versioned status fact — enables consecutive failure tracking for repeatable tasks.
    // E.g. completed-v1-{task} or failed-v2-{task}
    let versioned_status = match status {
        "completed" => format!("completed{s}v{ver}{s}{task}"),
        "failed" => format!("failed{s}v{ver}{s}{task}"),
        _ => format!("needs{s}review{s}v{ver}{s}{task}"),
    };
    lines.push(format!("  (given {versioned_status})"));
    // Versioned evaluation result record linking evaluator, agent, task
    lines.push(format!(
        "  (given eval{s}result{s}v{ver}{s}{task}{s}by{s}{agent_short})"
    ));
    // Confidence score as a meta-annotated fact
    lines.push(format!(
        "  (given eval{s}confidence{s}v{ver}{s}{task}{s}{confidence:.2})"
    ));
    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

/// Generate SPL for a stale assertion that defeats the active claim.
///
/// A stale assertion is append-only — it does not modify or delete the original
/// claim. Instead, it introduces a defeasible rule that negates `claimed-{task}`
/// and is preferred over the claim's chain rule, defeating the claim through
/// reasoning.
///
/// Pattern:
/// ```spl
/// (given stale-v{N}-{task})
/// (normally r-stale-v{N}-{task} stale-v{N}-{task} (not claimed-{task}))
/// (prefer r-stale-v{N}-{task} r-cl-chain-v{N}-{task}-by-{agent_short})
/// ```
pub fn generate_stale_spl(
    supervisor_id: &str,
    task: &str,
    ver: u32,
    agent_short: &str,
    fmt: Format,
    timestamp: &str,
) -> String {
    let s = lifecycle::sep(fmt);

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    // Trigger fact
    lines.push(format!("  (given stale{s}v{ver}{s}{task})"));
    // Defeat rule: stale → (not claimed-task)
    lines.push(format!(
        "  (normally r{s}stale{s}v{ver}{s}{task} stale{s}v{ver}{s}{task} (not claimed{s}{task}))"
    ));
    // Preference: stale rule beats claim's chain rule
    lines.push(format!(
        "  (prefer r{s}stale{s}v{ver}{s}{task} r{s}cl{s}chain{s}v{ver}{s}{task}{s}by{s}{agent_short})"
    ));
    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

/// Generate SPL for a timeout assertion that defeats the active claim.
///
/// Follows the same append-only defeasible pattern as stale assertions,
/// but uses `timeout-v{N}-{task}` as the trigger fact. Used when the
/// agent exceeds its wall-clock timeout.
///
/// Pattern:
/// ```spl
/// (given timeout-v{N}-{task})
/// (normally r-timeout-v{N}-{task} timeout-v{N}-{task} (not claimed-{task}))
/// (prefer r-timeout-v{N}-{task} r-cl-chain-v{N}-{task}-by-{agent_short})
/// ```
pub fn generate_timeout_spl(
    supervisor_id: &str,
    task: &str,
    ver: u32,
    agent_short: &str,
    fmt: Format,
    timestamp: &str,
) -> String {
    let s = lifecycle::sep(fmt);

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    // Trigger fact
    lines.push(format!("  (given timeout{s}v{ver}{s}{task})"));
    // Defeat rule: timeout → (not claimed-task)
    lines.push(format!(
        "  (normally r{s}timeout{s}v{ver}{s}{task} timeout{s}v{ver}{s}{task} (not claimed{s}{task}))"
    ));
    // Preference: timeout rule beats claim's chain rule
    lines.push(format!(
        "  (prefer r{s}timeout{s}v{ver}{s}{task} r{s}cl{s}chain{s}v{ver}{s}{task}{s}by{s}{agent_short})"
    ));
    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

/// Generate SPL to mark a task as permanently failed after exhausting retries.
///
/// When a task has exceeded its maximum retry count (default: 2 retries = 3
/// total attempts), the supervisor emits a `permanently-failed-{task}` fact
/// instead of creating a new claim. This triggers failure propagation to all
/// downstream dependents via the rules generated by
/// [`lifecycle::generate_propagation_rules`].
///
/// Pattern:
/// ```spl
/// (given permanently-failed-{task})
/// ```
pub fn generate_permanently_failed_spl(supervisor_id: &str, task: &str, fmt: Format) -> String {
    let s = lifecycle::sep(fmt);
    let timestamp = lifecycle::iso_timestamp();

    let mut lines = Vec::new();
    lines.push(format!(
        "\n(claims supervisor:{supervisor_id}\n  :at \"{timestamp}\""
    ));
    lines.push(format!("  (given permanently{s}failed{s}{task})"));
    lines.push(")".to_string());

    lines.join("\n") + "\n"
}

// ---------------------------------------------------------------------------
// Task meta extraction
// ---------------------------------------------------------------------------

/// Extract task metadata from the theory's `(meta task-{id} ...)` block.
fn extract_task_meta(theory: &Theory, task_id: &str) -> TaskMeta {
    let label = format!("task-{task_id}");
    let mut meta = TaskMeta::default();

    if let Some(meta_block) = theory.get_meta(&label) {
        if let Some(MetaValue::String(desc)) = meta_block.properties.get("description") {
            meta.description = Some(desc.clone());
        }
        if let Some(MetaValue::List(files)) = meta_block.properties.get("context-files") {
            meta.context_files = files.clone();
        }
        if let Some(MetaValue::String(budget)) = meta_block.properties.get("token-budget") {
            meta.token_budget = budget.parse().ok();
        }
        if let Some(MetaValue::String(prov)) = meta_block.properties.get("provider") {
            meta.provider = Some(prov.clone());
        }
        if let Some(MetaValue::String(dep)) = meta_block.properties.get("depends-context") {
            meta.depends_context = Some(dep.clone());
        }
        if let Some(MetaValue::String(note)) = meta_block.properties.get("note") {
            meta.note = Some(note.clone());
        }
        if let Some(MetaValue::List(checks)) = meta_block.properties.get("evaluate-checks") {
            meta.evaluate_checks = checks.clone();
        }
        if let Some(MetaValue::String(thresh)) = meta_block.properties.get("evaluate-threshold") {
            meta.evaluate_threshold = thresh.parse().ok();
        }
        if let Some(MetaValue::String(ttl)) = meta_block.properties.get("lease-ttl") {
            meta.lease_ttl = Some(ttl.clone());
        }
        if let Some(MetaValue::String(idle)) = meta_block.properties.get("idle-timeout") {
            meta.idle_timeout = Some(idle.clone());
        }
        if let Some(MetaValue::String(timeout)) = meta_block.properties.get("timeout") {
            meta.timeout = Some(timeout.clone());
        }
        if let Some(MetaValue::String(retries)) = meta_block.properties.get("max-retries") {
            meta.max_retries = retries.parse().ok();
        }
        if let Some(MetaValue::String(rep)) = meta_block.properties.get("repeatable") {
            meta.repeatable = rep.eq_ignore_ascii_case("true");
        }
        if let Some(MetaValue::String(am)) = meta_block.properties.get("auto-merge") {
            if am.eq_ignore_ascii_case("true") {
                meta.auto_merge = true;
            } else if am.eq_ignore_ascii_case("false") {
                meta.auto_merge = false;
            } else {
                eprintln!(
                    "Warning: unrecognized auto-merge value '{am}' for task '{task_id}', \
                     defaulting to true (expected \"true\" or \"false\")"
                );
                meta.auto_merge = true;
            }
        }
        if let Some(MetaValue::String(em)) = meta_block.properties.get("experiment-metric") {
            meta.experiment_metric = Some(em.clone());
        }
        if let Some(MetaValue::String(md)) = meta_block.properties.get("metric-direction") {
            meta.metric_direction = Some(md.clone());
        }
        if let Some(MetaValue::String(tb)) = meta_block.properties.get("time-budget") {
            meta.time_budget = Some(tb.clone());
        }
        if let Some(MetaValue::String(mf)) = meta_block.properties.get("modifiable-file") {
            meta.modifiable_file = Some(mf.clone());
        }
    }
    meta
}

// ---------------------------------------------------------------------------
// Config-file provisioning
// ---------------------------------------------------------------------------

/// Emit provision events for files that were materialized by `worktree::provision_files`.
fn emit_provision_events(
    files: &[config::ProvisionFile],
    _worktree_path: &Path,
    eb: &EventBuilder,
    sink: &mut EventSink,
) -> Result<(), CliError> {
    for entry in files {
        let from = Path::new(&entry.from);
        let mode_str = match entry.mode {
            ProvisionMode::Symlink => "symlink",
            ProvisionMode::Copy => "copy",
        };

        let skipped = !from.exists() && !entry.required;
        sink.emit(&eb.provision_file(&entry.from, &entry.to, mode_str, skipped))?;

        if skipped {
            status!("Provision: skipped {} (source not found)", entry.from);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

/// Ensure the repository has at least one commit so branches can be created.
///
/// A freshly `git init`-ed repo has no commits, which means no branch can be
/// resolved and worktree creation fails. This creates an empty initial commit
/// if HEAD is unborn.
fn ensure_initial_commit(project_root: &Path) -> Result<(), CliError> {
    let repo = git2::Repository::open(project_root)
        .map_err(|e| CliError::new(format!("Failed to open repository: {e}")))?;

    // Check if HEAD resolves to a commit. After `git init` with no commits,
    // repo.head() returns Err (unborn branch) even if files exist in the workdir.
    if repo.head().is_ok() {
        return Ok(());
    }

    status!("Empty repository detected — creating initial commit...");

    let sig = repo
        .signature()
        .or_else(|_| git2::Signature::now("hence", "hence@localhost"))
        .map_err(|e| CliError::new(format!("Failed to create signature: {e}")))?;

    // Build an empty tree.
    let tree_id = repo
        .index()
        .and_then(|mut idx| {
            idx.write()?;
            idx.write_tree()
        })
        .map_err(|e| CliError::new(format!("Failed to write tree: {e}")))?;
    let tree = repo
        .find_tree(tree_id)
        .map_err(|e| CliError::new(format!("Failed to find tree: {e}")))?;

    repo.commit(Some("HEAD"), &sig, &sig, "initial commit", &tree, &[])
        .map_err(|e| CliError::new(format!("Failed to create initial commit: {e}")))?;

    Ok(())
}

/// Find the git repository root by walking up from the current directory.
fn find_project_root() -> Result<PathBuf, CliError> {
    let cwd = std::env::current_dir()
        .map_err(|e| CliError::new(format!("Failed to get current directory: {e}")))?;

    let repo = git2::Repository::discover(&cwd)
        .map_err(|e| CliError::new(format!("Not inside a git repository: {e}")))?;

    repo.workdir()
        .map(|p| p.to_path_buf())
        .ok_or_else(|| CliError::new("Git repository has no working directory (bare repo)"))
}

/// Detect the base ref (usually "main" or "master").
fn detect_base_ref(project_root: &Path) -> String {
    let repo = match git2::Repository::open(project_root) {
        Ok(r) => r,
        Err(_) => return "main".to_string(),
    };

    // Try common branch names
    for name in &["main", "master"] {
        if repo.find_branch(name, git2::BranchType::Local).is_ok() {
            return name.to_string();
        }
    }

    // Fall back to HEAD
    if let Ok(head) = repo.head()
        && let Some(name) = head.shorthand()
    {
        return name.to_string();
    }

    "main".to_string()
}

/// Extract a plan ID from the file path or plan metadata.
fn extract_plan_id(file: &str, plan_result: &PlanResult) -> String {
    // Try to get plan ID from metadata
    if let Some(meta) = plan_result.theory.get_meta("plan") {
        if let Some(MetaValue::String(id)) = meta.properties.get("id") {
            return id.clone();
        }
        if let Some(MetaValue::String(title)) = meta.properties.get("title") {
            // Sanitize title for use as branch name
            return sanitize_branch_name(title);
        }
    }

    // Fall back to filename (without extension)
    let path = Path::new(file);
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "plan".to_string())
}

/// Sanitize a string for use as a git branch name component.
fn sanitize_branch_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect::<String>()
        .to_lowercase()
}

/// Load preserve patterns from lifecycle config or return defaults.
fn load_preserve_patterns(project_root: &Path) -> Vec<String> {
    if let Ok(Some(config)) = lifecycle_scripts::load_config(project_root)
        && !config.preserve_files.is_empty()
    {
        return config.preserve_files;
    }
    lifecycle_scripts::default_preserve_patterns()
}

/// Detect a stable repo identity from the git remote URL or directory name.
fn detect_repo_identity(project_root: &Path) -> String {
    if let Ok(repo) = git2::Repository::open(project_root)
        && let Ok(remote) = repo.find_remote("origin")
        && let Some(url) = remote.url()
    {
        return url.to_string();
    }
    // Fall back to the directory name.
    project_root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Load memory entries for the agent from the memory store, scoped by repo.
///
/// Makes two queries and merges:
///   1. Fact + Procedural: filter by agent + source_repo (no source_plan) — limit 10 each
///   2. Episodic: filter by agent + source_repo + source_plan — limit 10
///
/// Merged, sorted by confidence, truncated to 20.
fn load_memory_entries(agent_id: &str, plan_ref: &str, repo_id: &str) -> Vec<MemoryContext> {
    use crate::afs::memory::{MemoryFilter, MemoryOrder, MemoryStore, MemoryType};

    let store = match MemoryStore::open() {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    let mut all_entries = Vec::new();

    // Query 1a: Facts scoped to repo (no plan filter).
    if let Ok(entries) = store.query(&MemoryFilter {
        agent_fingerprint: agent_id.to_string(),
        memory_type: Some(MemoryType::Fact),
        min_confidence: Some(0.5),
        source_repo: Some(repo_id.to_string()),
        source_plan: None,
        limit: Some(10),
        order_by: MemoryOrder::Confidence,
    }) {
        all_entries.extend(entries);
    }

    // Query 1b: Procedural scoped to repo (no plan filter).
    if let Ok(entries) = store.query(&MemoryFilter {
        agent_fingerprint: agent_id.to_string(),
        memory_type: Some(MemoryType::Procedural),
        min_confidence: Some(0.5),
        source_repo: Some(repo_id.to_string()),
        source_plan: None,
        limit: Some(10),
        order_by: MemoryOrder::Confidence,
    }) {
        all_entries.extend(entries);
    }

    // Query 2: Episodic scoped to repo + plan.
    if let Ok(entries) = store.query(&MemoryFilter {
        agent_fingerprint: agent_id.to_string(),
        memory_type: Some(MemoryType::Episodic),
        min_confidence: Some(0.5),
        source_repo: Some(repo_id.to_string()),
        source_plan: Some(plan_ref.to_string()),
        limit: Some(10),
        order_by: MemoryOrder::Confidence,
    }) {
        all_entries.extend(entries);
    }

    // Sort by confidence descending, truncate to 20.
    all_entries.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    all_entries.truncate(20);

    all_entries
        .into_iter()
        .map(|e| MemoryContext {
            key: e.key,
            content: e.content,
            memory_type: e.memory_type.as_str().to_string(),
            confidence: e.confidence,
        })
        .collect()
}

/// Build the list of evaluate checks from task meta and lifecycle config.
fn build_evaluate_checks(
    task_meta: &TaskMeta,
    trust_plan_checks: bool,
    lifecycle_config: &Option<lifecycle_scripts::LifecycleConfig>,
) -> Vec<EvaluateCheck> {
    let mut checks = Vec::new();

    // From lifecycle config (.hence.json)
    if let Some(config) = lifecycle_config
        && let Some(ref eval) = config.evaluate
    {
        for check in &eval.checks {
            checks.push(EvaluateCheck {
                name: check.name.clone(),
                command: check.command.clone(),
                weight: check.weight,
            });
        }
    }

    // From plan meta (only if --trust-plan-checks is set for security)
    if trust_plan_checks {
        for check_cmd in &task_meta.evaluate_checks {
            // Parse "name:command" or just treat whole string as command
            let (name, command) = if let Some(idx) = check_cmd.find(':') {
                (
                    check_cmd[..idx].to_string(),
                    check_cmd[idx + 1..].to_string(),
                )
            } else {
                (format!("plan-check-{}", checks.len()), check_cmd.clone())
            };
            checks.push(EvaluateCheck {
                name,
                command,
                weight: 1.0,
            });
        }
    }

    checks
}

/// Write evaluation learnings to the agent memory store.
fn write_learnings_to_memory(
    agent_id: &str,
    task_id: &str,
    plan_ref: &str,
    repo_id: &str,
    eval_result: &evaluator::EvaluatorResult,
) -> Result<(), CliError> {
    use crate::afs::memory::{MemoryEntry, MemoryStore, MemoryType};

    let store = MemoryStore::open()?;

    for learning in &eval_result.learnings {
        let memory_type = match learning.memory_type.as_str() {
            "fact" => MemoryType::Fact,
            "episodic" => MemoryType::Episodic,
            "procedural" => MemoryType::Procedural,
            _ => MemoryType::Episodic,
        };

        let entry = MemoryEntry {
            id: None,
            agent_fingerprint: agent_id.to_string(),
            memory_type,
            key: learning.key.clone(),
            content: learning.content.clone(),
            source_task: Some(task_id.to_string()),
            source_plan: Some(plan_ref.to_string()),
            source_repo: Some(repo_id.to_string()),
            confidence: learning.confidence,
            created_at: String::new(),
            last_accessed: String::new(),
            access_count: 0,
        };

        store.upsert(&entry)?;
    }

    Ok(())
}

/// Auto-commit any uncommitted work in the task worktree.
///
/// If the worktree has untracked or modified files, stages everything and
/// creates a commit so the merge coordinator has something to merge.
fn auto_commit_worktree(worktree_path: &Path, task_id: &str) -> Result<(), CliError> {
    use std::process::Command;

    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to run git status: {e}")))?;

    let dirty = String::from_utf8_lossy(&status.stdout)
        .lines()
        .any(|l| !l.is_empty());

    if !dirty {
        return Ok(());
    }

    status!("Auto-committing uncommitted work in worktree...");

    Command::new("git")
        .args(["add", "-A"])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to git add: {e}")))?;

    let msg = format!("hence: complete task '{task_id}'");
    let commit = Command::new("git")
        .args(["commit", "-m", &msg])
        .current_dir(worktree_path)
        .output()
        .map_err(|e| CliError::new(format!("Failed to git commit: {e}")))?;

    if !commit.status.success() {
        let stderr = String::from_utf8_lossy(&commit.stderr);
        eprintln!("Warning: auto-commit failed: {stderr}");
    }

    Ok(())
}

/// Append content to a remote plan via the hence.run API.
fn append_to_remote(url: &str, content: &str) -> Result<(), CliError> {
    use crate::commands::remote::client;

    let token = client::extract_token(url)
        .ok_or_else(|| CliError::new(format!("Invalid hence.run URL: {url}")))?;

    client::append_forms(&token, &[content.to_string()])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn test_generate_agent_claim_spl_basic() {
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );

        // REQ-006.1: lifecycle claims use supervisor: prefix
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains(":at \"2026-01-15T10:00:00Z\""));
        // REQ-006.2: delegation fact links supervisor, agent, task, and version
        assert!(spl.contains("(given delegated-v1-auth-to-agent:agent-ab)"));
        // REQ-006.3: lease fact with temporal bounds
        assert!(spl.contains("(given (during (leased-v1-auth) (moment \"2026-01-15T10:00:00Z\") (moment \"2026-01-15T10:30:00Z\")))"));
        assert!(spl.contains("(given claim-v1-auth-by-agent-ab)"));
        assert!(spl.contains("(normally r-cl-state-v1-auth-by-agent-ab"));
        assert!(spl.contains("state-claimed-v1-auth-by-agent-ab"));
        assert!(spl.contains("claimed-auth"));
    }

    #[test]
    fn test_generate_agent_claim_spl_version_2() {
        let spl = generate_agent_claim_spl(
            "ed25519:xyz12345",
            "tests",
            2,
            "agent-xy",
            Format::Spl,
            "2026-02-01T00:00:00Z",
            "2026-02-01T00:30:00Z",
            &[],
            &[],
        );

        // REQ-006.1: lifecycle claims use supervisor: prefix
        assert!(spl.contains("claims supervisor:ed25519:xyz12345"));
        // REQ-006.2: delegation fact for version 2
        assert!(spl.contains("(given delegated-v2-tests-to-agent:agent-xy)"));
        // REQ-006.3: lease fact with temporal bounds for v2
        assert!(spl.contains("(given (during (leased-v2-tests) (moment \"2026-02-01T00:00:00Z\") (moment \"2026-02-01T00:30:00Z\")))"));
        assert!(spl.contains("claim-v2-tests-by-agent-xy"));
        assert!(spl.contains("state-claimed-v2-tests-by-agent-xy"));
    }

    #[test]
    fn test_find_max_task_version_empty() {
        let conclusions: Vec<Conclusion> = vec![];
        assert_eq!(find_max_task_version(&conclusions, "auth", Format::Spl), 0);
    }

    #[test]
    fn test_extract_task_meta_empty_theory() {
        let theory = Theory::new();
        let meta = extract_task_meta(&theory, "auth");
        assert!(meta.description.is_none());
        assert!(meta.context_files.is_empty());
        assert!(meta.token_budget.is_none());
    }

    #[test]
    fn test_extract_task_meta_with_data() {
        let mut theory = Theory::new();
        theory.add_meta_string("task-auth", "description", "Implement authentication");
        theory.add_meta_string("task-auth", "token-budget", "5000");
        theory.add_meta_list(
            "task-auth",
            "context-files",
            vec!["src/auth.rs".to_string(), "src/middleware.rs".to_string()],
        );
        theory.add_meta_list(
            "task-auth",
            "evaluate-checks",
            vec!["cargo test".to_string()],
        );

        let meta = extract_task_meta(&theory, "auth");
        assert_eq!(
            meta.description,
            Some("Implement authentication".to_string())
        );
        assert_eq!(meta.token_budget, Some(5000));
        assert_eq!(meta.context_files, vec!["src/auth.rs", "src/middleware.rs"]);
        assert_eq!(meta.evaluate_checks, vec!["cargo test"]);
    }

    #[test]
    fn test_sanitize_branch_name() {
        assert_eq!(sanitize_branch_name("My Cool Plan!"), "my-cool-plan-");
        assert_eq!(sanitize_branch_name("IMPL-005"), "impl-005");
        assert_eq!(sanitize_branch_name("feature/auth"), "feature-auth");
    }

    #[test]
    fn test_generate_completion_spl_completed() {
        let spl = generate_completion_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "completed",
        );
        // REQ-006.1: completion claims use supervisor: prefix
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains("(given completed-auth)"));
        assert!(spl.contains("(given completed-v1-auth)"));
        assert!(spl.contains("spawn-result-v1-auth-by-agent-ab"));
    }

    #[test]
    fn test_generate_completion_spl_failed() {
        let spl = generate_completion_spl(
            "ed25519:abc12345",
            "tests",
            2,
            "agent-ab",
            Format::Spl,
            "failed",
        );
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains("(given failed-tests)"));
        assert!(spl.contains("(given failed-v2-tests)"));
    }

    #[test]
    fn test_generate_completion_spl_needs_review() {
        let spl = generate_completion_spl(
            "ed25519:abc12345",
            "api",
            3,
            "agent-ab",
            Format::Spl,
            "needs-review",
        );
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains("(given needs-review-api)"));
        assert!(spl.contains("(given needs-review-v3-api)"));
    }

    #[test]
    fn test_build_evaluate_checks_empty() {
        let meta = TaskMeta::default();
        let checks = build_evaluate_checks(&meta, false, &None);
        assert!(checks.is_empty());
    }

    #[test]
    fn test_build_evaluate_checks_from_lifecycle() {
        let meta = TaskMeta::default();
        let config = lifecycle_scripts::LifecycleConfig {
            setup: None,
            run: None,
            teardown: None,
            env: HashMap::new(),
            evaluate: Some(lifecycle_scripts::EvaluateConfig {
                checks: vec![lifecycle_scripts::EvaluateCheck {
                    name: "lint".to_string(),
                    command: "cargo clippy".to_string(),
                    weight: 0.5,
                }],
                threshold: 0.8,
            }),
            preserve_files: vec![],
        };
        let checks = build_evaluate_checks(&meta, false, &Some(config));
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].name, "lint");
        assert_eq!(checks[0].command, "cargo clippy");
    }

    #[test]
    fn test_build_evaluate_checks_plan_meta_trusted() {
        let meta = TaskMeta {
            evaluate_checks: vec!["test:cargo test".to_string()],
            ..TaskMeta::default()
        };
        let checks = build_evaluate_checks(&meta, true, &None);
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].name, "test");
        assert_eq!(checks[0].command, "cargo test");
    }

    #[test]
    fn test_build_evaluate_checks_plan_meta_untrusted() {
        let meta = TaskMeta {
            evaluate_checks: vec!["cargo test".to_string()],
            ..TaskMeta::default()
        };
        // Without trust_plan_checks, plan meta checks are ignored
        let checks = build_evaluate_checks(&meta, false, &None);
        assert!(checks.is_empty());
    }

    #[test]
    fn test_generate_dry_run_unclaim_spl_basic() {
        let spl = generate_dry_run_unclaim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
        );

        // REQ-006.1: unclaim claims use supervisor: prefix
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains(":at \"2026-01-15T10:00:00Z\""));
        // Trigger fact
        assert!(spl.contains("(given unclaimed-auth)"));
        // Cancel state rule + preference
        assert!(spl.contains("(normally r-ucl-defeat-v1-auth-by-agent-ab unclaimed-auth (not state-claimed-v1-auth-by-agent-ab))"));
        assert!(
            spl.contains(
                "(prefer r-ucl-defeat-v1-auth-by-agent-ab r-cl-state-v1-auth-by-agent-ab)"
            )
        );
        // Negate claimed rule + preference
        assert!(spl.contains(
            "(normally r-ucl-unchain-v1-auth-by-agent-ab unclaimed-auth (not claimed-auth))"
        ));
        assert!(
            spl.contains(
                "(prefer r-ucl-unchain-v1-auth-by-agent-ab r-cl-chain-v1-auth-by-agent-ab)"
            )
        );
    }

    #[test]
    fn test_generate_dry_run_unclaim_spl_version_2() {
        let spl = generate_dry_run_unclaim_spl(
            "ed25519:xyz12345",
            "tests",
            2,
            "agent-xy",
            Format::Spl,
            "2026-02-01T00:00:00Z",
        );

        assert!(spl.contains("claims supervisor:ed25519:xyz12345"));
        assert!(spl.contains("(given unclaimed-tests)"));
        assert!(spl.contains("r-ucl-defeat-v2-tests-by-agent-xy"));
        assert!(spl.contains("r-ucl-unchain-v2-tests-by-agent-xy"));
        assert!(spl.contains("r-cl-chain-v2-tests-by-agent-xy"));
    }

    #[test]
    fn test_claim_then_unclaim_defeats_claim() {
        // Generate a claim and then a dry-run unclaim, parse both through
        // spindle reasoning, and verify that `claimed-auth` is defeated.
        let claim = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let unclaim = generate_dry_run_unclaim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:01:00Z",
        );

        // Build a minimal plan with task definition + claim + unclaim
        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{unclaim}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // ready-auth should still be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "ready-auth"),
            "ready-auth should be concluded"
        );
        // claimed-auth should NOT be positively concluded (defeated by unclaim)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated"
        );
    }

    #[test]
    fn test_multiple_dry_run_rounds_all_defeat_claims() {
        // Simulate three consecutive dry-runs: each round claims and then unclaims
        // the task. After all rounds, the task should remain ready and unclaimed.
        let base_plan = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";

        let mut plan_text = base_plan.to_string();

        for round in 1..=3u32 {
            let claim = generate_agent_claim_spl(
                "ed25519:abc12345",
                "auth",
                round,
                "agent-ab",
                Format::Spl,
                &format!("2026-01-15T10:{:02}:00Z", round),
                &format!("2026-01-15T10:{:02}:00Z", round + 30),
                &[],
                &[],
            );
            let unclaim = generate_dry_run_unclaim_spl(
                "ed25519:abc12345",
                "auth",
                round,
                "agent-ab",
                Format::Spl,
                &format!("2026-01-15T10:{:02}:30Z", round),
            );
            plan_text.push_str(&claim);
            plan_text.push_str(&unclaim);
        }

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // ready-auth should still be concluded after all rounds
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "ready-auth"),
            "ready-auth should be concluded after 3 dry-run rounds"
        );

        // claimed-auth should NOT be concluded (all claims defeated)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated after 3 dry-run rounds"
        );

        // completed-auth should NOT exist (dry-run never completes)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "completed-auth"),
            "completed-auth should not exist after dry-runs"
        );
    }

    #[test]
    fn test_dry_run_unclaim_no_completed_fact() {
        // Verify that a dry-run (claim + unclaim) never produces a completed fact
        let claim = generate_agent_claim_spl(
            "ed25519:abc12345",
            "deploy",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-20T10:00:00Z",
            "2026-01-20T10:30:00Z",
            &[],
            &[],
        );
        let unclaim = generate_dry_run_unclaim_spl(
            "ed25519:abc12345",
            "deploy",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-20T10:01:00Z",
        );

        let plan_text = format!(
            "(given task-deploy)\n(normally r-ready-deploy task-deploy ready-deploy)\n{claim}{unclaim}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // No completed fact should be present
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "completed-deploy"),
            "dry-run should not produce completed-deploy"
        );
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "failed-deploy"),
            "dry-run should not produce failed-deploy"
        );

        // Task should be ready and unclaimed
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "ready-deploy"),
            "task should remain ready after dry-run"
        );
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-deploy"),
            "task should be unclaimed after dry-run"
        );
    }

    #[test]
    fn test_delegation_fact_atomic_with_claim() {
        // REQ-006.2: delegation fact is appended atomically with the task claim
        // in the same (claims supervisor:...) block.
        let spl = generate_agent_claim_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-02-20T12:00:00Z",
            "2026-02-20T12:30:00Z",
            &[],
            &[],
        );

        // Both delegation and claim facts must be in the same output
        assert!(spl.contains("(given delegated-v1-auth-to-agent:agent-ab)"));
        assert!(spl.contains("(given claim-v1-auth-by-agent-ab)"));

        // Delegation fact appears before the claim trigger (ordering)
        let deleg_pos = spl.find("delegated-v1-auth-to-agent:agent-ab").unwrap();
        let claim_pos = spl.find("claim-v1-auth-by-agent-ab").unwrap();
        assert!(
            deleg_pos < claim_pos,
            "delegation fact should precede claim trigger"
        );
    }

    #[test]
    fn test_delegation_fact_concluded_after_reasoning() {
        // REQ-006.2: delegation fact is a (given ...) and should be positively
        // concluded by the spindle reasoner.
        let claim = generate_agent_claim_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-02-20T12:00:00Z",
            "2026-02-20T12:30:00Z",
            &[],
            &[],
        );

        let plan_text =
            format!("(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}");

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // Delegation fact should be positively concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "delegated-v1-auth-to-agent:agent-ab"),
            "delegation fact should be concluded"
        );
        // Claim should also be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be concluded"
        );
    }

    #[test]
    fn test_delegation_fact_survives_unclaim() {
        // Delegation fact records the historical assignment even after unclaim.
        // The delegation (given ...) is never defeated — only the claim chain is.
        let claim = generate_agent_claim_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-02-20T12:00:00Z",
            "2026-02-20T12:30:00Z",
            &[],
            &[],
        );
        let unclaim = generate_dry_run_unclaim_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-02-20T12:01:00Z",
        );

        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{unclaim}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // Delegation record persists (it's a given fact, not defeasible)
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "delegated-v1-auth-to-agent:agent-ab"),
            "delegation fact should survive unclaim"
        );
        // But claimed-auth is defeated
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated by unclaim"
        );
    }

    // -----------------------------------------------------------------------
    // Evaluator claims (REQ-006: evaluator result claims)
    // -----------------------------------------------------------------------

    #[test]
    fn test_generate_evaluator_claim_spl_completed() {
        let spl = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "completed",
            0.95,
        );

        // Uses evaluator: identity prefix — NOT supervisor: or agent:
        assert!(spl.contains("claims evaluator:ed25519:eval1234"));
        assert!(spl.contains(":at \""));
        // Status conclusion (unversioned + versioned)
        assert!(spl.contains("(given completed-auth)"));
        assert!(spl.contains("(given completed-v1-auth)"));
        // Versioned evaluation result record
        assert!(spl.contains("(given eval-result-v1-auth-by-agent-ab)"));
        // Confidence score fact
        assert!(spl.contains("(given eval-confidence-v1-auth-0.95)"));
    }

    #[test]
    fn test_generate_evaluator_claim_spl_failed() {
        let spl = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "tests",
            2,
            "agent-xy",
            Format::Spl,
            "failed",
            0.0,
        );

        assert!(spl.contains("claims evaluator:ed25519:eval1234"));
        assert!(spl.contains("(given failed-tests)"));
        assert!(spl.contains("(given failed-v2-tests)"));
        assert!(spl.contains("(given eval-result-v2-tests-by-agent-xy)"));
        assert!(spl.contains("(given eval-confidence-v2-tests-0.00)"));
    }

    #[test]
    fn test_generate_evaluator_claim_spl_needs_review() {
        let spl = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "api",
            3,
            "agent-ab",
            Format::Spl,
            "needs-review",
            0.45,
        );

        assert!(spl.contains("claims evaluator:ed25519:eval1234"));
        assert!(spl.contains("(given needs-review-api)"));
        assert!(spl.contains("(given needs-review-v3-api)"));
        assert!(spl.contains("(given eval-result-v3-api-by-agent-ab)"));
        assert!(spl.contains("(given eval-confidence-v3-api-0.45)"));
    }

    #[test]
    fn test_evaluator_claim_uses_different_identity_prefix() {
        // Verify the evaluator claim uses evaluator: not supervisor:
        let evaluator_spl = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "completed",
            0.9,
        );
        let supervisor_spl = generate_completion_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "completed",
        );

        // Evaluator claim uses evaluator: prefix
        assert!(evaluator_spl.contains("claims evaluator:"));
        assert!(!evaluator_spl.contains("claims supervisor:"));

        // Supervisor completion uses supervisor: prefix
        assert!(supervisor_spl.contains("claims supervisor:"));
        assert!(!supervisor_spl.contains("claims evaluator:"));
    }

    #[test]
    fn test_evaluator_claim_concluded_after_reasoning() {
        // Evaluator claims should be positively concluded by spindle reasoning.
        let claim = generate_agent_claim_spl(
            "ed25519:sup12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-02-20T12:00:00Z",
            "2026-02-20T12:30:00Z",
            &[],
            &[],
        );
        let eval_claim = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "completed",
            0.95,
        );

        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{eval_claim}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // Evaluator facts should be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "completed-auth"),
            "completed-auth should be concluded from evaluator claim"
        );
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "eval-result-v1-auth-by-agent-ab"),
            "eval-result fact should be concluded"
        );
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "eval-confidence-v1-auth-0.95"),
            "eval-confidence fact should be concluded"
        );
    }

    #[test]
    fn test_generate_agent_claim_spl_lease_dfl_format() {
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent_ab",
            Format::Dfl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );

        // DFL uses underscores
        assert!(spl.contains("(given (during (leased_v1_auth) (moment \"2026-01-15T10:00:00Z\") (moment \"2026-01-15T10:30:00Z\")))"));
        assert!(spl.contains("claim_v1_auth_by_agent_ab"));
    }

    #[test]
    fn test_extract_task_meta_lease_ttl() {
        let mut theory = Theory::new();
        theory.add_meta_string("task-auth", "description", "Implement authentication");
        theory.add_meta_string("task-auth", "lease-ttl", "PT15M");

        let meta = extract_task_meta(&theory, "auth");
        assert_eq!(meta.lease_ttl, Some("PT15M".to_string()));
    }

    #[test]
    fn test_extract_task_meta_auto_merge_default() {
        let theory = Theory::new();
        let meta = extract_task_meta(&theory, "auth");
        assert!(meta.auto_merge, "auto_merge should default to true");
    }

    #[test]
    fn test_extract_task_meta_auto_merge_false() {
        let mut theory = Theory::new();
        theory.add_meta_string("task-auth", "auto-merge", "false");
        let meta = extract_task_meta(&theory, "auth");
        assert!(!meta.auto_merge);
    }

    #[test]
    fn test_extract_task_meta_auto_merge_true_explicit() {
        let mut theory = Theory::new();
        theory.add_meta_string("task-auth", "auto-merge", "true");
        let meta = extract_task_meta(&theory, "auth");
        assert!(meta.auto_merge);
    }

    #[test]
    fn test_evaluator_claim_dfl_format() {
        let spl = generate_evaluator_claim_spl(
            "ed25519:eval1234",
            "auth",
            1,
            "agent_ab",
            Format::Dfl,
            "completed",
            0.85,
        );

        assert!(spl.contains("claims evaluator:ed25519:eval1234"));
        assert!(spl.contains("(given completed_auth)"));
        assert!(spl.contains("(given eval_result_v1_auth_by_agent_ab)"));
        assert!(spl.contains("(given eval_confidence_v1_auth_0.85)"));
    }

    // ── Stale assertion tests ─────────────────────────────────────────────

    #[test]
    fn test_generate_stale_spl_basic() {
        let spl = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:30:00Z",
        );

        // Supervisor-scoped claim
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains(":at \"2026-01-15T10:30:00Z\""));
        // Trigger fact
        assert!(spl.contains("(given stale-v1-auth)"));
        // Defeat rule: stale → (not claimed)
        assert!(spl.contains("(normally r-stale-v1-auth stale-v1-auth (not claimed-auth))"));
        // Preference: stale beats claim chain
        assert!(spl.contains("(prefer r-stale-v1-auth r-cl-chain-v1-auth-by-agent-ab)"));
    }

    #[test]
    fn test_generate_stale_spl_version_2() {
        let spl = generate_stale_spl(
            "ed25519:xyz12345",
            "tests",
            2,
            "agent-xy",
            Format::Spl,
            "2026-02-01T00:00:00Z",
        );

        assert!(spl.contains("(given stale-v2-tests)"));
        assert!(spl.contains("r-stale-v2-tests"));
        assert!(spl.contains("r-cl-chain-v2-tests-by-agent-xy"));
    }

    #[test]
    fn test_generate_stale_spl_dfl_format() {
        let spl = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent_ab",
            Format::Dfl,
            "2026-01-15T10:30:00Z",
        );

        assert!(spl.contains("(given stale_v1_auth)"));
        assert!(spl.contains("(normally r_stale_v1_auth stale_v1_auth (not claimed_auth))"));
        assert!(spl.contains("(prefer r_stale_v1_auth r_cl_chain_v1_auth_by_agent_ab)"));
    }

    #[test]
    fn test_claim_then_stale_defeats_claim() {
        // Generate a claim and then a stale assertion, parse both through
        // spindle reasoning, and verify that `claimed-auth` is defeated.
        let claim = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let stale = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:35:00Z",
        );

        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{stale}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // ready-auth should still be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "ready-auth"),
            "ready-auth should be concluded"
        );
        // claimed-auth should NOT be concluded (defeated by stale)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated by stale assertion"
        );
        // stale-v1-auth should be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "stale-v1-auth"),
            "stale-v1-auth fact should be concluded"
        );
    }

    // ── Timeout assertion tests ───────────────────────────────────────────

    #[test]
    fn test_generate_timeout_spl_basic() {
        let spl = generate_timeout_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T12:00:00Z",
        );

        // Supervisor-scoped claim
        assert!(spl.contains("claims supervisor:ed25519:abc12345"));
        assert!(spl.contains(":at \"2026-01-15T12:00:00Z\""));
        // Trigger fact
        assert!(spl.contains("(given timeout-v1-auth)"));
        // Defeat rule: timeout → (not claimed)
        assert!(spl.contains("(normally r-timeout-v1-auth timeout-v1-auth (not claimed-auth))"));
        // Preference: timeout beats claim chain
        assert!(spl.contains("(prefer r-timeout-v1-auth r-cl-chain-v1-auth-by-agent-ab)"));
    }

    #[test]
    fn test_generate_timeout_spl_version_2() {
        let spl = generate_timeout_spl(
            "ed25519:xyz12345",
            "deploy",
            2,
            "agent-xy",
            Format::Spl,
            "2026-02-01T14:00:00Z",
        );

        assert!(spl.contains("(given timeout-v2-deploy)"));
        assert!(spl.contains("r-timeout-v2-deploy"));
        assert!(spl.contains("r-cl-chain-v2-deploy-by-agent-xy"));
    }

    #[test]
    fn test_generate_timeout_spl_dfl_format() {
        let spl = generate_timeout_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent_ab",
            Format::Dfl,
            "2026-01-15T12:00:00Z",
        );

        assert!(spl.contains("(given timeout_v1_auth)"));
        assert!(spl.contains("(normally r_timeout_v1_auth timeout_v1_auth (not claimed_auth))"));
        assert!(spl.contains("(prefer r_timeout_v1_auth r_cl_chain_v1_auth_by_agent_ab)"));
    }

    #[test]
    fn test_claim_then_timeout_defeats_claim() {
        // Generate a claim and then a timeout assertion, parse both through
        // spindle reasoning, and verify that `claimed-auth` is defeated.
        let claim = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let timeout = generate_timeout_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T12:00:00Z",
        );

        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{timeout}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // ready-auth should still be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "ready-auth"),
            "ready-auth should be concluded"
        );
        // claimed-auth should NOT be concluded (defeated by timeout)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated by timeout assertion"
        );
        // timeout-v1-auth should be concluded
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "timeout-v1-auth"),
            "timeout-v1-auth fact should be concluded"
        );
    }

    #[test]
    fn test_stale_is_append_only() {
        // Verify that stale does NOT modify the original claim — the claim's
        // facts still exist in the theory, they're just defeated through reasoning.
        let claim = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let stale = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:35:00Z",
        );

        let plan_text = format!(
            "(given task-auth)\n(normally r-ready-auth task-auth ready-auth)\n{claim}{stale}"
        );

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // The original claim facts still exist (they're given/concluded)
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "claim-v1-auth-by-agent-ab"),
            "original claim fact should still exist"
        );
        // But claimed-auth is defeated
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be defeated"
        );
    }

    // ── Retry preference tests (ADR-006.4) ────────────────────────────────

    #[test]
    fn test_generate_agent_claim_spl_with_stale_preferences() {
        // ADR-006.4: retry claim v2 should include preference over prior stale-v1
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[1],
            &[],
        );

        assert!(spl.contains("r-cl-chain-v2-auth-by-agent-cd"));
        assert!(spl.contains("(prefer r-cl-chain-v2-auth-by-agent-cd r-stale-v1-auth)"));
    }

    #[test]
    fn test_generate_agent_claim_spl_with_timeout_preferences() {
        // ADR-006.4: retry claim v2 should include preference over prior timeout-v1
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[],
            &[1],
        );

        assert!(spl.contains("(prefer r-cl-chain-v2-auth-by-agent-cd r-timeout-v1-auth)"));
        // Should NOT contain stale preferences (none passed)
        assert!(!spl.contains("r-stale-"));
    }

    #[test]
    fn test_generate_agent_claim_spl_with_multiple_prior_versions() {
        // ADR-006.4: retry claim v3 defeats both stale-v1 and stale-v2
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            3,
            "agent-ef",
            Format::Spl,
            "2026-01-15T12:00:00Z",
            "2026-01-15T12:30:00Z",
            &[1, 2],
            &[],
        );

        assert!(spl.contains("(prefer r-cl-chain-v3-auth-by-agent-ef r-stale-v1-auth)"));
        assert!(spl.contains("(prefer r-cl-chain-v3-auth-by-agent-ef r-stale-v2-auth)"));
    }

    #[test]
    fn test_generate_agent_claim_spl_with_mixed_stale_and_timeout() {
        // ADR-006.4: retry claim v3 with prior stale-v1 and timeout-v2
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            3,
            "agent-ef",
            Format::Spl,
            "2026-01-15T12:00:00Z",
            "2026-01-15T12:30:00Z",
            &[1],
            &[2],
        );

        assert!(spl.contains("(prefer r-cl-chain-v3-auth-by-agent-ef r-stale-v1-auth)"));
        assert!(spl.contains("(prefer r-cl-chain-v3-auth-by-agent-ef r-timeout-v2-auth)"));
    }

    #[test]
    fn test_generate_agent_claim_spl_retry_preferences_dfl_format() {
        // ADR-006.4: preferences use underscores in DFL format
        let spl = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent_cd",
            Format::Dfl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[1],
            &[1],
        );

        assert!(spl.contains("(prefer r_cl_chain_v2_auth_by_agent_cd r_stale_v1_auth)"));
        assert!(spl.contains("(prefer r_cl_chain_v2_auth_by_agent_cd r_timeout_v1_auth)"));
    }

    #[test]
    fn test_retry_after_stale_restores_claimed() {
        // ADR-006.4: Full cycle — claim-v1 → stale-v1 → claim-v2 with preference.
        // After stale-v1, claimed-auth is defeated.
        // After claim-v2 with preference over stale-v1, claimed-auth is restored.
        let base_plan = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";

        let claim_v1 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let stale_v1 = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:35:00Z",
        );
        let claim_v2 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[1],
            &[],
        );

        let plan_text = format!("{base_plan}{claim_v1}{stale_v1}{claim_v2}");

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // claimed-auth SHOULD be concluded (v2 chain beats v1 stale)
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be concluded after retry with preference"
        );
    }

    #[test]
    fn test_retry_after_timeout_restores_claimed() {
        // ADR-006.4: claim-v1 → timeout-v1 → claim-v2 with preference over timeout.
        let base_plan = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";

        let claim_v1 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let timeout_v1 = generate_timeout_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T12:00:00Z",
        );
        let claim_v2 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T13:00:00Z",
            "2026-01-15T13:30:00Z",
            &[],
            &[1],
        );

        let plan_text = format!("{base_plan}{claim_v1}{timeout_v1}{claim_v2}");

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // claimed-auth SHOULD be concluded (v2 chain beats v1 timeout)
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be concluded after retry with timeout preference"
        );
    }

    #[test]
    fn test_retry_without_preference_is_ambiguous() {
        // Verify the problem: retry WITHOUT preferences leads to ambiguity.
        // claim-v1 → stale-v1 → claim-v2 (NO preference) → neither concluded.
        let base_plan = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";

        let claim_v1 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let stale_v1 = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:35:00Z",
        );
        // claim-v2 WITHOUT stale preference
        let claim_v2 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[], // no stale preferences!
            &[],
        );

        let plan_text = format!("{base_plan}{claim_v1}{stale_v1}{claim_v2}");

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // claimed-auth should NOT be concluded (ambiguous — both rules conflict)
        assert!(
            !crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be ambiguous without retry preference"
        );
    }

    #[test]
    fn test_multi_round_retry_with_stale() {
        // ADR-006.4: Three rounds — claim-v1 → stale-v1 → claim-v2 → stale-v2 → claim-v3.
        // claim-v3 must defeat both stale-v1 and stale-v2.
        let base_plan = "(given task-auth)\n(given no-deps-auth)\n(normally r-ready-auth (and task-auth no-deps-auth) ready-auth)\n";

        let claim_v1 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:00:00Z",
            "2026-01-15T10:30:00Z",
            &[],
            &[],
        );
        let stale_v1 = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            1,
            "agent-ab",
            Format::Spl,
            "2026-01-15T10:35:00Z",
        );
        let claim_v2 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:00:00Z",
            "2026-01-15T11:30:00Z",
            &[1],
            &[],
        );
        let stale_v2 = generate_stale_spl(
            "ed25519:abc12345",
            "auth",
            2,
            "agent-cd",
            Format::Spl,
            "2026-01-15T11:35:00Z",
        );
        let claim_v3 = generate_agent_claim_spl(
            "ed25519:abc12345",
            "auth",
            3,
            "agent-ef",
            Format::Spl,
            "2026-01-15T12:00:00Z",
            "2026-01-15T12:30:00Z",
            &[1, 2],
            &[],
        );

        let plan_text = format!("{base_plan}{claim_v1}{stale_v1}{claim_v2}{stale_v2}{claim_v3}");

        let theory = crate::plan::parse_spl_string(&plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        // claimed-auth SHOULD be concluded (v3 beats both stale-v1 and stale-v2)
        assert!(
            crate::lifecycle::is_concluded(&conclusions, "claimed-auth"),
            "claimed-auth should be concluded after multi-round retry"
        );
    }

    #[test]
    fn test_find_prior_stale_timeout_versions_empty() {
        let conclusions: Vec<Conclusion> = vec![];
        let (stale, timeout) = find_prior_stale_timeout_versions(&conclusions, "auth", Format::Spl);
        assert!(stale.is_empty());
        assert!(timeout.is_empty());
    }

    #[test]
    fn test_find_prior_stale_timeout_versions_from_plan() {
        // Build a plan with stale-v1 and timeout-v2 facts and verify they're found.
        let plan_text = "\
            (given task-auth)\n\
            (given stale-v1-auth)\n\
            (given timeout-v2-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        let (stale, timeout) = find_prior_stale_timeout_versions(&conclusions, "auth", Format::Spl);
        assert_eq!(stale, vec![1]);
        assert_eq!(timeout, vec![2]);
    }

    #[test]
    fn test_find_prior_stale_timeout_versions_multiple() {
        // Multiple stale versions for the same task.
        let plan_text = "\
            (given task-auth)\n\
            (given stale-v1-auth)\n\
            (given stale-v2-auth)\n\
            (given timeout-v1-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("SPL parsing should succeed");
        let conclusions = spindle_core::reason(&theory).expect("reasoning should succeed");

        let (stale, timeout) = find_prior_stale_timeout_versions(&conclusions, "auth", Format::Spl);
        assert_eq!(stale, vec![1, 2]);
        assert_eq!(timeout, vec![1]);
    }

    #[test]
    fn test_count_consecutive_failures_no_history() {
        let conclusions: Vec<Conclusion> = vec![];
        assert_eq!(
            count_consecutive_failures(&conclusions, "auth", Format::Spl),
            0
        );
    }

    #[test]
    fn test_count_consecutive_failures_all_failures() {
        let plan_text = "\
            (given task-auth)\n\
            (given stale-v1-auth)\n\
            (given failed-v2-auth)\n\
            (given timeout-v3-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("parse");
        let conclusions = spindle_core::reason(&theory).expect("reason");

        assert_eq!(
            count_consecutive_failures(&conclusions, "auth", Format::Spl),
            3
        );
    }

    #[test]
    fn test_count_consecutive_failures_reset_after_success() {
        // v1 failed, v2 succeeded, v3 failed — consecutive failures = 1
        let plan_text = "\
            (given task-auth)\n\
            (given failed-v1-auth)\n\
            (given completed-v2-auth)\n\
            (given failed-v3-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("parse");
        let conclusions = spindle_core::reason(&theory).expect("reason");

        assert_eq!(
            count_consecutive_failures(&conclusions, "auth", Format::Spl),
            1
        );
    }

    #[test]
    fn test_count_consecutive_failures_success_resets_stale_and_timeout() {
        // v1 stale, v2 timeout, v3 succeeded, v4 stale — consecutive = 1
        let plan_text = "\
            (given task-auth)\n\
            (given stale-v1-auth)\n\
            (given timeout-v2-auth)\n\
            (given completed-v3-auth)\n\
            (given stale-v4-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("parse");
        let conclusions = spindle_core::reason(&theory).expect("reason");

        assert_eq!(
            count_consecutive_failures(&conclusions, "auth", Format::Spl),
            1
        );
    }

    #[test]
    fn test_count_consecutive_failures_recent_success_zero() {
        // v1 failed, v2 succeeded — consecutive = 0
        let plan_text = "\
            (given task-auth)\n\
            (given failed-v1-auth)\n\
            (given completed-v2-auth)\n";

        let theory = crate::plan::parse_spl_string(plan_text).expect("parse");
        let conclusions = spindle_core::reason(&theory).expect("reason");

        assert_eq!(
            count_consecutive_failures(&conclusions, "auth", Format::Spl),
            0
        );
    }
}
