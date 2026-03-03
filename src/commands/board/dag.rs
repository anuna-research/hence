// SPDX-License-Identifier: AGPL-3.0-or-later

//! DAG (Sugiyama-style layered layout) view of task dependencies.

use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::task::{Task, TaskState};

use super::{extract_dependencies, summary};

pub fn print(
    _file: &str,
    conclusions: &[spindle_core::conclusion::Conclusion],
    theory: &spindle_core::theory::Theory,
    tasks: &[Task],
) -> Result<(), CliError> {
    let tty = crate::tty::is_stdout_tty();
    let color = crate::color::use_color();

    let (icon_done, icon_ready, icon_ip, icon_decomposed, icon_blocked, icon_backlog) = if tty {
        (
            "\u{2713}",
            "\u{25cf}",
            "\u{25b6}",
            "\u{25c6}",
            "\u{2717}",
            "\u{25cb}",
        )
    } else {
        ("*", "o", ">", "#", "x", "-")
    };

    println!(
        "Legend: {} done  {} ready  {} in-progress  {} decomposed  {} blocked  {} backlog",
        crate::color::state(icon_done, TaskState::Done, color),
        crate::color::state(icon_ready, TaskState::Ready, color),
        crate::color::state(icon_ip, TaskState::InProgress, color),
        crate::color::state(icon_decomposed, TaskState::Decomposed, color),
        crate::color::state(icon_blocked, TaskState::Blocked, color),
        crate::color::state(icon_backlog, TaskState::Backlog, color),
    );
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
    reduce_crossings(&mut layers, &deps, &children_map, max_layer);

    // Calculate layout dimensions (use char count, not byte length, for Unicode)
    let max_node_width = all_task_names
        .iter()
        .map(|t| format_node(t, &status_map, tty).chars().count())
        .max()
        .unwrap_or(8)
        .max(8);
    let node_spacing = 3;
    let slot_width = max_node_width + node_spacing;
    let max_layer_width = layers.iter().map(|l| l.len()).max().unwrap_or(1);
    let total_width = max_layer_width * slot_width;

    // Assign positions
    let mut task_pos: HashMap<&str, (usize, usize)> = HashMap::new();
    for (layer_idx, layer_tasks) in layers.iter().enumerate() {
        for (slot, &task) in layer_tasks.iter().enumerate() {
            task_pos.insert(task, (layer_idx, slot));
        }
    }

    let task_center = |task: &str| -> usize {
        let (_, slot) = task_pos[task];
        slot * slot_width + slot_width / 2
    };

    let draw = DrawCtx { total_width, tty };

    // Draw each layer
    for layer_idx in 0..=max_layer {
        let layer_tasks = &layers[layer_idx];

        // Draw the node row
        let mut node_line = draw.make_line();
        for &task in layer_tasks {
            let node_str = format_node(task, &status_map, tty);
            let center = task_center(task);
            let start = center.saturating_sub(node_str.chars().count() / 2);
            for (i, c) in node_str.chars().enumerate() {
                draw.set(&mut node_line, start + i, c);
            }
        }
        println!(
            "{}",
            crate::color::colorize_status_icons(&draw.rtrim(&node_line), color)
        );

        // Draw edges to next layer (if not last)
        if layer_idx < max_layer {
            draw_edges(
                layer_idx,
                &layers,
                &children_map,
                &task_layer,
                &task_center,
                &draw,
            );
        }
    }

    println!();
    println!("{}", summary(tasks, color));

    Ok(())
}

// ---------------------------------------------------------------------------
// Layer computation
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Crossing reduction
// ---------------------------------------------------------------------------

fn reduce_crossings(
    layers: &mut [Vec<&str>],
    deps: &HashMap<String, Vec<String>>,
    children_map: &HashMap<&str, Vec<&str>>,
    max_layer: usize,
) {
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
                                .filter_map(|p| slot_position(p.as_str(), &parent_tasks))
                                .collect()
                        })
                        .unwrap_or_default();
                    let med = if parents.is_empty() {
                        slot_position(task, &level_tasks).unwrap_or(0.0)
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
                                .filter_map(|&ch| slot_position(ch, &child_tasks))
                                .collect()
                        })
                        .unwrap_or_default();
                    let med = if children.is_empty() {
                        slot_position(task, &level_tasks).unwrap_or(0.0)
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
}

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

