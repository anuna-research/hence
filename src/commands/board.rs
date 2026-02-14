// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::plan;
use crate::task::{self, Task, TaskState};

pub fn run(
    file: &str,
    json: bool,
    verbose: bool,
    tree: bool,
    dag: bool,
    agent: Option<&str>,
) -> Result<(), CliError> {
    let result = plan::load_and_reason(file)?;
    let mut tasks = task::build_task_list(&result.conclusions);

    // Filter by agent if specified
    if let Some(name) = agent {
        tasks.retain(|t| t.assigned_to.iter().any(|a| a == name));
    }

    if json {
        print_json(&tasks, agent)
    } else if dag {
        print_dag(file, &result.conclusions, &result.theory, &tasks)
    } else if tree {
        print_tree(file, &result.conclusions, &result.theory, &tasks)
    } else {
        print_kanban(&tasks, verbose, &result.conclusions, &result.theory)
    }
}

// ---------------------------------------------------------------------------
// Summary line
// ---------------------------------------------------------------------------

fn summary(tasks: &[Task]) -> String {
    let mut counts = [0usize; 5];
    for t in tasks {
        match t.state {
            TaskState::Backlog => counts[0] += 1,
            TaskState::Ready => counts[1] += 1,
            TaskState::InProgress => counts[2] += 1,
            TaskState::Blocked => counts[3] += 1,
            TaskState::Done => counts[4] += 1,
        }
    }
    format!(
        "Tasks: {} backlog, {} ready, {} in-progress, {} blocked, {} done",
        counts[0], counts[1], counts[2], counts[3], counts[4]
    )
}

// ---------------------------------------------------------------------------
// Kanban (flat) view
// ---------------------------------------------------------------------------

fn print_kanban(
    tasks: &[Task],
    verbose: bool,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
) -> Result<(), CliError> {
    let col_width = 14;

    // Categorize into columns
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        let label = format_task_cell(t);
        match t.state {
            TaskState::Backlog => backlog.push(label),
            TaskState::Ready => ready.push(label),
            TaskState::InProgress => in_progress.push(label),
            TaskState::Blocked => blocked.push(label),
            TaskState::Done => done.push(label),
        }
    }

    // Sort columns alphabetically for deterministic output
    backlog.sort();
    ready.sort();
    in_progress.sort();
    blocked.sort();
    done.sort();

    // Header
    println!("┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐");
    println!(
        "│{}│{}│{}│{}│{}│",
        pad("  BACKLOG", col_width),
        pad("   READY", col_width),
        pad(" IN PROGRESS", col_width),
        pad("  BLOCKED", col_width),
        pad("    DONE", col_width),
    );
    println!("├──────────────┼──────────────┼──────────────┼──────────────┼──────────────┤");

    // Rows
    let max_rows = [
        backlog.len(),
        ready.len(),
        in_progress.len(),
        blocked.len(),
        done.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0)
    .max(1);

    for i in 0..max_rows {
        println!(
            "│{}│{}│{}│{}│{}│",
            pad(backlog.get(i).map_or("", |s| s), col_width),
            pad(ready.get(i).map_or("", |s| s), col_width),
            pad(in_progress.get(i).map_or("", |s| s), col_width),
            pad(blocked.get(i).map_or("", |s| s), col_width),
            pad(done.get(i).map_or("", |s| s), col_width),
        );
    }

    println!("└──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘");
    println!();
    println!("{}", summary(tasks));

    // Verbose: show backlog dependencies and assignments
    if verbose {
        let deps = extract_dependencies(conclusions, theory);
        let backlog_tasks: Vec<&Task> = tasks
            .iter()
            .filter(|t| t.state == TaskState::Backlog)
            .collect();

        if !backlog_tasks.is_empty() {
            println!();
            println!("BACKLOG (waiting on):");
            for t in &backlog_tasks {
                if let Some(task_deps) = deps.get(&t.name) {
                    if !task_deps.is_empty() {
                        println!("  {} - needs: {}", t.name, task_deps.join(", "));
                    }
                }
            }
        }

        let assigned: Vec<&Task> = tasks
            .iter()
            .filter(|t| !t.assigned_to.is_empty() && t.state != TaskState::Done)
            .collect();
        if !assigned.is_empty() {
            println!();
            println!("ASSIGNMENTS:");
            for t in &assigned {
                for agent in &t.assigned_to {
                    println!("  {} \u{2192} {}", t.name, agent);
                }
            }
        }
    }

    Ok(())
}

