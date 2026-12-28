use crate::{model::Host, runner};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(8);
const STATUS_LIMIT: usize = 1024 * 1024;
const DIFF_LIMIT: usize = 512 * 1024;
// Whole combined SSH refresh: larger than every per-command limit together.
const BATCH_LIMIT: usize = 16 * 1024 * 1024;
const TOPLEVEL_ARGS: &[&str] = &["rev-parse", "--show-toplevel"];
const STATUS_ARGS: &[&str] = &[
    "status",
    "--porcelain=v1",
    "-z",
    "--branch",
    "--renames",
    "--untracked-files=all",
];
const GIT_DIR_ARGS: &[&str] = &["rev-parse", "--git-dir", "--git-common-dir"];
const UNSTAGED_STATS_ARGS: &[&str] = &[
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--numstat",
    "-z",
    "--find-renames",
    "--",
];
const STAGED_STATS_ARGS: &[&str] = &[
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--numstat",
    "-z",
    "--find-renames",
    "--cached",
    "--",
];
const FILE_LIMIT: usize = 2_000;
const MARKER_WAIT: Duration = Duration::from_secs(5 * 60);

// A task can be represented by more than one Monitter chat. Keep a negative
// result by host/folder so changing between those chats does not wake SSH or
// start Git again. A project/window reload deliberately starts a fresh app
// process and therefore a fresh check.
static SILENT_PROBES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLineStats {
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    pub path: String,
    pub original_path: Option<String>,
    pub index_status: String,
    pub worktree_status: String,
    pub untracked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged_stats: Option<GitLineStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unstaged_stats: Option<GitLineStats>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub repository: bool,
    pub root: Option<String>,
    pub branch: Option<String>,
    pub worktree: bool,
    pub files: Vec<GitFileStatus>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub repository: bool,
    pub path: Option<String>,
    pub scope: Option<String>,
    pub text: String,
    pub truncated: bool,
    pub binary: bool,
    pub context_lines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffScope {
    Staged,
    Unstaged,
    Untracked,
}

impl DiffScope {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "staged" => Ok(Self::Staged),
            "unstaged" => Ok(Self::Unstaged),
            "untracked" => Ok(Self::Untracked),
            _ => Err("Git diff scope must be staged, unstaged, or untracked.".into()),
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Unstaged => "unstaged",
            Self::Untracked => "untracked",
        }
    }
}

struct Output {
    status: Option<std::process::ExitStatus>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
}

pub fn status(host: &Host, cwd: &str) -> Result<GitStatus, String> {
    read_status(&mut Git::fetch(host, cwd, false, false))
}

fn read_status(git: &mut Git) -> Result<GitStatus, String> {
    let Some(root) = git.repository_root()? else {
        return Ok(absent_status());
    };
    let output = git.run(None, STATUS_ARGS, STATUS_LIMIT)?;
    if output.status.is_none() {
        return Err("Git status timed out.".into());
    }
    if !output.status.is_some_and(|status| status.success()) {
        return Err(command_error("Git status failed", &output.stderr));
    }
    let (branch, mut files) = parse_status(&output.stdout);
    let worktree = git.is_linked_worktree()?;
    let truncated = output.truncated || files.len() > FILE_LIMIT;
    files.truncate(FILE_LIMIT);
    Ok(GitStatus {
        repository: true,
        root: Some(root),
        branch,
        worktree,
        files,
        truncated,
    })
}

/// Explicit changes-pane request; routine discovery/footer status stays cheap.
pub fn status_with_stats(host: &Host, cwd: &str) -> Result<GitStatus, String> {
    let mut git = Git::fetch(host, cwd, false, true);
    let mut status = read_status(&mut git)?;
    add_stats(&mut git, &mut status)?;
    Ok(status)
}

fn add_stats(git: &mut Git, status: &mut GitStatus) -> Result<(), String> {
    if !status.repository || status.files.is_empty() {
        return Ok(());
    }
    let root = status.root.clone().unwrap_or_else(|| git.cwd.into());
    for staged in [true, false] {
        if !status.files.iter().any(|file| {
            !file.untracked && if staged {
                file.index_status != " " && file.index_status != "?"
            } else {
                file.worktree_status != " " && file.worktree_status != "?"
            }
        }) { continue; }
        let args = if staged { STAGED_STATS_ARGS } else { UNSTAGED_STATS_ARGS };
        let output = git.run(Some(&root), args, STATUS_LIMIT)?;
        if !output.status.is_some_and(|value| value.success()) {
            return Err(command_error("Git change statistics failed", &output.stderr));
        }
        // A bounded/incomplete record is never interpreted as a zero count.
        let stats = parse_numstat(&output.stdout);
        status.truncated |= output.truncated;
        for file in &mut status.files {
            if staged { file.staged_stats = stats.get(&file.path).cloned(); }
            else { file.unstaged_stats = stats.get(&file.path).cloned(); }
        }
    }
    Ok(())
}

// With -z a rename has an empty path followed by old\0new\0. Split only
// the first two tabs: ordinary filenames themselves can contain tabs/newlines.
fn parse_numstat(raw: &[u8]) -> HashMap<String, GitLineStats> {
    let mut fields = raw.split(|byte| *byte == 0);
    let mut result = HashMap::new();
    while let Some(record) = fields.next() {
        let mut columns = record.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(deleted), Some(path)) = (columns.next(), columns.next(), columns.next()) else { continue; };
        let path = if path.is_empty() {
            let (Some(_old), Some(new)) = (fields.next(), fields.next()) else { break; };
            new
        } else { path };
        if path.is_empty() { continue; }
        let count = |bytes: &[u8]| std::str::from_utf8(bytes).ok()?.parse::<u64>().ok();
        let (additions, deletions) = if added == b"-" && deleted == b"-" {
            (None, None)
        } else {
            let (Some(a), Some(d)) = (count(added), count(deleted)) else { continue; };
            (Some(a), Some(d))
        };
        // Ignore a final record without its NUL terminator after output capping.
        if !raw.ends_with(&[0]) && fields.clone().next().is_none() { break; }
        result.insert(String::from_utf8_lossy(path).into_owned(), GitLineStats { additions, deletions });
    }
    result
}