fn slot_position(task: &str, layer_tasks: &[&str]) -> Option<f64> {
    layer_tasks
        .iter()
        .position(|&t| t == task)
        .map(|p| p as f64)
}

// ---------------------------------------------------------------------------
// Node formatting
// ---------------------------------------------------------------------------

fn format_node(task: &str, status_map: &HashMap<&str, &Task>, tty: bool) -> String {
    let icon = status_icon(status_map.get(task), tty);
    format!("[{icon} {task}]")
}

fn status_icon(task: Option<&&Task>, tty: bool) -> &'static str {
    if tty {
        match task.map(|t| t.state) {
            Some(TaskState::Done) => "\u{2713}",
            Some(TaskState::Ready) => "\u{25cf}",
            Some(TaskState::InProgress) => "\u{25b6}",
            Some(TaskState::Decomposed) => "\u{25c6}",
            Some(TaskState::Blocked) | Some(TaskState::UpstreamBlocked) => "\u{2717}",
            Some(TaskState::Backlog) | None => "\u{25cb}",
        }
    } else {
        match task.map(|t| t.state) {
            Some(TaskState::Done) => "*",
            Some(TaskState::Ready) => "o",
            Some(TaskState::InProgress) => ">",
            Some(TaskState::Decomposed) => "#",
            Some(TaskState::Blocked) | Some(TaskState::UpstreamBlocked) => "x",
            Some(TaskState::Backlog) | None => "-",
        }
    }
}

// ---------------------------------------------------------------------------
// Edge drawing
// ---------------------------------------------------------------------------

/// Drawing context for DAG rendering (char buffer operations).
struct DrawCtx {
    total_width: usize,
    tty: bool,
}

impl DrawCtx {
    fn make_line(&self) -> Vec<char> {
        vec![' '; self.total_width]
    }

    fn set(&self, v: &mut [char], pos: usize, ch: char) {
        if pos < v.len() {
            v[pos] = ch;
        }
    }

