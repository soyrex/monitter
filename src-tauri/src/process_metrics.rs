use serde::Serialize;

// Count logical CPUs on the sampling host, never on a remote display.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn logical_cpu_count() -> usize {
    let count = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    if count > 0 { count as usize } else { std::thread::available_parallelism().map_or(1, usize::from) }
}

#[cfg(target_os = "macos")]
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetricsSample {
    pub logical_cpu_count: usize,
    pub cpu_time_ms: u64,
    pub resident_memory_bytes: u64,
    pub sampled_at: i64,
    pub root_pid: libc::pid_t,
    pub processes: Vec<ProcessMetricsProcess>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetricsProcess {
    pub pid: libc::pid_t,
    pub parent_pid: libc::pid_t,
    pub name: String,
    pub command_line: String,
    pub started_at: i64,
    pub cpu_time_ms: u64,
    pub resident_memory_bytes: u64,
    /// Running task title when this process is the task's owned harness root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_title: Option<String>,
}

/// Process identities used to fence idle retirement, without reading command
/// arguments or environments. A child which appeared after the provider's
/// handshake may be a live background tool and must not be killed by GC.
/// Unlike the UI's best-effort sample, incomplete inspection fails closed.
#[cfg(target_os = "macos")]
pub(crate) fn retirement_process_tree(
    root: libc::pid_t,
) -> Result<Vec<(libc::pid_t, i64)>, String> {
    let capacity = process_list_capacity()?;
    let mut pending = vec![root];
    let mut visited = HashSet::new();
    let mut identities = Vec::new();
    while let Some(pid) = pending.pop() {
        if !visited.insert(pid) {
            continue;
        }
        let Some(started_at) = retirement_live_identity(pid)? else {
            // Darwin returns ESRCH for unreaped exited children as well as
            // children which disappeared during the walk. Neither can run
            // work. Keep a missing root conservative: its ownership cannot
            // establish the descendant tree any longer.
            if pid == root {
                return Err("Could not verify the idle runtime's root process ownership.".into());
            }
            continue;
        };
        identities.push((pid, started_at));
        pending.extend(child_pids(pid, capacity)?);
    }
    Ok(identities)
}

/// Checks that a previously captured `(pid, started_at)` still identifies the
/// same process. A PID alone is never safe to signal because macOS may have
/// reused it for an unrelated process after a provider helper exited.
#[cfg(target_os = "macos")]
pub(crate) fn retirement_process_identity_alive(
    pid: libc::pid_t,
    started_at: i64,
) -> Result<bool, String> {
    Ok(retirement_live_identity(pid)?.is_some_and(|current| current == started_at))
}

/// Strict BSD identity read for retirement. `kill(pid, 0)` also succeeds for
/// zombies, so it cannot distinguish a vanished process from an unreaped exit.
/// Only Darwin's explicit ESRCH/SZOMB result counts as gone; permission errors,
/// short reads and all other failures continue to pin the runtime.
#[cfg(target_os = "macos")]
fn retirement_live_identity(pid: libc::pid_t) -> Result<Option<i64>, String> {
    let mut info = unsafe { std::mem::zeroed::<libc::proc_bsdinfo>() };
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>())
        .map_err(|_| "Process identity size is unavailable.")?;
    let read = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0,
            (&mut info as *mut libc::proc_bsdinfo).cast(), size)
    };
    if read != size {
        if read == 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            return Ok(None);
        }
        return Err(format!("Could not verify idle runtime process identity {pid}."));
    }
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    Ok(Some(info.pbi_start_tvsec.saturating_mul(1_000)
        .saturating_add(info.pbi_start_tvusec / 1_000).min(i64::MAX as u64) as i64))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn retirement_process_identity_alive(
    _pid: libc::pid_t,
    _started_at: i64,
) -> Result<bool, String> {
    Err("Idle runtime process ownership inspection is unavailable on this platform.".into())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn retirement_process_tree(
    _root: libc::pid_t,
) -> Result<Vec<(libc::pid_t, i64)>, String> {
    Err("Idle runtime process ownership inspection is unavailable on this platform.".into())
}

#[cfg(target_os = "macos")]
fn process_list_capacity() -> Result<usize, String> {
    let estimate = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if estimate <= 0 {
        return Err("Could not list processes for Monitter metrics.".into());
    }
    Ok((estimate as usize).saturating_add(64))
}

#[cfg(target_os = "macos")]
fn child_pids(parent: libc::pid_t, initial_capacity: usize) -> Result<Vec<libc::pid_t>, String> {
    let mut capacity = initial_capacity.max(64);
    for _ in 0..3 {
        let mut pids = vec![0; capacity];
        let buffer_bytes = capacity
            .checked_mul(std::mem::size_of::<libc::pid_t>())
            .and_then(|bytes| libc::c_int::try_from(bytes).ok())
            .ok_or("The process list is too large to sample.")?;
        let count =
            unsafe { libc::proc_listchildpids(parent, pids.as_mut_ptr().cast(), buffer_bytes) };
        if count < 0 {
            return Err(format!("Could not list child processes for PID {parent}."));
        }
        let count = count as usize;
        if count < capacity {
            pids.truncate(count);
            pids.retain(|pid| *pid > 0);
            return Ok(pids);
        }
        capacity = capacity.saturating_mul(2);
    }
    Err(format!(
        "The child process list for PID {parent} changed too quickly to sample."
    ))
}

#[cfg(target_os = "macos")]
fn process_tree_pids(root: libc::pid_t) -> Result<Vec<libc::pid_t>, String> {
    let capacity = process_list_capacity()?;
    let mut tree = Vec::new();
    let mut pending = vec![root];
    let mut visited = HashSet::new();
    while let Some(pid) = pending.pop() {
        if !visited.insert(pid) {
            continue;
        }
        tree.push(pid);
        match child_pids(pid, capacity) {
            Ok(descendants) => pending.extend(descendants),
            // A descendant can disappear while the tree is being walked.
            Err(_) if pid != root => {}
            Err(reason) => return Err(reason),
        }
    }
    Ok(tree)
}

#[cfg(target_os = "macos")]
fn process_identity(pid: libc::pid_t) -> Option<(libc::pid_t, String, i64)> {
    let mut info = unsafe { std::mem::zeroed::<libc::proc_bsdinfo>() };
    let size = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if read != size || info.pbi_status == libc::SZOMB {
        return None;
    }
    let bytes = info
        .pbi_name
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as u8)
        .collect::<Vec<_>>();
    let fallback = info
        .pbi_comm
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as u8)
        .collect::<Vec<_>>();
    let name = String::from_utf8_lossy(if bytes.is_empty() { &fallback } else { &bytes })
        .trim()
        .to_string();
    let started_at = info
        .pbi_start_tvsec
        .saturating_mul(1_000)
        .saturating_add(info.pbi_start_tvusec / 1_000)
        .min(i64::MAX as u64) as i64;
    Some((info.pbi_ppid as libc::pid_t, name, started_at))
}