/// The UI uses this entry point for discovery. Missing markers and probe
/// failures are intentionally represented as an absent repository: Git is an
/// optional pane and an unavailable host must not turn into a repeating error.
pub fn detect_status(host: &Host, cwd: &str, session: &str) -> GitStatus {
    detect(host, cwd, session, false)
}

/// Discovery plus line statistics in one request, so an SSH refresh needs one
/// connection. Failed statistics leave the plain status in place.
pub fn detect_status_with_stats(host: &Host, cwd: &str, session: &str) -> GitStatus {
    detect(host, cwd, session, true)
}

fn detect(host: &Host, cwd: &str, session: &str, stats: bool) -> GitStatus {
    let key = probe_key(host, cwd, session);
    if silent_probes()
        .lock()
        .is_ok_and(|entries| entries.contains(&key))
    {
        return absent_status();
    }
    let mut git = Git::fetch(host, cwd, true, stats);
    let marker = match git.marker {
        Some(found) => Ok(found),
        None => has_marker(host, cwd),
    };
    match marker {
        Ok(false) => {
            remember_silent(&key);
            absent_status()
        }
        Ok(true) => match read_status(&mut git) {
            Ok(status) if stats => {
                let mut counted = status.clone();
                match add_stats(&mut git, &mut counted) {
                    Ok(()) => counted,
                    Err(_) => status,
                }
            }
            Ok(status) => status,
            Err(_) => {
                remember_silent(&key);
                absent_status()
            }
        },
        Err(_) => {
            remember_silent(&key);
            absent_status()
        }
    }
}

/// Wait once, without invoking Git, for a `.git` marker to be created. Local
/// folders use filesystem metadata checks; SSH keeps one lightweight shell
/// session alive instead of reconnecting on a poll interval.
pub fn wait_for_marker(host: &Host, cwd: &str, session: &str) -> Result<String, String> {
    // A failed Git probe can still have a `.git` entry (for example a broken
    // remote worktree). That is not a creation event and must never re-arm a
    // probe loop.
    if has_marker(host, cwd)? {
        return Ok("already-present".into());
    }
    let found = if host.kind == "local" {
        wait_local_for_marker(cwd)
    } else if host.kind == "ssh" {
        wait_remote_for_marker(host, cwd)
    } else {
        Err("Host kind must be local or ssh.".into())
    }?;
    if found {
        if let Ok(mut entries) = silent_probes().lock() {
            entries.remove(&probe_key(host, cwd, session));
        }
    }
    Ok(if found { "found" } else { "timeout" }.into())
}

fn absent_status() -> GitStatus {
    GitStatus {
        repository: false,
        root: None,
        branch: None,
        worktree: false,
        files: vec![],
        truncated: false,
    }
}

fn silent_probes() -> &'static Mutex<HashSet<String>> {
    SILENT_PROBES.get_or_init(|| Mutex::new(HashSet::new()))
}

fn remember_silent(key: &str) {
    if let Ok(mut entries) = silent_probes().lock() {
        entries.insert(key.into());
    }
}

fn probe_key(host: &Host, cwd: &str, session: &str) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        host.kind, host.address, host.user, host.port, cwd, session
    )
}

fn marker_paths(cwd: &str) -> Vec<PathBuf> {
    let mut paths = vec![];
    let mut current = PathBuf::from(cwd);
    loop {
        paths.push(current.join(".git"));
        if !current.pop() {
            break;
        }
    }
    paths
}

fn local_has_marker(cwd: &str) -> bool {
    marker_paths(cwd)
        .iter()
        .any(|path| fs::symlink_metadata(path).is_ok())
}