/// Format a task for the kanban cell. Done tasks don't show agent.
fn format_task_cell(t: &Task) -> String {
    if t.state == TaskState::Done {
        t.name.clone()
    } else if let Some(agent) = t.assigned_to.first() {
        format!("{} @{}", t.name, agent)
    } else {
        t.name.clone()
    }
}

fn pad(s: &str, width: usize) -> String {
    if s.len() > width {
        format!("{}..", &s[..width - 2])
    } else {
        format!("{:width$}", s, width = width)
    }
}

// ---------------------------------------------------------------------------
// Tree view
// ---------------------------------------------------------------------------

fn print_tree(
    file: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    tasks: &[Task],
) -> Result<(), CliError> {
    println!("Legend: \u{2713} done  \u{25cf} ready  \u{25b6} in-progress  \u{2717} blocked  \u{25cb} backlog");
    println!();

    // Build status map
    let status_map: HashMap<&str, &Task> = tasks.iter().map(|t| (t.name.as_str(), t)).collect();

    // Extract dependencies from the theory's rules
    let deps = extract_dependencies(conclusions, theory);

    // Build dependents map (inverse)
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for (task, task_deps) in &deps {
        for dep in task_deps {
            dependents.entry(dep.as_str()).or_default().push(task);
        }
    }

    // Root tasks: those with no uncompleted dependencies
    let all_task_names: Vec<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
    let completed: HashSet<&str> = tasks
        .iter()
        .filter(|t| t.state == TaskState::Done)
        .map(|t| t.name.as_str())
        .collect();

    let root_tasks: Vec<&str> = all_task_names
        .iter()
        .filter(|&&name| {
            let task_deps = deps.get(name).map_or(true, |d| d.is_empty());
            task_deps
                || deps
                    .get(name)
                    .map_or(true, |d| d.iter().all(|dep| completed.contains(dep.as_str())))
        })
        .copied()
        .collect();

    // Plan name from file path
    let plan_name = std::path::Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);

    println!("{plan_name}");

    let mut printed: HashSet<&str> = HashSet::new();
    let root_count = root_tasks.len();

    for (i, &task) in root_tasks.iter().enumerate() {
        let is_last = i == root_count - 1;
        let branch = if is_last { "└── " } else { "├── " };
        let status = format_status_with_agent(status_map.get(task));
        println!("{branch}{status} {task}");
        printed.insert(task);

        let child_prefix = if is_last { "    " } else { "│   " };
        if let Some(children) = dependents.get(task) {
            let child_count = children.len();
            for (j, &child) in children.iter().enumerate() {
                let child_is_last = j == child_count - 1;
                print_subtree(
                    child,
                    child_prefix,
                    child_is_last,
                    1,
                    &status_map,
                    &dependents,
                    &mut printed,
                );
            }
        }
    }

    println!();
    println!("{}", summary(tasks));

    Ok(())
}

fn format_status_icon(task: Option<&&Task>) -> &'static str {
    match task.map(|t| t.state) {
        Some(TaskState::Done) => "\u{2713}",
        Some(TaskState::Ready) => {
            // Check if has agent assignment
            if task.map_or(false, |t| !t.assigned_to.is_empty()) {
                // We can't embed the agent name in a static str, handle in caller
                "\u{25cf}"
            } else {
                "\u{25cf}"
            }
        }
        Some(TaskState::InProgress) => "\u{25b6}",
        Some(TaskState::Blocked) => "\u{2717}",
        Some(TaskState::Backlog) | None => "\u{25cb}",
    }
}

fn format_status_with_agent(task: Option<&&Task>) -> String {
    let icon = format_status_icon(task);
    match task {
        Some(t) if !t.assigned_to.is_empty() && t.state != TaskState::Done => {
            format!("{icon} @{}", t.assigned_to[0])
        }
        _ => icon.to_string(),
    }
}

