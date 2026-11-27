//! Strict, identity-fenced Linux inspection for idle runtime retirement.
use super::RetirementLaunch;
use std::{collections::HashSet, fs, io, path::Path};

#[derive(Debug, PartialEq, Eq)]
struct Identity {
    start: i64,
    parent: i32,
    state: char,
}

fn stat(pid: i32) -> Result<Option<Identity>, String> {
    if pid <= 0 {
        return Err("Invalid process ID.".into());
    }
    let text = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Could not inspect process {pid}: {e}")),
    };
    let parse = || -> Option<Identity> {
        let left = text.find('(')?;
        let right = text.rfind(')')?;
        if text[..left].trim().parse::<i32>().ok()? != pid || right <= left {
            return None;
        }
        let fields: Vec<_> = text[right + 1..].split_whitespace().collect();
        let state = fields.first()?.chars().next()?;
        let parent = fields.get(1)?.parse().ok()?;
        // Kernel starttime is an exact clock-tick identity, not a rounded wall time.
        let start = fields.get(19)?.parse::<i64>().ok()?;
        Some(Identity {
            start,
            parent,
            state,
        })
    };
    let identity = parse().ok_or_else(|| format!("Could not parse process identity {pid}."))?;
    Ok((!matches!(identity.state, 'Z' | 'X' | 'x')).then_some(identity))
}

pub(crate) fn retirement_process_identity_alive(pid: i32, started_at: i64) -> Result<bool, String> {
    Ok(stat(pid)?.is_some_and(|s| s.start == started_at))
}

fn children(pid: i32) -> Result<Vec<i32>, String> {
    let task_dir = format!("/proc/{pid}/task");
    let entries = fs::read_dir(&task_dir)
        .map_err(|e| format!("Could not list threads for process {pid}: {e}"))?;
    let mut children = Vec::new();
    let mut saw_thread = false;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("Could not inspect threads for process {pid}: {e}"))?;
        let name = entry.file_name();
        let tid = name
            .to_str()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("Invalid thread entry for process {pid}."))?;
        saw_thread = true;
        // children is per-thread, not per-process. A disappearing thread means
        // its child list may have been missed; refuse this snapshot.
        let list = fs::read_to_string(format!("{task_dir}/{tid}/children"))
            .map_err(|e| format!("Could not list children of thread {tid}: {e}"))?;
        for child in list.split_whitespace() {
            children.push(
                child
                    .parse::<i32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("Invalid child of thread {tid}."))?,
            );
        }
    }
    if !saw_thread {
        return Err(format!("Could not verify threads for process {pid}."));
    }
    Ok(children)
}

fn verify_parent(
    pid: i32,
    identity: &Identity,
    expected_parent: Option<i32>,
) -> Result<(), String> {
    if expected_parent.is_some_and(|parent| identity.parent != parent) {
        return Err(format!(
            "Process {pid} changed parent during retirement inspection."
        ));
    }
    Ok(())
}

pub(crate) fn retirement_process_tree(root: i32) -> Result<Vec<(i32, i64)>, String> {
    let mut pending = vec![(root, None)];
    let mut visited = HashSet::new();
    let mut identities = Vec::new();
    while let Some((pid, expected_parent)) = pending.pop() {
        if !visited.insert(pid) {
            return Err(format!(
                "Process {pid} appeared twice during retirement inspection."
            ));
        }
        let Some(identity) = stat(pid)? else {
            if pid == root {
                return Err("Could not verify the idle runtime's root process ownership.".into());
            }
            continue;
        };
        verify_parent(pid, &identity, expected_parent)?;
        let descendants = match children(pid) {
            Ok(children) => children,
            Err(e) => {
                // A completely exited descendant cannot do work. A live or
                // reused PID, or an inspection error, must pin retirement.
                if pid != root && stat(pid)?.is_none() {
                    continue;
                }
                return Err(e);
            }
        };
        if !retirement_process_identity_alive(pid, identity.start)? {
            return Err(format!(
                "Process {pid} changed during retirement inspection."
            ));
        }
        identities.push((pid, identity.start, expected_parent));
        pending.extend(descendants.into_iter().map(|child| (child, Some(pid))));
    }
    // Fence the whole walk, including ancestors examined before descendants.
    for &(pid, start, parent) in &identities {
        let Some(identity) = stat(pid)? else {
            return Err(format!(
                "Process {pid} changed during retirement inspection."
            ));
        };
        if identity.start != start {
            return Err(format!(
                "Process {pid} changed during retirement inspection."
            ));
        }
        verify_parent(pid, &identity, parent)?;
    }
    Ok(identities
        .into_iter()
        .map(|(pid, start, _)| (pid, start))
        .collect())
}