fn marker_tests(cwd: &str) -> String {
    marker_paths(cwd)
        .iter()
        .map(|path| {
            format!(
                "[ -e {} ] && exit 0",
                runner::remote_path(&path.to_string_lossy())
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn has_marker(host: &Host, cwd: &str) -> Result<bool, String> {
    if cwd.trim().is_empty() {
        return Ok(false);
    }
    if host.kind == "local" {
        return Ok(local_has_marker(cwd));
    }
    if host.kind != "ssh" {
        return Err("Host kind must be local or ssh.".into());
    }
    let tests = marker_tests(cwd);
    let mut command = Command::new("ssh");
    runner::add_ssh_options(&mut command, host);
    command
        .arg(runner::ssh_target(host)?)
        .arg(format!("{tests}; exit 1"));
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Could not check the task folder.".to_string())?;
    Ok(status.success())
}

fn wait_local_for_marker(cwd: &str) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        return wait_local_for_marker_kqueue(cwd);
    }
    #[cfg(not(target_os = "macos"))]
    {
        return wait_local_for_marker_poll(cwd);
    }
}

#[cfg(target_os = "macos")]
fn wait_local_for_marker_kqueue(cwd: &str) -> Result<bool, String> {
    use std::os::fd::AsRawFd;
    let mut directories = vec![];
    let mut current = PathBuf::from(cwd);
    loop {
        if let Ok(file) = fs::File::open(&current) {
            directories.push(file);
        }
        if !current.pop() {
            break;
        }
    }
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        return wait_local_for_marker_poll(cwd);
    }
    let result = (|| {
        let changes = directories
            .iter()
            .map(|directory| libc::kevent {
                ident: directory.as_raw_fd() as libc::uintptr_t,
                filter: libc::EVFILT_VNODE,
                flags: (libc::EV_ADD | libc::EV_CLEAR) as u16,
                fflags: libc::NOTE_WRITE | libc::NOTE_EXTEND | libc::NOTE_RENAME | libc::NOTE_LINK,
                data: 0,
                udata: std::ptr::null_mut(),
            })
            .collect::<Vec<_>>();
        if changes.is_empty() {
            return Ok(false);
        }
        let registered = unsafe {
            libc::kevent(
                queue,
                changes.as_ptr(),
                changes.len() as i32,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if registered < 0 {
            return wait_local_for_marker_poll(cwd);
        }
        let deadline = Instant::now() + MARKER_WAIT;
        while Instant::now() < deadline {
            if local_has_marker(cwd) {
                return Ok(true);
            }
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_secs(1));
            let timeout = libc::timespec {
                tv_sec: remaining.as_secs() as _,
                tv_nsec: remaining.subsec_nanos() as _,
            };
            let mut event: libc::kevent = unsafe { std::mem::zeroed() };
            let result =
                unsafe { libc::kevent(queue, std::ptr::null(), 0, &mut event, 1, &timeout) };
            if result < 0 {
                return wait_local_for_marker_poll(cwd);
            }
        }
        Ok(false)
    })();
    unsafe {
        libc::close(queue);
    }
    result
}

fn wait_local_for_marker_poll(cwd: &str) -> Result<bool, String> {
    let deadline = Instant::now() + MARKER_WAIT;
    while Instant::now() < deadline {
        if local_has_marker(cwd) {
            return Ok(true);
        }
        // Fallback for non-macOS builds. It is one bounded waiter and never
        // invokes Git.
        thread::sleep(Duration::from_millis(500));
    }
    Ok(false)
}

fn wait_remote_for_marker(host: &Host, cwd: &str) -> Result<bool, String> {
    let tests = marker_tests(cwd);
    let mut command = Command::new("ssh");
    runner::add_ssh_options(&mut command, host);
    command
        .arg(runner::ssh_target(host)?)
        .arg(format!("until {tests}; do sleep 1; done"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|_| "Could not watch the task folder.".to_string())?;
    let deadline = Instant::now() + MARKER_WAIT;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|_| "Could not watch the task folder.".to_string())?
        {
            return Ok(status.success());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn diff(host: &Host, cwd: &str, path: &str, scope: &str) -> Result<GitDiff, String> {
    diff_with_context(host, cwd, path, scope, 3)
}

pub fn diff_with_context(
    host: &Host, cwd: &str, path: &str, scope: &str, context_lines: u32,
) -> Result<GitDiff, String> {
    if context_lines > 1000 {
        return Err("Git diff context must be at most 1000 lines.".into());
    }
    let unified = format!("--unified={context_lines}");
    let scope = DiffScope::parse(scope)?;
    let current = status(host, cwd)?;
    let Some(root) = current.root.clone() else {
        return Ok(GitDiff {
            repository: false,
            path: None,
            scope: None,
            text: String::new(),
            truncated: false,
            binary: false,
            context_lines,
        });
    };
    validate_path(path)?;
    let file = current
        .files
        .iter()
        .find(|file| file.path == path || file.original_path.as_deref() == Some(path))
        .ok_or("Git path is not a current task-folder change.")?;
    let allowed = match scope {
        DiffScope::Staged => file.index_status != " " && !file.untracked,
        DiffScope::Unstaged => file.worktree_status != " " && !file.untracked,
        DiffScope::Untracked => file.untracked,
    };
    if !allowed {
        return Err("Git path has no change for that diff scope.".into());
    }
    let mut args: Vec<&str> = match scope {
        DiffScope::Staged => vec![
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            &unified,
            "--color=never",
            "--",
        ],
        DiffScope::Unstaged => vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            &unified,
            "--color=never",
            "--",
        ],
        DiffScope::Untracked => vec![
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-textconv",
            &unified,
            "--",
            "/dev/null",
            path,
        ],
    };
    if scope != DiffScope::Untracked {
        args.push(path);
        if let Some(original) = file.original_path.as_deref() {
            args.push(original);
        }
    }
    let output = run_git(host, &root, &args, DIFF_LIMIT)?;
    if output.status.is_none() {
        return Err("Git diff timed out.".into());
    }
    // git diff --no-index uses exit 1 when it finds a difference.
    if !output.status.is_some_and(|status| {
        status.success() || scope == DiffScope::Untracked && status.code() == Some(1)
    }) {
        return Err(command_error("Git diff failed", &output.stderr));
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let binary = text.contains("Binary files ") || text.contains("GIT binary patch");
    Ok(GitDiff {
        repository: true,
        path: Some(path.into()),
        scope: Some(scope.as_str().into()),
        text,
        truncated: output.truncated,
        binary,
        context_lines,
    })
}

/// The Git commands of one request. Over SSH, `fetch` runs the usual ones in a
/// single session first. Anything that session did not deliver successfully is
/// run on its own by `run`, so errors and limits stay those of a single command.
struct Git<'a> {
    host: &'a Host,
    cwd: &'a str,
    ready: HashMap<&'static [&'static str], Output>,
    /// ssh itself failed, or never answered: retrying each command cannot help.
    unreachable: Option<(Option<ExitStatus>, Vec<u8>)>,
    marker: Option<bool>,
}

impl<'a> Git<'a> {
    fn new(host: &'a Host, cwd: &'a str) -> Self {
        Self {
            host,
            cwd,
            ready: HashMap::new(),
            unreachable: None,
            marker: None,
        }
    }

    fn fetch(host: &'a Host, cwd: &'a str, marker: bool, stats: bool) -> Self {
        if host.kind != "ssh" || cwd.trim().is_empty() {
            return Self::new(host, cwd);
        }
        let Ok(target) = runner::ssh_target(host) else {
            return Self::new(host, cwd);
        };
        let mut command = Command::new("ssh");
        runner::add_ssh_options(&mut command, host);
        // The script goes to `sh` on stdin, so the account's login shell
        // (which may be fish or csh) never has to parse it.
        command.arg(target).arg("sh");
        Self::fetch_with(command, host, cwd, marker, stats)
    }

    fn fetch_with(
        command: Command,
        host: &'a Host,
        cwd: &'a str,
        marker: bool,
        stats: bool,
    ) -> Self {
        let mut git = Self::new(host, cwd);
        // Unguessable, so no file name or diff can imitate a section boundary.
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let script = batch_script(&tag, cwd, marker, stats);
        if let Ok(output) = execute(command, BATCH_LIMIT, Some(script)) {
            git.accept(&tag, output, marker, stats);
        }
        git
    }

    fn accept(&mut self, tag: &str, output: Output, marker: bool, stats: bool) {
        // 255 is ssh's own failure status; the script itself always exits 0.
        if output.status.and_then(|status| status.code()) == Some(255)
            || (output.status.is_none() && output.stdout.is_empty())
        {
            self.unreachable = Some((output.status, output.stderr));
            self.marker = output.stdout.is_empty().then_some(false);
        }
        let Some(sections) = split_sections(&output.stdout, tag) else {
            return;
        };
        let mut sections = sections.into_iter();
        if sections.next().is_none() {
            return;
        }
        if marker {
            match sections.next() {
                Some((_, code)) => self.marker = Some(code == 0),
                None => return,
            }
        }
        let mut commands = vec![
            (TOPLEVEL_ARGS, 32 * 1024),
            (STATUS_ARGS, STATUS_LIMIT),
            (GIT_DIR_ARGS, 32 * 1024),
        ];
        if stats {
            commands.push((UNSTAGED_STATS_ARGS, STATUS_LIMIT));
            commands.push((STAGED_STATS_ARGS, STATUS_LIMIT));
        }
        for ((args, limit), (stdout, code)) in commands.into_iter().zip(sections) {
            if code != 0 {
                continue;
            }
            self.ready.insert(
                args,
                Output {
                    status: Some(ExitStatus::default()),
                    stdout: stdout[..stdout.len().min(limit)].to_vec(),
                    stderr: Vec::new(),
                    truncated: stdout.len() > limit,
                },
            );
        }
    }

    fn run(
        &mut self,
        dir: Option<&str>,
        args: &'static [&'static str],
        limit: usize,
    ) -> Result<Output, String> {
        if let Some(output) = self.ready.remove(args) {
            return Ok(output);
        }
        if let Some((status, stderr)) = &self.unreachable {
            return Ok(Output {
                status: *status,
                stdout: Vec::new(),
                stderr: stderr.clone(),
                truncated: false,
            });
        }
        run_git(self.host, dir.unwrap_or(self.cwd), args, limit)
    }

    fn repository_root(&mut self) -> Result<Option<String>, String> {
        let output = self.run(None, TOPLEVEL_ARGS, 32 * 1024)?;
        if output.status.is_none() {
            return Err("Git repository check timed out.".into());
        }
        if !output.status.is_some_and(|status| status.success()) {
            if is_not_repository(&output.stderr) {
                return Ok(None);
            }
            return Err(command_error("Git repository check failed", &output.stderr));
        }
        let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if root.is_empty() {
            Ok(None)
        } else {
            Ok(Some(root))
        }
    }

    /// Linked worktrees have their own git directory under the primary
    /// repository's `.git/worktrees/` directory. The main checkout reports its
    /// `.git` directory directly, so this remains correct for nested task paths
    /// and remote hosts without relying on folder-name conventions.
    fn is_linked_worktree(&mut self) -> Result<bool, String> {
        let output = self.run(None, GIT_DIR_ARGS, 32 * 1024)?;
        if output.status.is_none() {
            return Err("Git worktree check timed out.".into());
        }
        if !output.status.is_some_and(|status| status.success()) {
            return Err(command_error("Git worktree check failed", &output.stderr));
        }
        let output_text = String::from_utf8_lossy(&output.stdout);
        let values = output_text
            .lines()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        Ok(values.len() == 2 && values[0] != values[1])
    }
}

/// One POSIX script for a whole refresh. Each command's stdout is followed by
/// a NUL-framed exit code. The braces make `sh` read the complete script before
/// running it, and keep Git from reading the rest of it as its own input.
fn batch_script(tag: &str, cwd: &str, marker: bool, stats: bool) -> String {
    let git = |dir: &str, args: &[&str]| {
        std::iter::once(format!("git -C {dir}"))
            .chain(
                std::iter::once(&"--literal-pathspecs")
                    .chain(args)
                    .map(|value| runner::posix_quote(value)),
            )
            .collect::<Vec<_>>()
            .join(" ")
    };
    let dir = runner::remote_path(cwd);
    let mut script = format!("{{\nm() {{ printf '\\000{tag}%s\\000' \"$1\"; }}\nm 0\n");
    if marker {
        script.push_str(&format!(
            "if ( {}; exit 1 ); then m 0; else m 1; exit 0; fi\n",
            marker_tests(cwd)
        ));
    }
    script.push_str(&format!(
        "root=$({}); code=$?; printf '%s\\n' \"$root\"; m $code; [ $code = 0 ] || exit 0\n",
        git(&dir, TOPLEVEL_ARGS)
    ));
    script.push_str(&format!("{}; m $?\n", git(&dir, STATUS_ARGS)));
    script.push_str(&format!("{}; m $?\n", git(&dir, GIT_DIR_ARGS)));
    if stats {
        for args in [UNSTAGED_STATS_ARGS, STAGED_STATS_ARGS] {
            script.push_str(&format!("{}; m $?\n", git("\"$root\"", args)));
        }
    }
    script.push_str("exit 0\n} </dev/null\n");
    script
}

/// `(stdout, exit code)` of every completed section; an unfinished tail is
/// dropped. `None` if anything precedes the first boundary (a noisy shell
/// startup file, say), because it would precede every command's output too.
fn split_sections<'o>(raw: &'o [u8], tag: &str) -> Option<Vec<(&'o [u8], i32)>> {
    let boundary = [&[0], tag.as_bytes()].concat();
    let mut sections = Vec::new();
    let mut start = 0;
    while let Some(found) = raw[start..]
        .windows(boundary.len())
        .position(|window| window == boundary)
    {
        let code_start = start + found + boundary.len();
        let Some(length) = raw[code_start..].iter().position(|byte| *byte == 0) else {
            break;
        };
        let code = std::str::from_utf8(&raw[code_start..code_start + length])
            .ok()?
            .parse()
            .ok()?;
        sections.push((&raw[start..start + found], code));
        start = code_start + length + 1;
    }
    sections
        .first()
        .is_some_and(|(stdout, _)| stdout.is_empty())
        .then_some(sections)
}