#[cfg(target_os = "macos")]
fn process_usage(pid: libc::pid_t) -> Option<(u64, u64, u64)> {
    let mut info = unsafe { std::mem::zeroed::<libc::rusage_info_v2>() };
    let status = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V2,
            (&mut info as *mut libc::rusage_info_v2).cast::<libc::rusage_info_t>(),
        )
    };
    if status != 0 {
        return None;
    }
    // Darwin reports these CPU counters in nanoseconds. Child counters cover
    // already-reaped descendants; live descendants are sampled separately.
    let own_cpu_time_ns = info.ri_user_time.saturating_add(info.ri_system_time);
    let tree_cpu_time_ns = own_cpu_time_ns
        .saturating_add(info.ri_child_user_time)
        .saturating_add(info.ri_child_system_time);
    Some((own_cpu_time_ns, tree_cpu_time_ns, info.ri_resident_size))
}

#[cfg(target_os = "macos")]
pub fn sample() -> Result<ProcessMetricsSample, String> {
    let root = unsafe { libc::getpid() };
    let mut cpu_time_ns = 0_u64;
    let mut resident_memory_bytes = 0_u64;
    let mut processes = Vec::new();
    for pid in process_tree_pids(root)? {
        // Processes can exit between discovery and sampling. Their CPU usage
        // moves into the parent's child counters once reaped, so skipping a
        // vanished PID is safer than failing the whole widget.
        if let Some((own_cpu, tree_cpu, memory)) = process_usage(pid) {
            cpu_time_ns = cpu_time_ns.saturating_add(tree_cpu);
            // Exited, unreaped processes can still return their last rusage
            // resident size. Keep cumulative CPU for delta continuity, but
            // count memory and live-process rows only after identity validation.
            let Some((parent_pid, name, started_at)) = process_identity(pid) else {
                if pid == root {
                    return Err("Could not read Monitter process identity.".into());
                }
                continue;
            };
            resident_memory_bytes = resident_memory_bytes.saturating_add(memory);
            let command_line = process_command_line(pid).unwrap_or_else(|| name.clone());
            processes.push(ProcessMetricsProcess {
                pid,
                parent_pid,
                name,
                command_line,
                started_at,
                cpu_time_ms: own_cpu / 1_000_000,
                resident_memory_bytes: memory,
                chat_title: None,
            });
        } else if pid == root {
            return Err("Could not read Monitter process metrics.".into());
        }
    }

    Ok(ProcessMetricsSample {
        logical_cpu_count: logical_cpu_count(),
        cpu_time_ms: cpu_time_ns / 1_000_000,
        resident_memory_bytes,
        sampled_at: crate::model::now(),
        root_pid: root,
        processes,
    })
}

