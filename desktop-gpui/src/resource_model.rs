//! Derive a process report from the sidebar's bounded sample history.
use crate::gui_process_metrics::cpu_percent;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub(super) type Key = (i64, i64);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sort {
    Cpu,
    Memory,
}

#[derive(Default)]
pub(super) struct Row {
    pub key: Key,
    pub name: String,
    pub detail: String,
    pub command: String,
    pub agent: bool,
    pub cpu: Option<f64>,
    pub bytes: f64,
    pub trend: Vec<f64>,
    pub children: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Report {
    pub cpu: Option<f64>,
    pub cpu_history: Vec<f64>,
    pub memory_history: Vec<f64>,
    pub seconds: i64,
    pub rows: Vec<Row>,
    pub count: usize,
    roots: Vec<usize>,
}

fn identity(p: &Value) -> Key {
    (
        p["pid"].as_i64().unwrap_or_default(),
        p["startedAt"].as_i64().unwrap_or_default(),
    )
}

fn agent(p: &Value) -> bool {
    let name = p["name"].as_str().unwrap_or_default().to_lowercase();
    p["chatTitle"].as_str().is_some()
        || [
            "mona",
            "codex",
            "claude",
            "opencode",
            "open-code",
            "hermes",
            "minimax",
            "mmx",
        ]
        .iter()
        .any(|tag| name.contains(tag))
}

fn processes(sample: &Value) -> &[Value] {
    sample["processes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Average over the sampling interval, independent of thread migration.
pub(super) fn core_equivalent(percent: f64, logical_cpus: usize) -> f64 {
    percent * logical_cpus as f64 / 100.
}

impl Report {
    pub fn from_samples(samples: &VecDeque<Value>) -> Self {
        let Some(last) = samples.back() else {
            return Self::default();
        };
        let mut report = Self::default();
        let latest = processes(last);
        let root = last["rootPid"].as_i64();
        let mut children = HashMap::<i64, Vec<usize>>::new();
        let mut indices = HashMap::new();
        let mut gui = None;
        for (i, p) in latest.iter().enumerate() {
            let key = identity(p);
            indices.insert(key, i);
            let name = p["name"].as_str().unwrap_or("Process");
            let title = p["chatTitle"].as_str().filter(|s| !s.trim().is_empty());
            let label = if p["role"] == "gui" {
                gui = Some(i);
                "Monitter desktop"
            } else if Some(key.0) == root {
                "Backend server"
            } else {
                if let Some(parent) = p["parentPid"].as_i64() {
                    children.entry(parent).or_default().push(i);
                }
                title.unwrap_or(name)
            };
            report.rows.push(Row {
                key,
                name: label.into(),
                detail: format!("{name} · PID {}", key.0),
                command: p["commandLine"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(240)
                    .collect(),
                agent: agent(p),
                bytes: p["residentMemoryBytes"].as_f64().unwrap_or_default(),
                ..Row::default()
            });
        }
        report.count = report.rows.len();

        // Match consecutive samples only. New processes, PID reuse and clock
        // changes must not turn a lifetime counter into an instantaneous spike.
        let mut counters: HashMap<Key, &Value> = HashMap::new();
        let mut next = HashMap::new();
        let mut previous: Option<&Value> = None;
        let mut backend = Row {
            name: "Backend & agents".into(),
            ..Row::default()
        };
        for sample in samples {
            let elapsed = previous
                .and_then(|prev| Some(sample["sampledAt"].as_f64()? - prev["sampledAt"].as_f64()?));
            let delta = |now: &Value, before: &Value| {
                cpu_percent(
                    now["cpuTimeMs"].as_f64()? - before["cpuTimeMs"].as_f64()?,
                    elapsed?,
                )
            };
            report.cpu = previous.and_then(|prev| delta(sample, prev));
            report.cpu_history.extend(report.cpu);
            report
                .memory_history
                .extend(sample["residentMemoryBytes"].as_f64());
            next.clear();
            let mut gui_cpu = Some(0.);
            for p in processes(sample) {
                let key = identity(p);
                let cpu = counters.get(&key).and_then(|prev| delta(p, *prev));
                next.insert(key, p);
                if p["role"] == "gui" {
                    gui_cpu = cpu;
                }
                if let Some(&i) = indices.get(&key) {
                    let row = &mut report.rows[i];
                    row.cpu = cpu;
                    row.trend.push(cpu.unwrap_or_default());
                }
            }
            // The authority total also covers reaped children and orphans.
            backend.cpu = report
                .cpu
                .zip(gui_cpu)
                .map(|(all, gui)| (all - gui).max(0.));
            backend.trend.push(backend.cpu.unwrap_or_default());
            std::mem::swap(&mut counters, &mut next);
            previous = Some(sample);
        }
        let timestamp = |sample: &Value| sample["sampledAt"].as_i64().unwrap_or_default();
        report.seconds = timestamp(last)
            .saturating_sub(timestamp(&samples[0]))
            .max(0)
            / 1000;
        backend.bytes = (report.memory_history.last().copied().unwrap_or_default()
            - gui.map_or(0., |i| report.rows[i].bytes))
        .max(0.);
        report.roots.extend(gui);
        let mut assigned = HashSet::new();
        assigned.extend(gui);
        for &i in root
            .and_then(|pid| children.get(&pid))
            .into_iter()
            .flatten()
        {
            let process = &report.rows[i];
            if !process.agent || !children.contains_key(&process.key.0) {
                continue;
            }
            let mut group = Row {
                agent: true,
                key: process.key,
                name: process.name.clone(),
                trend: vec![0.; samples.len()],
                ..Row::default()
            };
            let mut stack = vec![i];
            while let Some(index) = stack.pop() {
                if !assigned.insert(index) {
                    continue;
                }
                let row = &report.rows[index];
                group.children.push(index);
                group.bytes += row.bytes;
                if let Some(cpu) = row.cpu {
                    *group.cpu.get_or_insert(0.) += cpu;
                }
                for (sum, cpu) in group.trend.iter_mut().rev().zip(row.trend.iter().rev()) {
                    *sum += cpu;
                }
                if let Some(sub) = children.get(&row.key.0) {
                    stack.extend(sub);
                }
            }
            backend.children.push(report.rows.len());
            report.rows.push(group);
        }
        backend
            .children
            .extend((0..report.count).filter(|i| !assigned.contains(i)));
        if backend.children.len() > 1 {
            report.roots.push(report.rows.len());
            report.rows.push(backend);
        } else {
            report.roots.extend(backend.children);
        }
        report
    }

    pub fn visible(
        &self,
        query: &str,
        grouped: bool,
        expanded: &HashSet<Key>,
        sort: Sort,
        descending: bool,
    ) -> Vec<(usize, usize)> {
        let query = query.trim().to_lowercase();
        let mut visible = Vec::new();
        let mut pending = if grouped && query.is_empty() {
            self.roots.clone()
        } else {
            (0..self.count)
                .filter(|&i| {
                    let row = &self.rows[i];
                    query.is_empty()
                        || row.name.to_lowercase().contains(&query)
                        || row.detail.to_lowercase().contains(&query)
                })
                .collect()
        };
        let order = |a: &usize, b: &usize| {
            let (a, b) = (&self.rows[*a], &self.rows[*b]);
            let cmp = match sort {
                Sort::Cpu => match (a.cpu, b.cpu) {
                    (Some(a), Some(b)) => a.total_cmp(&b),
                    _ => {
                        return b
                            .cpu
                            .is_some()
                            .cmp(&a.cpu.is_some())
                            .then(a.key.cmp(&b.key));
                    }
                },
                Sort::Memory => a.bytes.total_cmp(&b.bytes),
            };
            (if descending { cmp.reverse() } else { cmp }).then(a.key.cmp(&b.key))
        };
        pending.sort_by(order);
        let mut stack: Vec<_> = pending.into_iter().rev().map(|i| (i, 0)).collect();
        while let Some((i, depth)) = stack.pop() {
            visible.push((i, depth));
            let row = &self.rows[i];
            if !row.children.is_empty() && expanded.contains(&row.key) {
                let mut children = row.children.clone();
                children.sort_by(order);
                stack.extend(children.into_iter().rev().map(|j| (j, depth + 1)));
            }
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cpu_is_a_share_of_the_whole_machine() {
        assert_eq!(core_equivalent(12.5, 8), 1.);
        assert_eq!(core_equivalent(50., 8), 4.);
        assert_eq!(core_equivalent(100., 12), 12.);
    }

    fn sample() -> Value {
        json!({"rootPid":2,"sampledAt":1000,"cpuTimeMs":100,"residentMemoryBytes":600,"processes":[
            {"pid":2,"startedAt":10,"parentPid":1,"cpuTimeMs":20,"residentMemoryBytes":100},
            {"pid":3,"startedAt":10,"parentPid":999,"cpuTimeMs":50,"residentMemoryBytes":200},
            {"pid":7,"startedAt":10,"parentPid":1,"role":"gui","cpuTimeMs":30,"residentMemoryBytes":300}]})
    }

    #[test]
    fn backend_and_gui_reconcile_even_with_missing_parent() {
        let mut now = sample();
        now["sampledAt"] = json!(2000);
        now["cpuTimeMs"] = json!(160);
        now["processes"][0]["cpuTimeMs"] = json!(30);
        now["processes"][1]["cpuTimeMs"] = json!(70);
        now["processes"][2]["cpuTimeMs"] = json!(60);
        let r = Report::from_samples(&[sample(), now].into());
        let [gui, backend] = r.roots[..] else {
            panic!()
        };
        assert_eq!(r.rows[backend].cpu, r.rows[gui].cpu);
        assert_eq!(
            r.rows[backend].cpu.unwrap() + r.rows[gui].cpu.unwrap(),
            r.cpu.unwrap()
        );
        assert_eq!(r.rows[backend].bytes + r.rows[gui].bytes, 600.);
        assert_eq!(r.rows[backend].children, vec![0, 1]);
    }

    #[test]
    fn first_sample_and_reused_pid_have_unknown_cpu() {
        let mut next = sample();
        assert_eq!(Report::from_samples(&[sample()].into()).cpu, None);
        next["sampledAt"] = json!(2000);
        next["processes"][1]["startedAt"] = json!(20);
        next["processes"][1]["cpuTimeMs"] = json!(12345);
        let r = Report::from_samples(&[sample(), next].into());
        assert_eq!(r.rows[1].cpu, None);
        assert_eq!(
            r.visible("", false, &HashSet::new(), Sort::Cpu, false)
                .last(),
            Some(&(1, 0))
        );
    }

    #[test]
    fn filter_finds_hidden_descendants_and_sort_works_in_both_directions() {
        let mut now = sample();
        now["processes"][1]["parentPid"] = json!(2);
        now["processes"][1]["chatTitle"] = json!("Build tests");
        now["processes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"pid":42,"parentPid":3,"name":"Worker","residentMemoryBytes":12}));
        let r = Report::from_samples(&[now].into());
        let visible = |q, group, desc| r.visible(q, group, &HashSet::new(), Sort::Memory, desc);
        assert_eq!(visible("work", true, true), vec![(3, 0)]);
        assert_eq!(visible("42", true, true), vec![(3, 0)]);
        assert_eq!(visible("", false, true)[0], (2, 0));
        assert_eq!(visible("", false, false)[0], (3, 0));
        let all = r.visible(
            "",
            true,
            &HashSet::from([(0, 0), (3, 10)]),
            Sort::Memory,
            true,
        );
        assert!(all.contains(&(3, 2)));
        assert_eq!(all.len(), 6);
    }
}