fn run_git(host: &Host, cwd: &str, args: &[&str], limit: usize) -> Result<Output, String> {
    if cwd.trim().is_empty() {
        return Err("Task folder is empty.".into());
    }
    let git_args = std::iter::once("--literal-pathspecs")
        .chain(args.iter().copied())
        .collect::<Vec<_>>();
    let mut command = if host.kind == "local" {
        let mut command = Command::new("git");
        command.arg("-C").arg(cwd).args(&git_args);
        command
    } else if host.kind == "ssh" {
        let mut command = Command::new("ssh");
        runner::add_ssh_options(&mut command, host);
        let remote = remote_git_command(cwd, &git_args);
        command.arg(runner::ssh_target(host)?).arg(remote);
        command
    } else {
        return Err("Host kind must be local or ssh.".into());
    };
    command.env("GIT_OPTIONAL_LOCKS", "0");
    execute(command, limit, None)
}

/// Run with bounded output. Each command gets `COMMAND_TIMEOUT`; a script gets
/// that long between bytes of output, because every command in it reports when
/// it finishes.
fn execute(mut command: Command, limit: usize, input: Option<String>) -> Result<Output, String> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|_| "Could not start Git for this task.".to_string())?;
    let scripted = input.is_some();
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // A few kilobytes at most. A failed write shows up as a failed ssh.
        let _ = stdin.write_all(input.as_bytes());
    }
    let stdout = child.stdout.take().ok_or("Could not read Git output.")?;
    let stderr = child.stderr.take().ok_or("Could not read Git errors.")?;
    let received = Arc::new(AtomicUsize::new(0));
    let stdout_receiver = read_limited(stdout, limit, received.clone());
    // Git's diagnostic stream only needs enough room for a useful user-facing error.
    let stderr_receiver = read_limited(stderr, 16 * 1024, Arc::default());
    let mut deadline = Instant::now() + COMMAND_TIMEOUT;
    let last_deadline = Instant::now() + COMMAND_TIMEOUT * 6;
    let mut seen = 0;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|_| "Could not read Git status.")? {
            break Some(status);
        }
        if scripted {
            let now_seen = received.load(Ordering::Relaxed);
            if now_seen != seen {
                seen = now_seen;
                deadline = (Instant::now() + COMMAND_TIMEOUT).min(last_deadline);
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, stdout_truncated) = stdout_receiver
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| "Git output did not finish.")?
        .map_err(|_| "Could not read Git output.")?;
    let (stderr, stderr_truncated) = stderr_receiver
        .recv_timeout(Duration::from_secs(1))
        .map_err(|_| "Git error output did not finish.")?
        .map_err(|_| "Could not read Git errors.")?;
    Ok(Output {
        status,
        stdout,
        stderr,
        truncated: stdout_truncated || stderr_truncated,
    })
}