#[cfg(target_os = "macos")]
fn process_command_args(pid: libc::pid_t) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0usize;
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || size <= std::mem::size_of::<libc::c_int>() { return None; }
    let mut bytes = vec![0u8; size];
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || size <= std::mem::size_of::<libc::c_int>() { return None; }
    bytes.truncate(size);
    let argc = i32::from_ne_bytes(bytes[..4].try_into().ok()?).max(0) as usize;
    let mut offset = 4;
    while offset < bytes.len() && bytes[offset] != 0 { offset += 1; }
    while offset < bytes.len() && bytes[offset] == 0 { offset += 1; }
    let mut args = Vec::new();
    for _ in 0..argc {
        if offset >= bytes.len() { break; }
        let end = bytes[offset..].iter().position(|byte| *byte == 0).map(|index| offset + index).unwrap_or(bytes.len());
        // Preserve argument boundaries and whitespace for ownership matching.
        // Lossy decoding could collapse two different launch specifications.
        let value = std::str::from_utf8(&bytes[offset..end]).ok()?.to_owned();
        args.push(value);
        offset = end.saturating_add(1);
    }
    (!args.is_empty() && args.len() == argc).then_some(args)
}

#[cfg(target_os = "macos")]
pub(crate) fn retirement_runtime_path(pid: libc::pid_t, started_at: i64) -> Option<Vec<String>> {
    if retirement_live_identity(pid).ok().flatten()? != started_at { return None; }
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0usize;
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || size <= std::mem::size_of::<libc::c_int>() { return None; }
    let mut bytes = vec![0u8; size];
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || size <= std::mem::size_of::<libc::c_int>() { return None; }
    bytes.truncate(size);
    let argc = i32::from_ne_bytes(bytes[..4].try_into().ok()?).max(0) as usize;
    let mut offset = 4;
    while offset < bytes.len() && bytes[offset] != 0 { offset += 1; }
    while offset < bytes.len() && bytes[offset] == 0 { offset += 1; }
    for _ in 0..argc {
        let end = bytes.get(offset..)?.iter().position(|byte| *byte == 0)?;
        offset += end + 1;
    }
    let value = bytes.get(offset..)?.split(|byte| *byte == 0)
        .find_map(|entry| entry.strip_prefix(b"PATH="))?;
    let path = std::str::from_utf8(value).ok()?.split(':').filter(|part| part.starts_with('/')).map(str::to_owned).collect();
    if retirement_live_identity(pid).ok().flatten()? != started_at { return None; }
    Some(path)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn retirement_runtime_path(_pid: libc::pid_t, _started_at: i64) -> Option<Vec<String>> { None }

#[cfg(target_os = "macos")]
fn process_command_line(pid: libc::pid_t) -> Option<String> {
    process_command_args(pid).map(|args| args.join(" "))
}

/// Private ownership evidence. Never serialize this: arguments can contain
/// credentials. Recheck the process identity after inspecting its executable.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct RetirementLaunch {
    pub parent_pid: libc::pid_t,
    pub executable: String,
    pub arguments: Vec<String>,
}