pub(crate) fn retirement_launch(pid: i32, started_at: i64) -> Option<RetirementLaunch> {
    let identity = stat(pid).ok()??;
    if identity.start != started_at {
        return None;
    }
    let executable = fs::read_link(format!("/proc/{pid}/exe"))
        .ok()?
        .into_os_string()
        .into_string()
        .ok()?;
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    if bytes.is_empty() || bytes.last() != Some(&0) {
        return None;
    }
    let arguments = bytes[..bytes.len() - 1]
        .split(|b| *b == 0)
        .map(|s| std::str::from_utf8(s).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if arguments.is_empty() || arguments[0].is_empty() {
        return None;
    }
    // Re-read both executable and arguments: exec can preserve PID/starttime.
    if fs::read_link(format!("/proc/{pid}/exe")).ok()?.as_os_str()
        != Path::new(&executable).as_os_str()
        || fs::read(format!("/proc/{pid}/cmdline")).ok()? != bytes
    {
        return None;
    }
    let after = stat(pid).ok()??;
    if after.start != started_at || after.parent != identity.parent {
        return None;
    }
    Some(RetirementLaunch {
        parent_pid: identity.parent,
        executable,
        arguments,
    })
}

pub(crate) fn retirement_runtime_path(pid: i32, started_at: i64) -> Option<Vec<String>> {
    if !retirement_process_identity_alive(pid, started_at).ok()? {
        return None;
    }
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let value = bytes
        .split(|b| *b == 0)
        .find_map(|entry| entry.strip_prefix(b"PATH="))?;
    let path = std::str::from_utf8(value)
        .ok()?
        .split(':')
        .filter(|part| part.starts_with('/'))
        .map(str::to_owned)
        .collect();
    if !retirement_process_identity_alive(pid, started_at).ok()? {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    #[test]
    fn discovers_descendant_and_fences_launch_identity() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 30 & wait"])
            .spawn()
            .unwrap();
        let pid = child.id() as i32;
        let deadline = Instant::now() + Duration::from_secs(3);
        let tree = loop {
            let tree = retirement_process_tree(pid).unwrap();
            if tree.len() >= 2 || Instant::now() >= deadline {
                break tree;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let root = tree.iter().find(|(p, _)| *p == pid).copied().unwrap();
        let launch = retirement_launch(root.0, root.1).unwrap();
        let valid = retirement_process_identity_alive(root.0, root.1).unwrap();
        let mismatch = retirement_process_identity_alive(root.0, root.1 + 1).unwrap();
        let mismatch_launch = retirement_launch(root.0, root.1 + 1).is_none();
        for &(descendant, _) in tree.iter().filter(|(p, _)| *p != pid) {
            unsafe {
                libc::kill(descendant, libc::SIGKILL);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(tree.len() >= 2, "child's descendant must be discovered");
        assert!(valid && !mismatch && mismatch_launch);
        assert_eq!(launch.arguments[0], "/bin/sh");
    }

    #[test]
    fn rejects_child_with_unexpected_parent() {
        let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        let identity = stat(pid).unwrap().unwrap();
        let parent = std::process::id() as i32;
        let correct = verify_parent(pid, &identity, Some(parent)).is_ok();
        let mismatch = verify_parent(pid, &identity, Some(parent + 1)).is_err();
        let _ = child.kill();
        let _ = child.wait();
        assert!(correct && mismatch);
    }

    #[test]
    fn ignores_zombie_and_gone_processes() {
        let mut child = Command::new("/bin/true").spawn().unwrap();
        let pid = child.id() as i32;
        let deadline = Instant::now() + Duration::from_secs(3);
        while stat(pid).unwrap().is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let zombie = stat(pid).unwrap().is_none();
        let tree_rejected = retirement_process_tree(pid).is_err();
        child.wait().unwrap();
        assert!(zombie && tree_rejected);
        assert!(!retirement_process_identity_alive(pid, 0).unwrap());
    }

    #[test]
    fn finds_children_spawned_by_non_leader_thread() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (release, done) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
            tx.send(child.id() as i32).unwrap();
            done.recv().unwrap();
            let _ = child.kill();
            let _ = child.wait();
        });
        let pid = rx.recv().unwrap();
        let found = children(std::process::id() as i32).unwrap().contains(&pid);
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(found);
    }
}