fn read_limited<R: Read + Send + 'static>(
    mut reader: R,
    limit: usize,
    received: Arc<AtomicUsize>,
) -> std::sync::mpsc::Receiver<std::io::Result<(Vec<u8>, bool)>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::with_capacity(limit.min(16 * 1024));
        let mut truncated = false;
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    received.fetch_add(read, Ordering::Relaxed);
                    let remaining = limit.saturating_sub(output.len());
                    let kept = read.min(remaining);
                    output.extend_from_slice(&buffer[..kept]);
                    truncated |= kept < read;
                }
                Err(error) => {
                    let _ = sender.send(Err(error));
                    return;
                }
            }
        }
        let _ = sender.send(Ok((output, truncated)));
    });
    receiver
}

fn is_not_repository(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr)
        .to_ascii_lowercase()
        .contains("not a git repository")
}

fn command_error(prefix: &str, stderr: &[u8]) -> String {
    let detail = String::from_utf8_lossy(stderr)
        .trim()
        .replace(['\n', '\r'], " ");
    if detail.is_empty() {
        format!("{prefix}.")
    } else {
        format!("{prefix}: {detail}")
    }
}

fn remote_git_command(cwd: &str, args: &[&str]) -> String {
    std::iter::once("git".to_string())
        .chain(std::iter::once("-C".to_string()))
        .chain(std::iter::once(runner::remote_path(cwd)))
        .chain(args.iter().map(|value| runner::posix_quote(value)))
        .collect::<Vec<_>>()
        .join(" ")
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with("~")
        || path.split('/').any(|part| part == "..")
    {
        return Err("Git path must be a repository-relative changed path.".into());
    }
    Ok(())
}