#[cfg(target_os = "macos")]
pub(crate) fn retirement_launch(pid: libc::pid_t, started_at: i64) -> Option<RetirementLaunch> {
    let (parent_pid, _, current) = process_identity(pid)?;
    if current != started_at { return None; }
    let mut path = [0_u8; 4096];
    let count = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    if count <= 0 { return None; }
    let end = path.iter().position(|byte| *byte == 0)?;
    let executable = std::str::from_utf8(&path[..end]).ok()?.to_owned();
    let arguments = process_command_args(pid)?;
    if retirement_live_identity(pid).ok().flatten()? != started_at { return None; }
    Some(RetirementLaunch { parent_pid, executable, arguments })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn retirement_launch(_pid: libc::pid_t, _started_at: i64) -> Option<RetirementLaunch> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn sample() -> Result<ProcessMetricsSample, String> {
    Err("Monitter process metrics are currently available on macOS and Linux only.".into())
}

#[cfg(target_os = "linux")]
#[path = "linux_retirement.rs"]
mod linux_retirement;
#[cfg(target_os = "linux")]
pub(crate) use linux_retirement::{retirement_launch, retirement_process_identity_alive,
    retirement_process_tree, retirement_runtime_path};

#[cfg(target_os = "linux")]
#[path = "linux_process.rs"]
mod linux_process;

#[cfg(target_os = "linux")]
pub fn sample() -> Result<ProcessMetricsSample, String> {
    let root = std::process::id() as libc::pid_t;
    let (cpu_time_ms, rows) = linux_process::sample_tree(root)?;
    let processes: Vec<_> = rows.into_iter().map(|p| ProcessMetricsProcess {
        pid: p.pid, parent_pid: p.parent_pid, name: p.name,
        command_line: p.command_line, started_at: p.started_at,
        cpu_time_ms: p.cpu_time_ms, resident_memory_bytes: p.resident_memory_bytes,
        chat_title: None,
    }).collect();
    Ok(ProcessMetricsSample {
        logical_cpu_count: logical_cpu_count(),
        cpu_time_ms,
        resident_memory_bytes: processes.iter().fold(0_u64, |sum, p| sum.saturating_add(p.resident_memory_bytes)),
        sampled_at: crate::model::now(), root_pid: root, processes,
    })
}

#[cfg(test)]
mod tests {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn samples_the_process_tree() {
        let sample = super::sample().expect("process metrics should be readable");
        assert!(sample.sampled_at > 0);
        assert!(sample.logical_cpu_count > 0);
        assert!(sample.resident_memory_bytes > 0);
        assert_eq!(sample.processes[0].pid, sample.root_pid);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn excludes_unreaped_exited_processes_from_memory() {
        let mut child = std::process::Command::new("/usr/bin/true")
            .spawn().expect("spawn exited child fixture");
        let pid = child.id() as libc::pid_t;
        // Observe exit without wait()/try_wait(), which would reap the child.
        let mut exited = false;
        for _ in 0..100 {
            let mut info = unsafe { std::mem::zeroed::<libc::proc_bsdinfo>() };
            let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
            let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0,
                (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
            if read != size || info.pbi_status == libc::SZOMB {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let sample = super::sample().expect("sample process tree");
        let _ = child.wait();
        assert!(exited, "child should have exited before sampling");
        assert!(!sample.processes.iter().any(|process| process.pid == pid));
        assert_eq!(sample.resident_memory_bytes,
            sample.processes.iter().map(|process| process.resident_memory_bytes).sum::<u64>());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn discovers_spawned_child_processes() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("2")
            .spawn()
            .expect("spawn child fixture");
        let root = unsafe { libc::getpid() };
        let tree = super::process_tree_pids(root).expect("discover process tree");
        assert!(tree.contains(&(child.id() as libc::pid_t)));
        let sample = super::sample().expect("sample process tree");
        assert!(sample
            .processes
            .iter()
            .any(|process| process.pid == child.id() as libc::pid_t));
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(target_os="macos")]
pub(crate) fn work_log_process_started_at(pid:libc::pid_t)->Option<i64>{retirement_live_identity(pid).ok().flatten()}
#[cfg(not(target_os="macos"))]
pub(crate) fn work_log_process_started_at(_pid:libc::pid_t)->Option<i64>{None}