    fn rtrim(&self, v: &[char]) -> String {
        let s: String = v.iter().collect();
        s.trim_end().to_string()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum EdgeKind {
    Direct,
    Skip,
}

fn draw_edges(
    layer_idx: usize,
    layers: &[Vec<&str>],
    children_map: &HashMap<&str, Vec<&str>>,
    task_layer: &HashMap<&str, usize>,
    task_center: &dyn Fn(&str) -> usize,
    draw: &DrawCtx,
) {
    let layer_tasks = &layers[layer_idx];

    // Collect edges: (from_center, to_center, kind)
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
    for layer in &layers[..layer_idx] {
        for &parent in layer {
            if let Some(children) = children_map.get(parent) {
                for &child in children {
                    if task_layer.get(child) == Some(&(layer_idx + 1)) {
                        edges.push((task_center(parent), task_center(child), EdgeKind::Skip));
                    }
                }
            }
        }
    }

    // Pass-through positions (edges skipping this gap entirely)
    let mut pass_through: Vec<usize> = Vec::new();
    for layer in &layers[..=layer_idx] {
        for &parent in layer {
            if let Some(children) = children_map.get(parent) {
                for &child in children {
                    if let Some(&child_layer) = task_layer.get(child)
                        && child_layer > layer_idx + 1
                    {
                        let pos = task_center(parent);
                        if !pass_through.contains(&pos) {
                            pass_through.push(pos);
                        }
                    }
                }
            }
        }
    }

    if edges.is_empty() && pass_through.is_empty() {
        return;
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
    let all_straight = skip_from.is_empty() && edges.iter().all(|e| e.0 == e.1);

    let vert = if draw.tty { '\u{2502}' } else { '|' };
    let down = if draw.tty { '\u{2193}' } else { 'v' };

    if all_straight && pass_through.is_empty() {
        let mut line1 = draw.make_line();
        let mut line2 = draw.make_line();
        for &from in &direct_from {
            draw.set(&mut line1, from, vert);
            draw.set(&mut line2, from, down);
        }
        println!("{}", draw.rtrim(&line1));
        println!("{}", draw.rtrim(&line2));
    } else if all_straight {
        let mut line1 = draw.make_line();
        let mut line2 = draw.make_line();
        for &pos in &pass_through {
            draw.set(&mut line1, pos, vert);
            draw.set(&mut line2, pos, vert);
        }
        for &from in &direct_from {
            draw.set(&mut line1, from, vert);
            draw.set(&mut line2, from, down);
        }
        println!("{}", draw.rtrim(&line1));
        println!("{}", draw.rtrim(&line2));
    } else {
        draw_routing_bar(&all_from, &all_to, &pass_through, draw);
    }
}

fn draw_routing_bar(
    all_from: &HashSet<usize>,
    all_to: &HashSet<usize>,
    pass_through: &[usize],
    draw: &DrawCtx,
) {
    let vert = if draw.tty { '\u{2502}' } else { '|' };
    let horiz = if draw.tty { '\u{2500}' } else { '-' };
    let down = if draw.tty { '\u{2193}' } else { 'v' };

    let bar_positions: HashSet<usize> = all_from.union(all_to).copied().collect();
    let min_pos = bar_positions.iter().copied().min().unwrap_or(0);
    let max_pos = bar_positions.iter().copied().max().unwrap_or(0);

    let pass_set: HashSet<usize> = pass_through.iter().copied().collect();
    let all_positions: HashSet<usize> = bar_positions.union(&pass_set).copied().collect();

    // Line 1: vertical drops from sources + pass-through
    let mut line1 = draw.make_line();
    for &pos in all_from {
        draw.set(&mut line1, pos, vert);
    }
    for &pos in pass_through {
        draw.set(&mut line1, pos, vert);
    }
    println!("{}", draw.rtrim(&line1));

    // Line 2: horizontal routing bar with junctions
    let mut line2 = draw.make_line();
    if min_pos != max_pos {
        for pos in min_pos..=max_pos {
            draw.set(&mut line2, pos, horiz);
        }
    }

    for &pos in &all_positions {
        let is_source = all_from.contains(&pos);
        let is_target = all_to.contains(&pos);
        let is_pass = pass_set.contains(&pos);
        let in_bar = pos >= min_pos && pos <= max_pos;
        let is_left = pos == min_pos;
        let is_right = pos == max_pos;

        let ch = junction_char(
            is_source, is_target, is_pass, in_bar, is_left, is_right, draw.tty,
        );
        draw.set(&mut line2, pos, ch);
    }
    println!("{}", draw.rtrim(&line2));

    // Line 3: arrows to targets + pass-through continues
    let mut line3 = draw.make_line();
    for &to in all_to {
        draw.set(&mut line3, to, down);
    }
    for &pos in pass_through {
        if !all_to.contains(&pos) {
            draw.set(&mut line3, pos, vert);
        }
    }
    println!("{}", draw.rtrim(&line3));
}

fn junction_char(
    is_source: bool,
    is_target: bool,
    is_pass: bool,
    in_bar: bool,
    is_left: bool,
    is_right: bool,
    tty: bool,
) -> char {
    if !tty {
        // ASCII mode: use simple characters for all junctions
        if is_pass && !is_source && !is_target {
            if !in_bar || (is_left && is_right) {
                '|'
            } else {
                '+'
            }
        } else if (is_source || is_target || is_pass) && !(is_left && is_right) {
            '+'
        } else if is_left && is_right {
            '|'
        } else {
            '-'
        }
    } else if is_pass && !is_source && !is_target {
        if !in_bar || (is_left && is_right) {
            '\u{2502}' // │
        } else {
            '\u{253c}' // ┼
        }
    } else if is_target && (is_source || is_pass) {
        if is_left && is_right {
            '\u{2502}'
        } else if is_left {
            '\u{251c}' // ├
        } else if is_right {
            '\u{2524}' // ┤
        } else {
            '\u{253c}' // ┼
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
    }
}