fn parse_status(raw: &[u8]) -> (Option<String>, Vec<GitFileStatus>) {
    let mut fields = raw
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty());
    let mut branch = None;
    let mut files = vec![];
    while let Some(field) = fields.next() {
        if field.starts_with(b"## ") {
            let value = String::from_utf8_lossy(&field[3..]);
            if value != "HEAD (no branch)" && !value.starts_with("HEAD detached") {
                branch = Some(value.split("...").next().unwrap_or(&value).into());
            }
            continue;
        }
        if field.len() < 3 {
            continue;
        }
        let index = field[0] as char;
        let worktree = field[1] as char;
        let path = String::from_utf8_lossy(&field[3..]).into_owned();
        let renamed = matches!(index, 'R' | 'C');
        let original_path = renamed
            .then(|| {
                fields
                    .next()
                    .map(|value| String::from_utf8_lossy(value).into_owned())
            })
            .flatten();
        files.push(GitFileStatus {
            path,
            original_path,
            index_status: index.into(),
            worktree_status: worktree.into(),
            untracked: index == '?' && worktree == '?',
            staged_stats: None,
            unstaged_stats: None,
        });
    }
    (branch, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    fn host() -> Host {
        Host {
            id: "h".into(),
            name: "local".into(),
            kind: "local".into(),
            address: "".into(),
            user: "".into(),
            port: 0,
            identity_file: "".into(),
            default_cwd: "".into(),
            codex_path: "".into(),
            claude_path: "".into(),
            opencode_path: "".into(),
            hermes_path: "".into(),
        }
    }
    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    fn repo() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("monitter-git-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["config", "user.email", "test@example.invalid"]);
        git(&dir, &["config", "user.name", "Test"]);
        fs::write(dir.join("base.txt"), "base\n").unwrap();
        fs::write(dir.join("rename-source.txt"), "rename\n").unwrap();
        git(&dir, &["add", "base.txt", "rename-source.txt"]);
        git(&dir, &["commit", "-qm", "base"]);
        dir
    }

    #[test]
    fn diff_context_defaults_to_three_and_accepts_bounded_expansion() {
        let root = repo();
        let content = (0..40).map(|i| format!("context-{i}\n")).collect::<String>();
        fs::write(root.join("base.txt"), &content).unwrap();
        git(&root, &["add", "base.txt"]);
        git(&root, &["commit", "-qm", "context fixture"]);
        fs::write(root.join("base.txt"), content.replace("context-20\n", "changed\n")).unwrap();
        let cwd = root.to_str().unwrap();
        let normal = diff(&host(), cwd, "base.txt", "unstaged").unwrap();
        let wide = diff_with_context(&host(), cwd, "base.txt", "unstaged", 1000).unwrap();
        assert_eq!(normal.context_lines, 3);
        assert_eq!(wide.context_lines, 1000);
        assert_eq!(serde_json::to_value(&wide).unwrap()["contextLines"], 1000);
        assert!(!normal.text.contains(" context-0\n"));
        assert!(wide.text.contains(" context-0\n"));
        git(&root, &["add", "base.txt"]);
        assert!(diff_with_context(&host(), cwd, "base.txt", "staged", 1000)
            .unwrap().text.contains(" context-0\n"));
        fs::write(root.join("new.txt"), "new\n").unwrap();
        assert!(diff_with_context(&host(), cwd, "new.txt", "untracked", 1000)
            .unwrap().text.contains("+new"));
        assert!(diff_with_context(&host(), cwd, "base.txt", "staged", 1001).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn numstat_parser_preserves_rename_tabs_binary_and_incomplete_records() {
        let stats = parse_numstat(b"2\t3\tfile\tname\0-\t-\tbinary\0"
            .iter().copied().chain(b"0\t0\t\0old name\0new\tname\0".iter().copied()).collect::<Vec<_>>().as_slice());
        assert_eq!(stats["file\tname"].additions, Some(2));
        assert_eq!(stats["file\tname"].deletions, Some(3));
        assert_eq!(stats["binary"].additions, None);
        assert_eq!(stats["new\tname"].deletions, Some(0));
        assert!(parse_numstat(b"1\t0\tcut-off").is_empty());
    }

    #[test]
    fn statistics_cover_both_scopes_rename_binary_and_cheap_status() {
        let root = repo();
        fs::write(root.join("base.txt"), "base\nstaged\n").unwrap();
        fs::write(root.join("binary.bin"), [0, 1, 0]).unwrap();
        git(&root, &["mv", "rename-source.txt", "new name\tfile.txt"]);
        git(&root, &["add", "base.txt", "binary.bin"]);
        fs::write(root.join("base.txt"), "base\nstaged\nunstaged\n").unwrap();
        let cwd = root.to_str().unwrap();
        assert!(status(&host(), cwd).unwrap().files.iter().all(|file| file.staged_stats.is_none()));
        let result = status_with_stats(&host(), cwd).unwrap();
        let base = result.files.iter().find(|file| file.path == "base.txt").unwrap();
        assert_eq!(base.staged_stats.as_ref().unwrap().additions, Some(1));
        assert_eq!(base.unstaged_stats.as_ref().unwrap().additions, Some(1));
        let renamed = result.files.iter().find(|file| file.path == "new name\tfile.txt").unwrap();
        assert_eq!(renamed.staged_stats.as_ref().unwrap().additions, Some(0));
        let binary = result.files.iter().find(|file| file.path == "binary.bin").unwrap();
        assert_eq!(binary.staged_stats.as_ref().unwrap().additions, None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn status_and_diff_cover_staged_unstaged_untracked_rename_binary_and_outside() {
        let root = repo();
        let root = root.as_path();
        fs::rename(root.join("rename-source.txt"), root.join("renamed.txt")).unwrap();
        git(root, &["add", "-A"]);
        fs::write(root.join("base.txt"), "changed\n").unwrap();
        fs::write(root.join("untracked.txt"), "untracked\n").unwrap();
        fs::write(root.join("binary.bin"), [0, 1, 2, 0]).unwrap();
        let git_status = status(&host(), root.to_str().unwrap()).unwrap();
        assert!(
            git_status.repository
                && git_status
                    .files
                    .iter()
                    .any(|file| file.path == "renamed.txt"
                        && file.original_path.as_deref() == Some("rename-source.txt")),
            "{git_status:?}"
        );
        assert!(git_status
            .files
            .iter()
            .any(|file| file.path == "base.txt" && file.worktree_status == "M"));
        assert!(git_status
            .files
            .iter()
            .any(|file| file.path == "untracked.txt" && file.untracked));
        assert!(
            diff(&host(), root.to_str().unwrap(), "base.txt", "unstaged")
                .unwrap()
                .text
                .contains("changed")
        );
        assert!(diff(
            &host(),
            root.to_str().unwrap(),
            "untracked.txt",
            "untracked"
        )
        .unwrap()
        .text
        .contains("untracked"));
        assert!(
            diff(&host(), root.to_str().unwrap(), "binary.bin", "untracked")
                .unwrap()
                .binary
        );
        let outside =
            std::env::temp_dir().join(format!("monitter-git-outside-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&outside).unwrap();
        assert!(
            !status(&host(), outside.to_str().unwrap())
                .unwrap()
                .repository
        );
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }

    #[test]
    fn status_marks_linked_worktrees_without_marking_the_primary_checkout() {
        let root = repo();
        let linked = std::env::temp_dir().join(format!("monitter-git-worktree-{}", uuid::Uuid::new_v4()));
        let output = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["worktree", "add", "--detach"])
            .arg(&linked)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(!status(&host(), root.to_str().unwrap()).unwrap().worktree);
        assert!(status(&host(), linked.to_str().unwrap()).unwrap().worktree);
        git(&root, &["worktree", "remove", "--force", linked.to_str().unwrap()]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn porcelain_z_parser_keeps_rename_paths_and_detached_branch_is_null() {
        let (branch, files) =
            parse_status(b"## HEAD (no branch)\0R  new name\0old name\0?? extra\0");
        assert!(branch.is_none());
        assert_eq!(files[0].path, "new name");
        assert_eq!(files[0].original_path.as_deref(), Some("old name"));
        assert!(files[1].untracked);
    }

    #[test]
    fn remote_command_quotes_task_folder_and_path() {
        let command = remote_git_command("~/repo with spaces", &["diff", "--", "odd '; $path.txt"]);
        assert!(command.contains("\"$HOME\"/'repo with spaces'"));
        assert!(command.contains("$path.txt'"));
        assert_eq!(command.split_whitespace().next(), Some("git"));
    }

    #[test]
    fn nested_cwd_uses_root_relative_literal_paths_and_staged_rename() {
        let root = repo();
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("nested/[odd]*.txt"), "one\n").unwrap();
        git(&root, &["add", "nested/[odd]*.txt"]);
        git(&root, &["commit", "-qm", "nested"]);
        fs::write(root.join("nested/[odd]*.txt"), "two\n").unwrap();
        fs::rename(root.join("rename-source.txt"), root.join("renamed.txt")).unwrap();
        git(&root, &["add", "-A"]);
        fs::write(root.join("nested/[odd]*.txt"), "three\n").unwrap();
        fs::write(root.join("nested/untracked.txt"), "new\n").unwrap();
        let nested = root.join("nested");
        let current = status(&host(), nested.to_str().unwrap()).unwrap();
        assert!(current.files.iter().any(|f| f.path == "nested/[odd]*.txt"));
        assert!(diff(
            &host(),
            nested.to_str().unwrap(),
            "nested/[odd]*.txt",
            "unstaged"
        )
        .unwrap()
        .text
        .contains("three"));
        assert!(diff(
            &host(),
            nested.to_str().unwrap(),
            "nested/untracked.txt",
            "untracked"
        )
        .unwrap()
        .text
        .contains("new"));
        let renamed = diff(&host(), nested.to_str().unwrap(), "renamed.txt", "staged")
            .unwrap()
            .text;
        assert!(renamed.contains("rename-source.txt") && renamed.contains("renamed.txt"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn large_diff_is_drained_and_marked_truncated() {
        let root = repo();
        fs::write(root.join("large.txt"), "x\n".repeat(DIFF_LIMIT)).unwrap();
        let result = diff(&host(), root.to_str().unwrap(), "large.txt", "untracked").unwrap();
        assert!(result.truncated);
        assert!(result.text.len() <= DIFF_LIMIT);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn ssh_transport_failure_is_not_misreported_as_non_repository() {
        let mut remote = host();
        remote.kind = "ssh".into();
        remote.address = "127.0.0.1".into();
        remote.port = 1;
        let error = Git::new(&remote, "/tmp").repository_root().unwrap_err();
        assert!(error.contains("Git repository check failed"), "{error}");
        assert!(!is_not_repository(error.as_bytes()));
    }

    /// The combined script run by a local `sh`, standing in for the remote one.
    fn batched<'a>(shell: Command, host: &'a Host, cwd: &'a str) -> Git<'a> {
        Git::fetch_with(shell, host, cwd, true, true)
    }

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    fn counted(git: &mut Git) -> Result<serde_json::Value, String> {
        let mut status = read_status(git)?;
        add_stats(git, &mut status)?;
        Ok(serde_json::to_value(status).unwrap())
    }

    /// The combined script must give what the one-command-each path gives.
    fn assert_batch_matches(cwd: &Path) {
        let cwd = cwd.to_str().unwrap();
        let host = host();
        let mut git = batched(Command::new("sh"), &host, cwd);
        let separate = status_with_stats(&host, cwd).map(|s| serde_json::to_value(s).unwrap());
        if separate.as_ref().is_ok_and(|s| s["repository"] == true) {
            assert_eq!(git.ready.len(), 5, "every command answered by the script: {cwd}");
        }
        assert_eq!(git.marker, Some(local_has_marker(cwd)), "{cwd}");
        assert_eq!(counted(&mut git), separate, "{cwd}");
        assert!(git.ready.len() <= 2, "only unneeded statistics may be left over");
    }

    #[test]
    fn batched_refresh_matches_separate_commands() {
        let root = repo();
        assert_batch_matches(&root);
        fs::create_dir_all(root.join("nested dir")).unwrap();
        for name in [
            "it's $HOME `x` \"q\".txt",
            "line\nbreak\ttab.txt",
            "back\\slash;rm -rf.txt",
            "nested dir/-dash [a]*.txt",
        ] {
            fs::write(root.join(name), "one\n").unwrap();
        }
        assert_batch_matches(&root);
        git(&root, &["add", "-A"]);
        git(&root, &["mv", "rename-source.txt", "renamed\nfile.txt"]);
        fs::write(root.join("line\nbreak\ttab.txt"), "two\nthree\n").unwrap();
        fs::write(root.join("binary.bin"), [0, 1, 0]).unwrap();
        git(&root, &["add", "binary.bin"]);
        fs::write(root.join("untracked file"), "new\n").unwrap();
        assert_batch_matches(&root);
        assert_batch_matches(&root.join("nested dir"));
        git(&root, &["config", "diff.relative", "true"]);
        assert_batch_matches(&root.join("nested dir"));
        git(&root, &["commit", "-qm", "more"]);
        git(&root, &["checkout", "-q", "--detach"]);
        assert_batch_matches(&root);

        let linked = root.with_extension("it's a worktree");
        git(&root, &["worktree", "add", "-q", "--detach", linked.to_str().unwrap()]);
        assert_batch_matches(&linked);
        let _ = fs::remove_dir_all(linked);

        let empty = root.with_extension("empty");
        fs::create_dir_all(&empty).unwrap();
        assert_batch_matches(&empty); // no marker
        git(&empty, &["init", "-q"]);
        fs::write(empty.join("first.txt"), "1\n").unwrap();
        assert_batch_matches(&empty); // no commits, no upstream
        fs::remove_dir_all(empty.join(".git")).unwrap();
        fs::write(empty.join(".git"), "gitdir: /nonexistent\n").unwrap();
        assert_batch_matches(&empty); // marker, but not a repository
        let _ = fs::remove_dir_all(empty);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn batched_refresh_bounds_oversized_output_like_separate_commands() {
        let root = repo();
        let long = "n".repeat(200);
        for i in 0..6_000 {
            fs::write(root.join(format!("{long}{i}")), "").unwrap();
        }
        let status = status(&host(), root.to_str().unwrap()).unwrap();
        assert!(status.truncated && !status.files.is_empty());
        assert_batch_matches(&root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn batch_that_fails_or_is_cut_off_leaves_the_rest_to_single_commands() {
        let root = repo();
        fs::write(root.join("base.txt"), "changed\n").unwrap();
        let cwd = root.to_str().unwrap();
        let host = host();
        let expected = serde_json::to_value(status_with_stats(&host, cwd).unwrap()).unwrap();

        // Output before the script's first boundary, and no `sh` or `git` at all.
        for command in ["echo motd; exec sh", "exit 127", "PATH=/nonexistent; . /dev/stdin"] {
            let mut git = batched(shell(command), &host, cwd);
            assert!(git.ready.is_empty() && git.unreachable.is_none(), "{command}");
            assert_eq!(counted(&mut git), Ok(expected.clone()), "{command}");
        }

        // ssh could not connect: the usual first error, and no further attempts.
        let mut git = batched(shell("echo refused >&2; exit 255"), &host, cwd);
        assert_eq!(git.marker, Some(false));
        assert_eq!(
            counted(&mut git),
            Err("Git repository check failed: refused".into())
        );

        // Connection lost after the plain status: completed sections are kept.
        let complete = batched(Command::new("sh"), &host, cwd);
        let status_length = complete.ready[STATUS_ARGS].stdout.len();
        let cut = format!("sh | head -c {}; echo lost >&2; exit 255", status_length + 250);
        let mut git = batched(shell(&cut), &host, cwd);
        assert!(git.ready.contains_key(STATUS_ARGS));
        assert!(!git.ready.contains_key(STAGED_STATS_ARGS));
        let status = read_status(&mut git);
        if let Ok(mut status) = status {
            assert_eq!(
                add_stats(&mut git, &mut status),
                Err("Git change statistics failed: lost".into())
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn batch_sections_are_bounded_and_split_only_on_the_random_boundary() {
        let raw = b"\0tag0\0## main\0 M a\0\0tag0\0partial";
        let sections = split_sections(raw, "tag").unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[1], (&b"## main\0 M a\0"[..], 0));
        assert!(split_sections(b"noise\0tag0\0", "tag").is_none());
        assert!(split_sections(b"", "tag").is_none());

        let host = host();
        let mut git = Git::new(&host, "/");
        let mut stdout = b"\0t0\0".to_vec();
        stdout.extend_from_slice(b"/r\n\0t0\0");
        stdout.extend(std::iter::repeat_n(b'x', STATUS_LIMIT + 1));
        stdout.extend_from_slice(b"\0t0\0");
        git.accept(
            "t",
            Output {
                status: Some(ExitStatus::default()),
                stdout,
                stderr: vec![],
                truncated: false,
            },
            false,
            false,
        );
        let status = &git.ready[STATUS_ARGS];
        assert!(status.truncated && status.stdout.len() == STATUS_LIMIT);
    }

    #[test]
    fn remote_marker_tests_find_git_through_a_shell() {
        let base = std::env::temp_dir().join(format!("monitter-git-shell-{}", uuid::Uuid::new_v4()));
        let finds = |cwd: &str| {
            Command::new("sh")
                .arg("-c")
                .arg(format!("{}; exit 1", marker_tests(cwd)))
                .env("HOME", &base)
                .current_dir(&base)
                .status()
                .unwrap()
                .success()
        };
        // A `.git` above the temporary directory counts too.
        let above = local_has_marker(std::env::temp_dir().to_str().unwrap());
        for name in ["plain", "with space", "it's $HOME `x`", "a'; touch injected; '"] {
            let folder = base.join(name).join("nested");
            fs::create_dir_all(&folder).unwrap();
            let cwd = folder.to_str().unwrap();
            assert_eq!(finds(cwd), above, "{name}");
            assert!(!finds(&format!("~/{name}/nested")), "{name}");
            fs::create_dir(base.join(name).join(".git")).unwrap();
            assert!(finds(cwd), "{name}");
            assert!(finds(&format!("~/{name}/nested")), "{name}");
        }
        assert!(!base.join("injected").exists());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn marker_detection_accepts_ancestor_directory_and_worktree_file() {
        let root =
            std::env::temp_dir().join(format!("monitter-git-marker-{}", uuid::Uuid::new_v4()));
        let nested = root.join("one/two");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        assert!(local_has_marker(nested.to_str().unwrap()));
        fs::remove_dir(root.join(".git")).unwrap();
        fs::write(root.join(".git"), "gitdir: /elsewhere/worktrees/task\n").unwrap();
        assert!(local_has_marker(nested.to_str().unwrap()));
        assert_eq!(
            wait_for_marker(&host(), nested.to_str().unwrap(), "test").unwrap(),
            "already-present"
        );
        let _ = fs::remove_dir_all(root);
    }
}