fn print_subtree<'a>(
    task: &'a str,
    prefix: &str,
    is_last: bool,
    depth: usize,
    status_map: &HashMap<&str, &Task>,
    dependents: &HashMap<&'a str, Vec<&'a str>>,
    printed: &mut HashSet<&'a str>,
) {
    let branch = if is_last { "└── " } else { "├── " };
    let status = format_status_with_agent(status_map.get(task));

    if printed.contains(task) {
        let icon = format_status_icon(status_map.get(task));
        println!("{prefix}{branch}{icon} {task} (\u{2192} see above)");
        return;
    }

    if depth >= 10 {
        println!("{prefix}{branch}... (max depth)");
        return;
    }

    printed.insert(task);
    println!("{prefix}{branch}{status} {task}");

    let child_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
    if let Some(children) = dependents.get(task) {
        let child_count = children.len();
        for (j, &child) in children.iter().enumerate() {
            let child_is_last = j == child_count - 1;
            print_subtree(
                child,
                &child_prefix,
                child_is_last,
                depth + 1,
                status_map,
                dependents,
                printed,
            );
        }
    }
}

/// Extract task dependencies from the theory's rules.
/// A task depends on another if its readiness rule requires completed-X.
fn extract_dependencies(
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
) -> HashMap<String, Vec<String>> {
    let all_tasks: HashSet<String> = task::extract_task_names(conclusions)
        .into_iter()
        .collect();
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();

    // Scan rules for patterns like: body contains "completed-X" → head is "ready-Y"
    for rule in theory.rules() {
        for head_lit in rule.head.iter() {
            let head_name = head_lit.name();
            if let Some(target_task) = task::task_from_ready(head_name) {
                if all_tasks.contains(&target_task) {
                    let entry = deps.entry(target_task).or_default();
                    for body_lit in rule.body.iter() {
                        let body_name = body_lit.name();
                        if let Some(dep_task) = task::task_from_completed(body_name) {
                            if all_tasks.contains(&dep_task) && !entry.contains(&dep_task) {
                                entry.push(dep_task);
                            }
                        }
                    }
                }
            }
        }
    }

    // Sort deps alphabetically for deterministic output
    for v in deps.values_mut() {
        v.sort();
    }

    deps
}

// ---------------------------------------------------------------------------
// DAG view (Sugiyama-style layered layout with edge routing)
// ---------------------------------------------------------------------------

fn print_dag(
    _file: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    tasks: &[Task],
) -> Result<(), CliError> {
    println!("Legend: \u{2713} done  \u{25cf} ready  \u{25b6} in-progress  \u{2717} blocked  \u{25cb} backlog");
    println!();

    let status_map: HashMap<&str, &Task> = tasks.iter().map(|t| (t.name.as_str(), t)).collect();
    let deps = extract_dependencies(conclusions, theory);
    let all_task_names: Vec<String> = tasks.iter().map(|t| t.name.clone()).collect();

    // Build children map (inverse of deps)
    let mut children_map: HashMap<&str, Vec<&str>> = HashMap::new();
    for (task_name, task_deps) in &deps {
        for dep in task_deps {
            children_map
                .entry(dep.as_str())
                .or_default()
                .push(task_name.as_str());
        }
    }

    // Compute layers via longest-path algorithm
    let mut task_layer: HashMap<&str, usize> = HashMap::new();
    fn compute_layer<'a>(
        task: &'a str,
        deps: &HashMap<String, Vec<String>>,
        task_layer: &mut HashMap<&'a str, usize>,
        all: &'a [String],
    ) -> usize {
        if let Some(&l) = task_layer.get(task) {
            return l;
        }
        let layer = if let Some(task_deps) = deps.get(task) {
            if task_deps.is_empty() {
                0
            } else {
                1 + task_deps
                    .iter()
                    .filter_map(|d| all.iter().find(|a| a.as_str() == d.as_str()))
                    .map(|d| compute_layer(d.as_str(), deps, task_layer, all))
                    .max()
                    .unwrap_or(0)
            }
        } else {
            0
        };
        task_layer.insert(
            all.iter()
                .find(|a| a.as_str() == task)
                .map(|s| s.as_str())
                .unwrap_or(task),
            layer,
        );
        layer
    }

    for t in &all_task_names {
        compute_layer(t.as_str(), &deps, &mut task_layer, &all_task_names);
    }

    // Group tasks by layer
    let max_layer = task_layer.values().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<&str>> = vec![vec![]; max_layer + 1];
    for t in &all_task_names {
        if let Some(&layer) = task_layer.get(t.as_str()) {
            layers[layer].push(t.as_str());
        }
    }
    // Sort each layer alphabetically for determinism
    for layer in &mut layers {
        layer.sort();
    }

    // Median-based crossing reduction (2 iterations)
    fn median(positions: &[f64]) -> f64 {
        if positions.is_empty() {
            return 0.0;
        }
        let mut sorted = positions.to_vec();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mid = sorted.len() / 2;
        if sorted.len() % 2 == 1 {
            sorted[mid]
        } else {
            (sorted[mid - 1] + sorted[mid]) / 2.0
        }
    }

    fn get_slot(task: &str, layer_tasks: &[&str]) -> Option<f64> {
        layer_tasks
            .iter()
            .position(|&t| t == task)
            .map(|p| p as f64)
    }

    for _ in 0..2 {
        // Top-down pass
        for level in 1..=max_layer {
            let parent_tasks = layers[level - 1].clone();
            let level_tasks = layers[level].clone();
            let mut task_medians: Vec<(&str, f64)> = level_tasks
                .iter()
                .map(|&task| {
                    let parents: Vec<f64> = deps
                        .get(task)
                        .map(|d| {
                            d.iter()
                                .filter_map(|p| get_slot(p.as_str(), &parent_tasks))
                                .collect()
                        })
                        .unwrap_or_default();
                    let med = if parents.is_empty() {
                        get_slot(task, &level_tasks).unwrap_or(0.0)
                    } else {
                        median(&parents)
                    };
                    (task, med)
                })
                .collect();
            task_medians.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
            layers[level] = task_medians.into_iter().map(|(t, _)| t).collect();
        }

        // Bottom-up pass
        for level in (0..max_layer).rev() {
            let child_tasks = layers[level + 1].clone();
            let level_tasks = layers[level].clone();
            let mut task_medians: Vec<(&str, f64)> = level_tasks
                .iter()
                .map(|&task| {
                    let children: Vec<f64> = children_map
                        .get(task)
                        .map(|c| {
                            c.iter()
                                .filter_map(|&ch| get_slot(ch, &child_tasks))
                                .collect()
                        })
                        .unwrap_or_default();
                    let med = if children.is_empty() {
                        get_slot(task, &level_tasks).unwrap_or(0.0)
                    } else {
                        median(&children)
                    };
                    (task, med)
                })
                .collect();
            task_medians.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
            layers[level] = task_medians.into_iter().map(|(t, _)| t).collect();
        }
    }

    // Format node as boxed: [✓ task]
    fn format_node(task: &str, status_map: &HashMap<&str, &Task>) -> String {
        let icon = dag_status_icon(status_map.get(task));
        format!("[{icon} {task}]")
    }

    fn dag_status_icon(task: Option<&&Task>) -> &'static str {
        match task.map(|t| t.state) {
            Some(TaskState::Done) => "\u{2713}",
            Some(TaskState::Ready) => "\u{25cf}",
            Some(TaskState::InProgress) => "\u{25b6}",
            Some(TaskState::Blocked) => "\u{2717}",
            Some(TaskState::Backlog) | None => "\u{25cb}",
        }
    }

    // Calculate layout dimensions (use char count, not byte length, for Unicode)
    let max_node_width = all_task_names
        .iter()
        .map(|t| format_node(t, &status_map).chars().count())
        .max()
        .unwrap_or(8)
        .max(8);
    let node_spacing = 3;
    let slot_width = max_node_width + node_spacing;
    let max_layer_width = layers.iter().map(|l| l.len()).max().unwrap_or(1);
    let total_width = max_layer_width * slot_width;

    // Assign positions
    let mut task_pos: HashMap<&str, (usize, usize)> = HashMap::new(); // (layer, slot)
    for (layer_idx, layer_tasks) in layers.iter().enumerate() {
        for (slot, &task) in layer_tasks.iter().enumerate() {
            task_pos.insert(task, (layer_idx, slot));
        }
    }

    // Helper: get horizontal center position for a task
    let task_center = |task: &str| -> usize {
        let (_, slot) = task_pos[task];
        slot * slot_width + slot_width / 2
    };

    // Helper: draw into a char buffer
    let make_line = || -> Vec<char> { vec![' '; total_width] };
    let vec_set = |v: &mut Vec<char>, pos: usize, ch: char| {
        if pos < v.len() {
            v[pos] = ch;
        }
    };
    let rtrim = |v: &[char]| -> String {
        let s: String = v.iter().collect();
        s.trim_end().to_string()
    };

    // Draw each layer
    for layer_idx in 0..=max_layer {
        let layer_tasks = &layers[layer_idx];

        // Draw the node row
        let mut node_line = make_line();
        for &task in layer_tasks {
            let node_str = format_node(task, &status_map);
            let center = task_center(task);
            let start = center.saturating_sub(node_str.chars().count() / 2);
            for (i, c) in node_str.chars().enumerate() {
                vec_set(&mut node_line, start + i, c);
            }
        }
        println!("{}", rtrim(&node_line));

        // Draw edges to next layer (if not last)
        if layer_idx < max_layer {
            // Collect edges: (from_center, to_center, type)
            #[derive(Clone, Copy, PartialEq)]
            enum EdgeKind {
                Direct,
                Skip,
            }

            let mut edges: Vec<(usize, usize, EdgeKind)> = Vec::new();

            // Direct edges from this layer to next
            for &parent in layer_tasks {
                if let Some(children) = children_map.get(parent) {
                    for &child in children {
                        if task_layer.get(child) == Some(&(layer_idx + 1)) {
                            edges.push((task_center(parent), task_center(child), EdgeKind::Direct));
                        }
                    }
                }
            }

            // Skip edges from earlier layers landing at next layer
            for earlier in 0..layer_idx {
                for &parent in &layers[earlier] {
                    if let Some(children) = children_map.get(parent) {
                        for &child in children {
                            if task_layer.get(child) == Some(&(layer_idx + 1)) {
                                edges.push((
                                    task_center(parent),
                                    task_center(child),
                                    EdgeKind::Skip,
                                ));
                            }
                        }
                    }
                }
            }

            // Pass-through positions (edges skipping this gap entirely)
            let mut pass_through: Vec<usize> = Vec::new();
            for earlier in 0..=layer_idx {
                for &parent in &layers[earlier] {
                    if let Some(children) = children_map.get(parent) {
                        for &child in children {
                            if let Some(&child_layer) = task_layer.get(child) {
                                if child_layer > layer_idx + 1 {
                                    let pos = task_center(parent);
                                    if !pass_through.contains(&pos) {
                                        pass_through.push(pos);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if edges.is_empty() && pass_through.is_empty() {
                continue;
            }

            let direct_from: HashSet<usize> = edges
                .iter()
                .filter(|e| e.2 == EdgeKind::Direct)
                .map(|e| e.0)
                .collect();
            let skip_from: HashSet<usize> = edges
                .iter()
                .filter(|e| e.2 == EdgeKind::Skip)
                .map(|e| e.0)
                .collect();
            let all_from: HashSet<usize> = direct_from.union(&skip_from).copied().collect();
            let all_to: HashSet<usize> = edges.iter().map(|e| e.1).collect();
            let all_straight = skip_from.is_empty()
                && edges.iter().all(|e| e.0 == e.1);

            if all_straight && pass_through.is_empty() {
                // Simple: all straight, no pass-throughs
                let mut line1 = make_line();
                let mut line2 = make_line();
                for &from in &direct_from {
                    vec_set(&mut line1, from, '\u{2502}'); // │
                    vec_set(&mut line2, from, '\u{2193}'); // ↓
                }
                println!("{}", rtrim(&line1));
                println!("{}", rtrim(&line2));
            } else if all_straight {
                // Straight with pass-throughs
                let mut line1 = make_line();
                let mut line2 = make_line();
                for &pos in &pass_through {
                    vec_set(&mut line1, pos, '\u{2502}');
                    vec_set(&mut line2, pos, '\u{2502}');
                }
                for &from in &direct_from {
                    vec_set(&mut line1, from, '\u{2502}');
                    vec_set(&mut line2, from, '\u{2193}');
                }
                println!("{}", rtrim(&line1));
                println!("{}", rtrim(&line2));
            } else {
                // Complex: horizontal routing bar
                let bar_positions: HashSet<usize> =
                    all_from.union(&all_to).copied().collect();
                let min_pos = bar_positions.iter().copied().min().unwrap_or(0);
                let max_pos = bar_positions.iter().copied().max().unwrap_or(0);

                let pass_set: HashSet<usize> = pass_through.iter().copied().collect();
                let all_positions: HashSet<usize> = bar_positions
                    .union(&pass_set)
                    .copied()
                    .collect();

                // Line 1: vertical drops from sources + pass-through
                let mut line1 = make_line();
                for &pos in &all_from {
                    vec_set(&mut line1, pos, '\u{2502}');
                }
                for &pos in &pass_through {
                    vec_set(&mut line1, pos, '\u{2502}');
                }
                println!("{}", rtrim(&line1));

                // Line 2: horizontal routing bar with junctions
                let mut line2 = make_line();
                if min_pos != max_pos {
                    for pos in min_pos..=max_pos {
                        vec_set(&mut line2, pos, '\u{2500}'); // ─
                    }
                }

                for &pos in &all_positions {
                    let is_source = all_from.contains(&pos);
                    let is_target = all_to.contains(&pos);
                    let is_pass = pass_set.contains(&pos);
                    let in_bar = pos >= min_pos && pos <= max_pos;
                    let is_left = pos == min_pos;
                    let is_right = pos == max_pos;

                    let ch = if is_pass && !is_source && !is_target {
                        if !in_bar || (is_left && is_right) {
                            '\u{2502}' // │
                        } else {
                            '\u{253c}' // ┼
                        }
                    } else if is_source && is_target {
                        if is_left && is_right {
                            '\u{2502}'
                        } else if is_left {
                            '\u{251c}' // ├
                        } else if is_right {
                            '\u{2524}' // ┤
                        } else {
                            '\u{253c}' // ┼
                        }
                    } else if is_target && is_pass {
                        if is_left && is_right {
                            '\u{2502}'
                        } else if is_left {
                            '\u{251c}'
                        } else if is_right {
                            '\u{2524}'
                        } else {
                            '\u{253c}'
                        }
                    } else if is_source {
                        if is_left && is_right {
                            '\u{2502}'
                        } else if is_left {
                            '\u{2514}' // └
                        } else if is_right {
                            '\u{2518}' // ┘
                        } else {
                            '\u{2534}' // ┴
                        }
                    } else if is_target {
                        if is_left && is_right {
                            '\u{2502}'
                        } else if is_left {
                            '\u{250c}' // ┌
                        } else if is_right {
                            '\u{2510}' // ┐
                        } else {
                            '\u{252c}' // ┬
                        }
                    } else {
                        '\u{2500}' // ─
                    };
                    vec_set(&mut line2, pos, ch);
                }
                println!("{}", rtrim(&line2));

                // Line 3: arrows to targets + pass-through continues
                let mut line3 = make_line();
                for &to in &all_to {
                    vec_set(&mut line3, to, '\u{2193}'); // ↓
                }
                for &pos in &pass_through {
                    if !all_to.contains(&pos) {
                        vec_set(&mut line3, pos, '\u{2502}');
                    }
                }
                println!("{}", rtrim(&line3));
            }
        }
    }

    println!();
    println!("{}", summary(tasks));

    Ok(())
}

// ---------------------------------------------------------------------------
// JSON output
// ---------------------------------------------------------------------------

fn print_json(tasks: &[Task], agent: Option<&str>) -> Result<(), CliError> {
    let mut backlog = Vec::new();
    let mut ready = Vec::new();
    let mut in_progress = Vec::new();
    let mut blocked = Vec::new();
    let mut done = Vec::new();

    for t in tasks {
        match t.state {
            TaskState::Backlog => backlog.push(serde_json::json!(t.name)),
            TaskState::Ready => {
                if let Some(agent_name) = t.assigned_to.first() {
                    ready.push(serde_json::json!({"task": t.name, "assignee": agent_name}));
                } else {
                    ready.push(serde_json::json!({"task": t.name}));
                }
            }
            TaskState::InProgress => {
                if let Some(agent_name) = t.assigned_to.first() {
                    in_progress.push(serde_json::json!({"task": t.name, "assignee": agent_name}));
                } else {
                    in_progress.push(serde_json::json!({"task": t.name}));
                }
            }
            TaskState::Blocked => blocked.push(serde_json::json!(t.name)),
            TaskState::Done => done.push(serde_json::json!(t.name)),
        }
    }

    let mut output = serde_json::json!({
        "backlog": backlog,
        "ready": ready,
        "in_progress": in_progress,
        "blocked": blocked,
        "done": done,
        "plan": serde_json::Value::Null,
    });
    if let Some(name) = agent {
        output["agent"] = serde_json::json!(name);
    }

    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
