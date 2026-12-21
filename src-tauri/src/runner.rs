#[path = "linked_host.rs"]
pub(crate) mod linked_host;
use crate::{
    ApprovalDecision, CreateApprovalRequest, Service, adapters,
    collaboration_transport::SessionGrant,
    model::{
        Host, SubagentSessionUpdate, Task, UsageContext, UsageTokens, valid_sandbox_for_provider,
    },
    outbound_transport::{OutboundWriter, Priority as WritePriority},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStderr, ChildStdin, Command, ExitStatus, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
use std::{path::Path, sync::OnceLock};

#[cfg(test)]
fn test_ssh_overrides() -> &'static Mutex<HashMap<String, PathBuf>> {
    static OVERRIDES: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    OVERRIDES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Test-only, host-scoped SSH executable replacement.  This intentionally
/// avoids mutating PATH, which would make concurrent harness tests flaky.
#[cfg(test)]
pub(crate) struct TestSshOverride {
    host_id: String,
    previous: Option<PathBuf>,
}

#[cfg(test)]
impl Drop for TestSshOverride {
    fn drop(&mut self) {
        if let Ok(mut overrides) = test_ssh_overrides().lock() {
            match self.previous.take() {
                Some(path) => {
                    overrides.insert(self.host_id.clone(), path);
                }
                None => {
                    overrides.remove(&self.host_id);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn override_ssh_for_test(host_id: &str, executable: &Path) -> TestSshOverride {
    let previous = test_ssh_overrides()
        .lock()
        .ok()
        .and_then(|mut overrides| overrides.insert(host_id.into(), executable.into()));
    TestSshOverride {
        host_id: host_id.into(),
        previous,
    }
}

pub(crate) fn ssh_command(host: &Host) -> Command {
    #[cfg(test)]
    if let Some(path) = test_ssh_overrides()
        .lock()
        .ok()
        .and_then(|overrides| overrides.get(&host.id).cloned())
    {
        return Command::new(path);
    }
    Command::new("ssh")
}

pub fn posix_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn local_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn resolve_local(configured: &str) -> Result<PathBuf, String> {
    resolve_local_provider("codex", configured)
}

pub fn resolve_local_provider(provider: &str, configured: &str) -> Result<PathBuf, String> {
    if !configured.trim().is_empty() {
        let configured = configured.trim();
        let path = if configured == "~" {
            local_home()
        } else if let Some(rest) = configured.strip_prefix("~/") {
            local_home().join(rest)
        } else {
            PathBuf::from(configured)
        };
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured {provider} executable does not exist: {}",
            path.display()
        ));
    }
    let home = local_home();
    let candidates = match provider {
        "codex" => vec![
            home.join(".local/bin/codex"),
            home.join(".npm-global/bin/codex"),
            PathBuf::from("/opt/homebrew/bin/codex"),
            PathBuf::from("/usr/local/bin/codex"),
            PathBuf::from("/usr/bin/codex"),
        ],
        "claude" => vec![
            home.join(".local/bin/claude"),
            home.join(".npm-global/bin/claude"),
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/usr/local/bin/claude"),
        ],
        "agy" => vec![
            home.join(".local/bin/agy"),
            home.join(".npm-global/bin/agy"),
            PathBuf::from("/opt/homebrew/bin/agy"),
            PathBuf::from("/usr/local/bin/agy"),
        ],
        "hermes" => vec![
            home.join(".local/bin/hermes"),
            home.join(".npm-global/bin/hermes"),
            PathBuf::from("/opt/homebrew/bin/hermes"),
            PathBuf::from("/usr/local/bin/hermes"),
        ],
        "opencode" => vec![
            home.join(".opencode/bin/opencode"),
            home.join(".local/bin/opencode"),
            home.join(".npm-global/bin/opencode"),
            PathBuf::from("/opt/homebrew/bin/opencode"),
            PathBuf::from("/usr/local/bin/opencode"),
        ],
        _ => return Err(format!("Provider '{provider}' has no local CLI adapter.")),
    };
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .or_else(|| find_on_path(provider))
        .ok_or_else(|| {
            format!(
                "{} CLI was not found. Set its path on the local host.",
                provider.to_uppercase()
            )
        })
}

/// Fallback for installs outside the fixed locations above (mise or nix shims,
/// distro packages, custom prefixes). The path is returned as found, not
/// canonicalized, because a shim decides what to run from its own name.
pub(crate) fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

fn configured_path<'a>(host: &'a Host, provider: &str) -> Result<&'a str, String> {
    match provider {
        "codex" => Ok(&host.codex_path),
        "claude" => Ok(&host.claude_path),
        "opencode" => Ok(&host.opencode_path),
        "hermes" => Ok(&host.hermes_path),
        _ => Err(format!(
            "Provider '{provider}' is not implemented in Monitter."
        )),
    }
}

fn remote_cli<'a>(host: &'a Host, provider: &'a str) -> Result<&'a str, String> {
    let configured = configured_path(host, provider)?;
    Ok(if configured.trim().is_empty() {
        provider
    } else {
        configured.trim()
    })
}

fn claude_tool_names(enabled_tools: &[String]) -> String {
    enabled_tools
        .iter()
        // Installation changes every user's future harness context. Claude's
        // automatic allowlist must keep that one tool in its normal prompt.
        .filter(|tool| **tool != "install_shared_skill")
        .map(|tool| format!("mcp__monitter__{tool}"))
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn with_jev_decisions_guidance(prompt: &str) -> String {
    format!(
        "Jev Decisions tool guidance (advisory only):\n{}\n\nUser request:\n{}",
        crate::jev_decisions_mcp::INSTRUCTIONS,
        prompt
    )
}

fn claude_mcp_config(endpoint: &str) -> String {
    serde_json::json!({
        "mcpServers": {
            "monitter": {
                "type": "http",
                "url": endpoint,
                "headers": {
                    "Authorization": "Bearer ${MONITTER_TOKEN}"
                }
            }
        }
    })
    .to_string()
}

fn jev_decisions_claude_mcp_server(endpoint: &str) -> Value {
    serde_json::json!({
        "type": "http",
        "url": endpoint,
        "headers": {
            "Authorization": "Bearer ${MONITTER_JEV_DECISIONS_TOKEN}"
        }
    })
}

fn merge_opencode_mcp_config(existing: Option<&str>, endpoint: &str) -> Result<String, String> {
    let mut config = match existing.filter(|value| !value.trim().is_empty()) {
        Some(value) => serde_json::from_str::<Value>(value)
            .map_err(|_| "Existing OpenCode inline configuration is invalid.".to_string())?,
        None => serde_json::json!({}),
    };
    let root = config
        .as_object_mut()
        .ok_or("Existing OpenCode inline configuration must be an object.")?;
    let mcp = root
        .entry("mcp")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or("Existing OpenCode MCP configuration must be an object.")?;
    mcp.insert(
        "monitter".into(),
        serde_json::json!({
            // OpenCode 1.18's installed schema uses server names directly
            // below `mcp`; newer documentation describes a v2 `servers`
            // nesting that this local CLI rejects.
            "type": "remote",
            "url": endpoint,
            "headers": {
                "Authorization": "Bearer {env:MONITTER_TOKEN}"
            },
            "oauth": false,
            "enabled": true
        }),
    );
    Ok(config.to_string())
}

fn codex_args(task: &Task, collaboration_endpoint: Option<&str>) -> Vec<String> {
    codex_args_with_jev(task, collaboration_endpoint, None, true, &crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect::<Vec<_>>())
}

fn codex_args_with_jev(
    task: &Task,
    collaboration_endpoint: Option<&str>,
    jev_decisions_endpoint: Option<&str>,
    auto_approve_monitter_mcp: bool,
    enabled_tools: &[String],
) -> Vec<String> {
    // These are exec options and must precede the optional resume subcommand.
    let mut args = vec!["exec".into()];
    if task.sandbox == "yolo" {
        // `yolo` is an app-level choice, not a Codex sandbox value. This is
        // Codex CLI's documented all-approvals-and-sandbox bypass.
        args.push("--dangerously-bypass-approvals-and-sandbox".into());
    } else {
        args.extend(["-s".into(), task.sandbox.clone()]);
    }
    args.push("--skip-git-repo-check".into());
    if !task.model.trim().is_empty() {
        args.extend(["-m".into(), task.model.clone()]);
    }
    if let Some(settings) = &task.model_settings {
        if let Some(effort) = settings.reasoning_effort.as_deref() {
            args.extend([
                "-c".into(),
                format!(
                    "model_reasoning_effort={}",
                    serde_json::to_string(effort).unwrap_or_else(|_| "\"medium\"".into())
                ),
            ]);
        }
        // The live 0.154 app-server catalog calls this tier `priority`; `fast`
        // is a deprecated display alias. Explicit default clears inherited Fast.
        if let Some(fast) = settings.fast_mode {
            let tier = if fast { "priority" } else { "default" };
            args.extend(["-c".into(), format!("service_tier={tier:?}")]);
        }
    }
    if let Some(endpoint) = collaboration_endpoint {
        // This only layers the Monitter server over the user's ordinary Codex
        // configuration. Credentials stay in the child environment, never in
        // an argument, event, or shell fragment.
        let tools = serde_json::to_string(enabled_tools)
            .unwrap_or_else(|_| "[]".into());
        args.extend([
            "-c".into(),
            format!("mcp_servers.monitter.url={endpoint:?}"),
            "-c".into(),
            "mcp_servers.monitter.bearer_token_env_var=\"MONITTER_TOKEN\"".into(),
            "-c".into(),
            "mcp_servers.monitter.required=true".into(),
            "-c".into(),
            "mcp_servers.monitter.startup_timeout_sec=20".into(),
            "-c".into(),
            format!("mcp_servers.monitter.enabled_tools={tools}"),
            "-c".into(),
            format!("mcp_servers.monitter.default_tools_approval_mode={:?}", if auto_approve_monitter_mcp { "approve" } else { "prompt" }),
            "-c".into(),
            "mcp_servers.monitter.tools.install_shared_skill.approval_mode=\"prompt\"".into(),
        ]);
    }
    if let Some(endpoint) = jev_decisions_endpoint {
        args.extend([
            "-c".into(),
            format!("mcp_servers.jev_decisions.url={endpoint:?}"),
            "-c".into(),
            "mcp_servers.jev_decisions.bearer_token_env_var=\"MONITTER_JEV_DECISIONS_TOKEN\""
                .into(),
            "-c".into(),
            "mcp_servers.jev_decisions.required=true".into(),
            "-c".into(),
            "mcp_servers.jev_decisions.enabled_tools=[\"jev_choose\",\"jev_assess\"]".into(),
        ]);
    }
    if let Some(native) = &task.native_session_id {
        args.extend(["resume".into(), "--json".into(), native.clone(), "-".into()]);
    } else {
        args.extend(["--json".into(), "-".into()]);
    }
    args
}

pub(crate) fn remote_path(value: &str) -> String {
    if value == "~" {
        "\"$HOME\"".into()
    } else if let Some(rest) = value.strip_prefix("~/") {
        format!("\"$HOME\"/{}", posix_quote(rest))
    } else {
        posix_quote(value)
    }
}

fn remote_executable_directory(executable: &str) -> Option<&str> {
    let executable = executable.trim();
    let (directory, filename) = executable.rsplit_once('/')?;
    if filename.is_empty() {
        return None;
    }
    Some(if directory.is_empty() { "/" } else { directory })
}

/// Build an argument-safe remote exec command. When a configured executable is
/// an npm/NVM-style wrapper, its shebang commonly uses `/usr/bin/env node`.
/// Non-interactive SSH does not load the user's shell startup files, so expose
/// the executable's own directory to that shebang without invoking a shell or
/// copying the user's authentication/configuration.
pub(crate) fn remote_exec<'a>(executable: &str, args: impl IntoIterator<Item = &'a str>) -> String {
    let executable = executable.trim();
    let command = std::iter::once("exec".to_string())
        .chain(std::iter::once(remote_path(executable)))
        .chain(args.into_iter().map(posix_quote))
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(directory) = remote_executable_directory(executable) {
        format!(
            "PATH={}:\"$PATH\"; export PATH; {command}",
            remote_path(directory)
        )
    } else {
        command
    }
}

pub(crate) fn ssh_target(host: &Host) -> Result<String, String> {
    if host.address.trim().is_empty() {
        return Err("SSH host needs an address or configured alias.".into());
    }
    Ok(if host.user.trim().is_empty() {
        host.address.trim().into()
    } else {
        format!("{}@{}", host.user.trim(), host.address.trim())
    })
}

pub(crate) fn add_ssh_options(command: &mut Command, host: &Host) {
    command.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=8",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=2",
    ]);
    if host.port != 0 {
        command.arg("-p").arg(host.port.to_string());
    }
    if !host.identity_file.trim().is_empty() {
        let identity = if host.identity_file.trim() == "~" {
            local_home()
        } else if let Some(rest) = host.identity_file.trim().strip_prefix("~/") {
            local_home().join(rest)
        } else {
            PathBuf::from(host.identity_file.trim())
        };
        command.arg("-i").arg(identity);
    }
}

const REMOTE_SUPERVISOR: &str = r#"import os
import select
import signal
import subprocess
import sys

PREFIX = b"MONITTER/1 "
COLLAB_PREFIX = b"MONITTER/COLLAB/1 "

header = sys.stdin.buffer.readline()
if header.startswith(COLLAB_PREFIX):
    try:
        config_size = int(header[len(COLLAB_PREFIX):].strip())
    except ValueError:
        raise SystemExit("invalid Monitter collaboration frame")
    if config_size < 2 or config_size > 64 * 1024:
        raise SystemExit("invalid Monitter collaboration configuration")
    import json
    config_bytes = sys.stdin.buffer.read(config_size)
    if len(config_bytes) != config_size:
        raise SystemExit("incomplete Monitter collaboration configuration")
    try:
        config = json.loads(config_bytes)
        endpoint = config["endpoint"]
        token = config["token"]
    except (ValueError, KeyError, TypeError):
        raise SystemExit("invalid Monitter collaboration configuration")
    if not isinstance(endpoint, str) or not isinstance(token, str) or not endpoint or not token:
        raise SystemExit("invalid Monitter collaboration credentials")
    os.environ["MONITTER_ENDPOINT"] = endpoint
    os.environ["MONITTER_TOKEN"] = token
    if config.get("opencodeHttp") is True:
        try:
            existing = os.environ.get("OPENCODE_CONFIG_CONTENT", "")
            opencode = json.loads(existing) if existing.strip() else {}
            if not isinstance(opencode, dict):
                raise ValueError()
            mcp = opencode.setdefault("mcp", {})
            if not isinstance(mcp, dict):
                raise ValueError()
            mcp["monitter"] = {
                "type": "remote", "url": endpoint,
                "headers": {"Authorization": "Bearer {env:MONITTER_TOKEN}"},
                "oauth": False,
                "enabled": True,
            }
            os.environ["OPENCODE_CONFIG_CONTENT"] = json.dumps(opencode, separators=(",", ":"))
        except (ValueError, TypeError):
            raise SystemExit("invalid existing OpenCode inline configuration")
    header = sys.stdin.buffer.readline()

if not header.startswith(PREFIX):
    raise SystemExit("invalid Monitter prompt frame")
try:
    size = int(header[len(PREFIX):].strip())
except ValueError:
    raise SystemExit("invalid Monitter prompt length")
if size < 0 or size > 16 * 1024 * 1024:
    raise SystemExit("Monitter prompt is too large")
prompt = sys.stdin.buffer.read(size)
if len(prompt) != size:
    raise SystemExit("incomplete Monitter prompt frame")

environment = os.environ.copy()
environment.pop("CODEX_THREAD_ID", None)
environment.pop("CODEX_SESSION_ID", None)
program = os.path.expanduser(sys.argv[2])
cwd = os.path.expanduser(sys.argv[1])
environment["PWD"] = os.path.abspath(cwd)
program_directory = os.path.dirname(program)
if program_directory:
    current_path = environment.get("PATH", "")
    environment["PATH"] = program_directory + (os.pathsep + current_path if current_path else "")
process = subprocess.Popen(
    [program, *sys.argv[3:]],
    cwd=cwd,
    env=environment,
    stdin=subprocess.PIPE,
    stdout=sys.stdout.buffer,
    stderr=sys.stderr.buffer,
    start_new_session=True,
)
assert process.stdin is not None
process.stdin.write(prompt)
# Hermes receives a nested length frame because its bridge stays resident for
# approval replies. Adding a newline would become a stray approval input.
if not prompt.startswith(b"MONITTER/HERMES/1 "):
    process.stdin.write(b"\n")
process.stdin.close()

while process.poll() is None:
    readable, _, _ = select.select([sys.stdin.fileno()], [], [], 0.05)
    if readable:
        value = os.read(sys.stdin.fileno(), 1)
        if value and value != b"C":
            continue
        try:
            os.killpg(process.pid, signal.SIGINT)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                process.wait(timeout=1)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.wait()
        raise SystemExit(130)
raise SystemExit(process.returncode)
"#;

const HERMES_PROMPT_PREFIX: &str = "MONITTER/HERMES/1 ";

fn hermes_prompt_frame(prompt: &str) -> String {
    format!("{HERMES_PROMPT_PREFIX}{}\n{prompt}", prompt.len())
}

fn remote_runner(cli: &str, cwd: &str, args: &[String]) -> String {
    std::iter::once(posix_quote("python3"))
        .chain(std::iter::once(posix_quote("-c")))
        .chain(std::iter::once(posix_quote(REMOTE_SUPERVISOR)))
        .chain(std::iter::once(posix_quote(cwd)))
        .chain(std::iter::once(posix_quote(cli)))
        .chain(args.iter().map(|arg| posix_quote(arg)))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn isolate_child(command: &mut Command) {
    command
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .env_remove("MONITTER_ENDPOINT")
        .env_remove("MONITTER_TOKEN");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
}

/// Provider stderr is a transport diagnostic channel, not a user activity feed.
/// CLI harnesses routinely write startup, shutdown, and MCP warnings there even
/// when a turn succeeds. Keep those out of the conversation, while retaining a
/// single concise error that can help an operator diagnose a failed run.
pub(crate) fn provider_stderr_diagnostic(line: &str) -> Option<String> {
    let text = line.trim();
    if text.is_empty() {
        return None;
    }
    let upper = text.to_ascii_uppercase();
    if ["TRACE", "DEBUG", "INFO", "WARN", "WARNING"]
        .iter()
        .any(|level| {
            upper == *level
                || upper.starts_with(&format!("{level} "))
                || upper.contains(&format!(" {level} "))
        })
    {
        return None;
    }

    let lower = text.to_ascii_lowercase();
    let actionable = [
        "error",
        "fatal",
        "panic",
        "permission denied",
        "unauthorized",
        "authentication",
        "not found",
        "could not",
        "failed",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if !actionable {
        return None;
    }

    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    const LIMIT: usize = 600;
    if compact.chars().count() > LIMIT {
        Some(format!(
            "{}…",
            compact.chars().take(LIMIT).collect::<String>()
        ))
    } else {
        Some(compact)
    }
}

/// SSH writes connection and trust failures to stderr. Keep only familiar
/// operational diagnostics, rather than echoing arbitrary remote stderr into
/// the app's error surface.
pub(crate) fn ssh_stderr_diagnostic(stderr: &[u8]) -> Option<String> {
    const MARKERS: &[&str] = &[
        "host key",
        "permission denied",
        "authentication",
        "connection",
        "could not resolve",
        "name or service",
        "no route",
        "timed out",
        "refused",
        "identity file",
        "kex",
        "remote host",
        "invalid format",
        "error in libcrypto",
    ];
    const LIMIT: usize = 600;

    let details = String::from_utf8_lossy(stderr)
        .lines()
        .filter_map(|line| {
            let compact = line
                .chars()
                .filter(|character| !character.is_control() || *character == '\t')
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            (!compact.is_empty()
                && MARKERS
                    .iter()
                    .any(|marker| compact.to_ascii_lowercase().contains(marker)))
            .then_some(compact)
        })
        .collect::<Vec<_>>()
        .join(" ");
    if details.is_empty() {
        return None;
    }
    if details.chars().count() > LIMIT {
        Some(format!(
            "{}…",
            details.chars().take(LIMIT).collect::<String>()
        ))
    } else {
        Some(details)
    }
}

pub(crate) fn with_ssh_diagnostic(message: impl Into<String>, stderr: &[u8]) -> String {
    match ssh_stderr_diagnostic(stderr) {
        Some(diagnostic) => format!("{} SSH diagnostic: {diagnostic}", message.into()),
        None => message.into(),
    }
}

#[cfg(test)]
pub(crate) fn build_command(host: &Host, task: &Task) -> Result<Command, String> {
    build_command_with_collaboration(host, task, None)
}

fn build_command_with_collaboration(
    host: &Host,
    task: &Task,
    collaboration: Option<&SessionGrant>,
) -> Result<Command, String> {
    build_command_with_options(host, task, collaboration, None)
}

fn build_command_with_options(
    host: &Host,
    task: &Task,
    collaboration: Option<&SessionGrant>,
    claude_mcp_config_path: Option<&std::path::Path>,
) -> Result<Command, String> {
    build_command_with_jev_options(host, task, collaboration, None, claude_mcp_config_path, true)
}

fn build_command_with_jev_options(
    host: &Host,
    task: &Task,
    collaboration: Option<&SessionGrant>,
    jev_decisions: Option<&SessionGrant>,
    claude_mcp_config_path: Option<&std::path::Path>,
    auto_approve_monitter_mcp: bool,
) -> Result<Command, String> {
    if jev_decisions.is_some() && host.kind != "local" {
        return Err("Jev Decisions MCP is not supported on SSH hosts until a dedicated secure tunnel is available.".into());
    }
    if jev_decisions.is_some() && !matches!(task.provider.as_str(), "codex" | "claude") {
        return Err(
            "Jev Decisions MCP is only supported by local Codex, Claude, or ACP sessions.".into(),
        );
    }
    if !valid_sandbox_for_provider(&task.provider, &task.sandbox) {
        return Err("Task has an invalid provider sandbox setting.".into());
    }
    if task.cwd.trim().is_empty() {
        return Err("Task folder cannot be empty.".into());
    }
    if task.provider == "codex" && host.kind != "local" && task.codex_home.is_some() {
        return Err("A selected Codex account home can only run on this Mac, not over SSH.".into());
    }
    let local_opencode_config = if host.kind == "local" && task.provider == "opencode" {
        collaboration
            .map(|grant| {
                merge_opencode_mcp_config(
                    std::env::var("OPENCODE_CONFIG_CONTENT").ok().as_deref(),
                    &grant.endpoint,
                )
            })
            .transpose()?
    } else {
        None
    };
    let args = match task.provider.as_str() {
        "codex" => codex_args_with_jev(
            task,
            collaboration.map(|grant| grant.endpoint.as_str()),
            jev_decisions.map(|grant| grant.endpoint.as_str()),
            auto_approve_monitter_mcp,
            collaboration.map(|grant| grant.enabled_tools.as_slice()).unwrap_or(&[]),
        ),
        "claude" => {
            let mut args = adapters::claude::args(task);
            if let Some(path) = claude_mcp_config_path {
                args.extend(["--mcp-config".into(), path.to_string_lossy().into_owned()]);
                if collaboration.is_some() && auto_approve_monitter_mcp {
                    args.extend(["--allowedTools".into(), claude_tool_names(&collaboration.map(|grant| grant.enabled_tools.as_slice()).unwrap_or(&[]).to_vec())]);
                }
            } else if let Some(grant) = collaboration {
                // --mcp-config layers this config over normal Claude settings.
                // --strict-mcp-config is intentionally absent so user servers remain.
                args.extend([
                    "--mcp-config".into(),
                    claude_mcp_config(&grant.endpoint),
                ]);
                if auto_approve_monitter_mcp {
                    args.extend(["--allowedTools".into(), claude_tool_names(&grant.enabled_tools)]);
                }
            }
            args
        }
        "opencode" => adapters::opencode::args(task),
        "hermes" => adapters::hermes::args(task, &host.hermes_path, host.kind == "local"),
        _ => {
            return Err(format!(
                "Provider '{}' is not implemented in Monitter.",
                task.provider
            ));
        }
    };
    let cli = configured_path(host, &task.provider)?;
    let program = if task.provider == "hermes" {
        adapters::hermes::BRIDGE_PROGRAM
    } else {
        cli
    };
    let mut command = if host.kind == "local" {
        let executable = if task.provider == "hermes" {
            PathBuf::from(program)
        } else {
            resolve_local_provider(&task.provider, cli)?
        };
        let mut command = Command::new(executable);
        command.args(&args).current_dir(&task.cwd);
        if task.provider == "opencode" {
            // OpenCode 2.x has no --dir flag. Keep its logical directory in
            // sync with the OS cwd, even when the desktop inherited stale PWD.
            command.env("PWD", &task.cwd);
        }
        command
    } else if host.kind == "ssh" {
        let mut command = ssh_command(host);
        add_ssh_options(&mut command, host);
        command.arg(ssh_target(host)?).arg(remote_runner(
            if task.provider == "hermes" {
                adapters::hermes::BRIDGE_PROGRAM
            } else {
                remote_cli(host, &task.provider)?
            },
            &task.cwd,
            &args,
        ));
        command
    } else {
        return Err("Host kind must be local or ssh.".into());
    };
    isolate_child(&mut command);
    if host.kind == "local" {
        if task.provider == "codex" {
            crate::codex_accounts::configure_command(&mut command, task.codex_home.as_deref())?;
        }
        if let Some(grant) = collaboration {
            command.env("MONITTER_ENDPOINT", &grant.endpoint);
            command.env("MONITTER_TOKEN", &grant.token);
            if task.provider == "opencode" {
                // The documented inline config layer preserves normal config
                // sources. OpenCode exposes no verified server-only approval
                // CLI setting, so its existing permission policy is retained.
                command.env(
                    "OPENCODE_CONFIG_CONTENT",
                    local_opencode_config.as_deref().unwrap_or_default(),
                );
            }
        }
        if let Some(grant) = jev_decisions {
            command.env("MONITTER_JEV_DECISIONS_ENDPOINT", &grant.endpoint);
            command.env("MONITTER_JEV_DECISIONS_TOKEN", &grant.token);
        }
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

const OPENCODE_EXPORT_TIMEOUT: Duration = Duration::from_secs(8);
const OPENCODE_EXPORT_LIMIT: usize = 1024 * 1024;

fn opencode_export_command(host: &Host, task: &Task, session_id: &str) -> Result<Command, String> {
    let cli = configured_path(host, "opencode")?;
    let mut command = if host.kind == "local" {
        let mut command = Command::new(resolve_local_provider("opencode", cli)?);
        command
            .args(["export", session_id])
            .current_dir(&task.cwd)
            .env("PWD", &task.cwd);
        command
    } else if host.kind == "ssh" {
        let mut command = Command::new("ssh");
        add_ssh_options(&mut command, host);
        command.arg(ssh_target(host)?).arg(format!(
            "cd {} && {}",
            remote_path(&task.cwd),
            remote_exec(remote_cli(host, "opencode")?, ["export", session_id]),
        ));
        command
    } else {
        return Err("Host kind must be local or ssh.".into());
    };
    isolate_child(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    Ok(command)
}

fn read_bounded<R: Read + Send + 'static>(
    mut pipe: R,
    limit: usize,
) -> mpsc::Receiver<Result<Vec<u8>, String>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            let mut bytes = Vec::new();
            let mut buffer = [0_u8; 8192];
            loop {
                let count = pipe.read(&mut buffer).map_err(|error| error.to_string())?;
                if count == 0 {
                    break;
                }
                if bytes.len().saturating_add(count) > limit {
                    // Keep draining the process pipe, but reject an oversized
                    // transcript rather than retaining raw conversation data.
                    while pipe.read(&mut buffer).map_err(|error| error.to_string())? != 0 {}
                    return Err("OpenCode session metadata was too large to inspect safely.".into());
                }
                bytes.extend_from_slice(&buffer[..count]);
            }
            Ok(bytes)
        })();
        let _ = sender.send(result);
    });
    receiver
}

fn opencode_export_directory(
    host: &Host,
    task: &Task,
    session_id: &str,
    control: &RunControl,
) -> Result<String, String> {
    opencode_export_directory_with_timeout(host, task, session_id, control, OPENCODE_EXPORT_TIMEOUT)
}

fn opencode_export_directory_with_timeout(
    host: &Host,
    task: &Task,
    session_id: &str,
    control: &RunControl,
    timeout: Duration,
) -> Result<String, String> {
    let mut command = opencode_export_command(host, task, session_id)?;
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not inspect OpenCode session: {error}"))?;
    let stdout = read_bounded(
        child
            .stdout
            .take()
            .ok_or("Could not read OpenCode session metadata.")?,
        OPENCODE_EXPORT_LIMIT,
    );
    let stderr = read_bounded(
        child
            .stderr
            .take()
            .ok_or("Could not read OpenCode session diagnostics.")?,
        64 * 1024,
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        if control.cancelled.load(Ordering::SeqCst) {
            terminate_bounded(&mut child);
            return Err("OpenCode session inspection was cancelled.".into());
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("Could not inspect OpenCode session: {error}"))?
        {
            break status;
        }
        if Instant::now() >= deadline {
            terminate_bounded(&mut child);
            return Err("OpenCode session inspection timed out.".into());
        }
        thread::sleep(Duration::from_millis(25));
    };
    // The process has exited; give its reader threads a small independent
    // grace period to observe EOF instead of racing a just-expired deadline.
    let drain_timeout = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(250))
        .min(Duration::from_secs(1));
    let output = match stdout.recv_timeout(drain_timeout) {
        Ok(output) => output?,
        Err(_) => {
            // A descendant retaining an inherited pipe must not keep this
            // metadata probe alive after its direct child has exited.
            signal_child(&mut child, libc::SIGTERM);
            return Err("OpenCode session inspection timed out.".into());
        }
    };
    let stderr_timeout = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(250))
        .min(Duration::from_secs(1));
    let diagnostics = match stderr.recv_timeout(stderr_timeout) {
        Ok(diagnostics) => diagnostics?,
        Err(_) => {
            signal_child(&mut child, libc::SIGTERM);
            return Err("OpenCode session inspection timed out.".into());
        }
    };
    if !status.success() {
        let _ = diagnostics;
        return Err("Could not inspect OpenCode session.".into());
    }
    let value = parse_opencode_export_metadata(&output)?;
    let info = value
        .get("info")
        .ok_or("OpenCode session metadata was invalid.")?;
    if info.get("id").and_then(Value::as_str) != Some(session_id) {
        return Err("OpenCode session metadata did not match the requested session.".into());
    }
    let directory = info
        .get("directory")
        .and_then(Value::as_str)
        .filter(|directory| {
            !directory.trim().is_empty()
                && !directory.contains('\0')
                && std::path::Path::new(directory).is_absolute()
        })
        .ok_or("OpenCode session metadata did not contain an absolute folder.")?;
    Ok(directory.into())
}

/// OpenCode 1.18 writes a human-readable export banner before the JSON document.
/// Keep accepting the older JSON-only output, but only strip this known banner so
/// diagnostics or malformed output cannot be mistaken for session metadata.
fn parse_opencode_export_metadata(output: &[u8]) -> Result<Value, String> {
    if let Ok(value) = serde_json::from_slice(output) {
        return Ok(value);
    }
    let output = std::str::from_utf8(output)
        .map_err(|_| "OpenCode session metadata was invalid.".to_string())?;
    let Some((banner, json)) = output.split_once('\n') else {
        return Err("OpenCode session metadata was invalid.".into());
    };
    if !banner.trim().starts_with("Exporting session:") {
        return Err("OpenCode session metadata was invalid.".into());
    }
    serde_json::from_str(json).map_err(|_| "OpenCode session metadata was invalid.".to_string())
}

pub fn build_probe_command(host: &Host, provider: &str) -> Result<Command, String> {
    let cli = configured_path(host, provider)?;
    let mut command = if host.kind == "local" {
        let mut command = Command::new(resolve_local_provider(provider, cli)?);
        command.arg("--version");
        command
    } else if host.kind == "ssh" {
        let mut command = Command::new("ssh");
        add_ssh_options(&mut command, host);
        command
            .arg(ssh_target(host)?)
            .arg(remote_exec(remote_cli(host, provider)?, ["--version"]));
        command
    } else {
        return Err("Host kind must be local or ssh.".into());
    };
    isolate_child(&mut command);
    Ok(command)
}

pub fn resume_command(host: &Host, task: &Task, native: &str) -> Result<String, String> {
    if task.provider == "codex" && host.kind != "local" && task.codex_home.is_some() {
        return Err("A selected Codex account home can only run on this Mac, not over SSH.".into());
    }
    let cli = if host.kind == "local" {
        resolve_local_provider(&task.provider, configured_path(host, &task.provider)?)?
            .display()
            .to_string()
    } else {
        remote_cli(host, &task.provider)?.into()
    };
    let resume = match task.provider.as_str() {
        "codex" => format!("resume {}", posix_quote(native)),
        "claude" => format!("--resume {}", posix_quote(native)),
        "opencode" => format!("--session {}", posix_quote(native)),
        "hermes" => format!("--resume {}", posix_quote(native)),
        _ => {
            return Err(format!(
                "Provider '{}' has no terminal resume command.",
                task.provider
            ));
        }
    };
    let account_prefix = if task.provider == "codex" && host.kind == "local" {
        format!(
            "CODEX_HOME={} ",
            posix_quote(&crate::codex_accounts::effective_home(
                task.codex_home.as_deref()
            )?)
        )
    } else {
        String::new()
    };
    let inner = format!(
        "cd {} && {}{} {}",
        if host.kind == "ssh" {
            remote_path(&task.cwd)
        } else {
            posix_quote(&task.cwd)
        },
        account_prefix,
        if host.kind == "ssh" {
            remote_path(&cli)
        } else {
            posix_quote(&cli)
        },
        resume
    );
    if host.kind == "local" {
        return Ok(inner);
    }
    if host.kind != "ssh" {
        return Err("Host kind must be local or ssh.".into());
    }
    let mut args = vec![
        "ssh".to_string(),
        "-o".into(),
        "BatchMode=yes".into(),
        "-o".into(),
        "ConnectTimeout=8".into(),
        "-o".into(),
        "StrictHostKeyChecking=yes".into(),
    ];
    if host.port != 0 {
        args.extend(["-p".into(), host.port.to_string()]);
    }
    if !host.identity_file.trim().is_empty() {
        let identity = if let Some(rest) = host.identity_file.trim().strip_prefix("~/") {
            local_home().join(rest)
        } else {
            PathBuf::from(host.identity_file.trim())
        };
        args.extend(["-i".into(), identity.display().to_string()]);
    }
    args.push(ssh_target(host)?);
    args.push(inner);
    Ok(args
        .iter()
        .map(|arg| posix_quote(arg))
        .collect::<Vec<_>>()
        .join(" "))
}

#[derive(Default)]
pub struct Parsed {
    pub native_session_id: Option<String>,
    pub assistant: Option<String>,
    pub event: Option<(String, String, String)>,
    pub failed: bool,
}

#[derive(Clone, Default)]
pub struct NormalizedUsage {
    pub classification: String,
    pub provider_turn_id: Option<String>,
    pub tokens: UsageTokens,
    pub cost_usd: Option<f64>,
    pub duration_ms: Option<i64>,
    pub api_duration_ms: Option<i64>,
    pub provider_turns: Option<i64>,
    pub context: Option<UsageContext>,
}

fn integer(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64).filter(|v| *v >= 0)
}
fn number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.0)
}
/// The small adapter boundary used by every harness. It deliberately accepts
/// only documented numeric fields and leaves unknown provider payload intact
/// only in the diagnostic RunEvent.
pub fn normalize_usage(
    value: &Value,
    classification: &str,
    provider_turn_id: Option<String>,
) -> Option<NormalizedUsage> {
    let usage = value.get("usage").unwrap_or(value);
    let tokens = usage.get("tokens").unwrap_or(usage);
    let result = NormalizedUsage {
        classification: classification.into(),
        provider_turn_id,
        tokens: UsageTokens {
            input: integer(tokens.get("input_tokens").or_else(|| tokens.get("input"))),
            output: integer(tokens.get("output_tokens").or_else(|| tokens.get("output"))),
            cache_read: integer(
                tokens
                    .get("cache_read_input_tokens")
                    .or_else(|| tokens.get("cacheRead"))
                    .or_else(|| tokens.pointer("/cache/read")),
            ),
            cache_write: integer(
                tokens
                    .get("cache_creation_input_tokens")
                    .or_else(|| tokens.get("cacheWrite"))
                    .or_else(|| tokens.pointer("/cache/write")),
            ),
            reasoning: integer(
                tokens
                    .get("reasoning_tokens")
                    .or_else(|| tokens.get("reasoning")),
            ),
            total: integer(tokens.get("total_tokens").or_else(|| tokens.get("total"))),
        },
        cost_usd: number(
            usage
                .get("total_cost_usd")
                .or_else(|| usage.get("cost"))
                .or_else(|| usage.get("cost_usd"))
                .or_else(|| value.get("total_cost_usd")),
        ),
        duration_ms: integer(usage.get("duration_ms")),
        api_duration_ms: integer(usage.get("duration_api_ms")),
        provider_turns: integer(usage.get("num_turns")),
        context: match (integer(usage.get("used")), integer(usage.get("size"))) {
            (Some(used), Some(size)) => Some(UsageContext { used, size }),
            _ => None,
        },
    };
    (result.tokens.input.is_some()
        || result.tokens.output.is_some()
        || result.tokens.cache_read.is_some()
        || result.tokens.cache_write.is_some()
        || result.tokens.reasoning.is_some()
        || result.tokens.total.is_some()
        || result.cost_usd.is_some()
        || result.duration_ms.is_some()
        || result.api_duration_ms.is_some()
        || result.provider_turns.is_some()
        || result.context.is_some())
    .then_some(result)
}

/// Hermes' gateway exposes a request ID that must be echoed on its dedicated
/// control pipe. Other adapters have their own transport work; do not infer a
/// response protocol from a generic tool event.
fn hermes_approval(parsed: &Parsed) -> Option<(String, String, String, String)> {
    let (kind, _, detail) = parsed.event.as_ref()?;
    if kind != "approval" {
        return None;
    }
    let value: Value = serde_json::from_str(detail).ok()?;
    let request_id = value.get("requestId")?.as_str()?.trim();
    if request_id.is_empty() {
        return None;
    }
    let tool = value
        .get("tool")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Hermes tool")
        .to_owned();
    let summary = value
        .get("summary")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("Hermes requests approval")
        .to_owned();
    let detail = value
        .get("detail")
        .cloned()
        .unwrap_or(Value::Null)
        .to_string();
    Some((request_id.into(), tool, summary, detail))
}

/// Claude Code's headless SDK transport emits permission prompts as a control
/// request rather than as an assistant tool/result message. Preserve the exact
/// input that Claude supplied: an approval response may carry it back as
/// `updatedInput`, and rewriting it would authorize a different operation.
fn claude_approval(value: &Value) -> Option<(String, String, Value, String, String, String)> {
    if value.get("type").and_then(Value::as_str) != Some("control_request") {
        return None;
    }
    let request_id = value.get("request_id")?.as_str()?.trim();
    let request = value.get("request")?;
    if request.get("subtype").and_then(Value::as_str) != Some("can_use_tool")
        || request_id.is_empty()
    {
        return None;
    }
    let tool = request
        .get("tool_name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Claude tool")
        .to_owned();
    let input = request.get("input").cloned().unwrap_or(Value::Null);
    let summary = request
        .get("title")
        .or_else(|| request.get("display_name"))
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Claude requests {tool}"));
    let detail = serde_json::json!({
        "input": input.clone(),
        "description": request.get("description"),
        "decisionReason": request.get("decision_reason"),
        "decisionReasonType": request.get("decision_reason_type"),
        "toolUseId": request.get("tool_use_id"),
        "requiresUserInteraction": request.get("requires_user_interaction"),
    })
    .to_string();
    let risk = match tool.as_str() {
        "Bash" | "PowerShell" => "high",
        "Write" | "Edit" | "NotebookEdit" => "medium",
        _ => "unknown",
    }
    .to_owned();
    Some((request_id.into(), tool, input, summary, detail, risk))
}

/// Native questions belong to one active generation and exact registered owner.
/// Durable completion can precede the local idle transition, so check both.
pub(crate) fn user_question_run_is_current(
    service: &Service,
    task_id: &str,
    control: &Arc<RunControl>,
    expected_run: &str,
) -> bool {
    let Ok(data) = service.data.lock() else {
        return false;
    };
    let Ok(runs) = service.runs.lock() else {
        return false;
    };
    !control.is_cancelled()
        && control.is_active()
        && control.current_run_id().ok().as_deref() == Some(expected_run)
        && runs
            .tasks
            .get(task_id)
            .is_some_and(|owner| Arc::ptr_eq(owner, control))
        && data
            .snapshot
            .tasks
            .iter()
            .any(|task| task.id == task_id && task.status == "running")
}

fn handle_claude_user_question(
    service: Arc<Service>,
    task: String,
    control: Arc<RunControl>,
    request_id: String,
    input: Value,
    summary: String,
    detail: String,
) {
    let expected_run = match control.current_run_id() {
        Ok(run) => run,
        Err(_) => return,
    };
    let request = adapters::claude::user_question_input(&input).and_then(|interaction| {
        service.create_user_question_request(
            &task,
            &control,
            &expected_run,
            None,
            &format!("claude:{request_id}"),
            &summary,
            detail,
            interaction,
        )
    });
    // Normalize and durably reserve a bounded pending slot before spawning.
    // The stdout reader remains available to observe cancellation/process loss.
    let request = match request {
        Ok(request) => request,
        Err(_) => {
            let frame = adapters::claude::permission_response(&request_id, false, &input);
            let _ = control.send_control(&frame.to_string());
            return;
        }
    };
    thread::spawn(move || {
        let response = service.wait_for_input(&request.id, || {
            user_question_run_is_current(&service, &task, &control, &expected_run)
        });
        if response.is_err() {
            let _ = service.expire_approval_request(&request.id);
        }
        let updated =
            response.and_then(|value| adapters::claude::user_question_response(&input, &value));
        let frame = match updated {
            Ok(updated) => adapters::claude::permission_response(&request_id, true, &updated),
            Err(_) => adapters::claude::permission_response(&request_id, false, &input),
        };
        let current = user_question_run_is_current(&service, &task, &control, &expected_run);
        if current {
            if let Err(error) = control.send_control(&frame.to_string()) {
                service.record(&task, "error", "Could not apply Claude input", error);
            }
        }
    });
}

fn json_detail(value: Option<&Value>) -> String {
    value
        .map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}

fn normalized_subagent_status(status: &str) -> Option<String> {
    match status {
        "pendingInit" | "pending" | "queued" => Some("queued".into()),
        "running" | "started" | "interacted" | "inProgress" => Some("running".into()),
        "completed" => Some("completed".into()),
        "failed" | "error" => Some("error".into()),
        "interrupted" | "cancelled" | "canceled" | "closed" => Some("interrupted".into()),
        _ => None,
    }
}

/// Extract the durable sub-agent facts from Codex's collaboration items. The
/// item is intentionally parsed as JSON rather than inferred from its title:
/// the native protocol provides stable thread IDs, state and optional output.
pub fn parse_codex_subagent_updates(
    value: &Value,
    parent_task_id: &str,
) -> Vec<SubagentSessionUpdate> {
    let item = value.get("item").unwrap_or(value);
    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
    if item_type == "collabAgentToolCall" {
        let states = item.get("agentsStates").and_then(Value::as_object);
        return item
            .get("receiverThreadIds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|thread| !thread.trim().is_empty())
            .map(|thread| {
                let state = states.and_then(|states| states.get(thread));
                let raw_status = state
                    .and_then(|state| state.get("status"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                SubagentSessionUpdate {
                    id: format!("codex:{thread}"),
                    source: "codex".into(),
                    parent_task_id: parent_task_id.into(),
                    parent_thread_id: item
                        .get("senderThreadId")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned),
                    collaboration_id: None,
                    agent_path: None,
                    agent_thread_id: Some(thread.into()),
                    prompt: item
                        .get("prompt")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned),
                    model: item
                        .get("model")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned),
                    reasoning_effort: item
                        .get("reasoningEffort")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned),
                    status: normalized_subagent_status(raw_status),
                    result: state
                        .and_then(|state| state.get("message"))
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned),
                    error: None,
                    created_at: None,
                    updated_at: None,
                }
            })
            .collect();
    }
    if item_type != "subAgentActivity" {
        return vec![];
    }
    let Some(thread) = item
        .get("agentThreadId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
    else {
        return vec![];
    };
    vec![SubagentSessionUpdate {
        id: format!("codex:{thread}"),
        source: "codex".into(),
        parent_task_id: parent_task_id.into(),
        parent_thread_id: None,
        collaboration_id: None,
        agent_path: item
            .get("agentPath")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned),
        agent_thread_id: Some(thread.into()),
        prompt: None,
        model: None,
        reasoning_effort: None,
        status: item
            .get("kind")
            .and_then(Value::as_str)
            .and_then(normalized_subagent_status),
        result: None,
        error: None,
        created_at: None,
        updated_at: None,
    }]
}

/// Claude identifies a child by the Task tool-use ID, not by the root session ID.
pub fn parse_claude_subagent_updates(value: &Value, parent_task_id: &str) -> Vec<SubagentSessionUpdate> {
    if value.get("type").and_then(Value::as_str) == Some("tool_result") {
        let Some(child) = value.get("tool_use_id").and_then(Value::as_str).filter(|id| !id.trim().is_empty()) else { return vec![]; };
        let failed = value.get("is_error").and_then(Value::as_bool).unwrap_or(false);
        let detail = value.get("content").and_then(Value::as_str).map(str::to_owned);
        return vec![SubagentSessionUpdate {
            id: format!("claude:{child}"), source: "claude".into(), parent_task_id: parent_task_id.into(),
            agent_thread_id: Some(child.into()), status: Some(if failed { "error" } else { "completed" }.into()),
            result: if failed { None } else { detail.clone() }, error: if failed { detail } else { None }, ..Default::default()
        }];
    }
    let spawn = value.get("type").and_then(Value::as_str) == Some("tool_use")
        && matches!(value.get("name").and_then(Value::as_str), Some("Task" | "Agent"));
    let child = if spawn { value.get("id") } else { value.get("parent_tool_use_id") }
        .and_then(Value::as_str).filter(|id| !id.trim().is_empty());
    let Some(child) = child else { return vec![]; };
    let input = value.get("input");
    vec![SubagentSessionUpdate {
        id: format!("claude:{child}"), source: "claude".into(), parent_task_id: parent_task_id.into(),
        agent_thread_id: Some(child.into()),
        agent_path: input.and_then(|v| v.get("subagent_type")).and_then(Value::as_str).map(str::to_owned),
        prompt: input.and_then(|v| v.get("prompt")).and_then(Value::as_str).map(str::to_owned),
        model: input.and_then(|v| v.get("model")).and_then(Value::as_str).map(str::to_owned),
        status: Some("running".into()), ..Default::default()
    }]
}

/// Extract the durable sub-agent facts from an ACP agent's native subagent
/// protocol extension (currently implemented by claude-agent-acp's Task/Agent
/// tool handling). Unlike Codex, there is no separately re-queryable thread:
/// `subagent_spawned` announces identity and `subagent_state_update` reports
/// its terminal outcome; everything in between streams inline and is captured
/// by the ACP runtime directly into `Snapshot.subagentTranscripts`.
pub fn parse_acp_subagent_updates(
    value: &Value,
    parent_task_id: &str,
) -> Vec<SubagentSessionUpdate> {
    let item = value.get("item").unwrap_or(value);
    let update_kind = item
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Some(subagent_session_id) = item
        .get("subagentSessionId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
    else {
        return vec![];
    };
    match update_kind {
        "subagent_spawned" => vec![SubagentSessionUpdate {
            id: format!("acp:{subagent_session_id}"),
            source: "acp".into(),
            parent_task_id: parent_task_id.into(),
            agent_thread_id: Some(subagent_session_id.into()),
            agent_path: item
                .get("name")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            prompt: item
                .get("task")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            model: item
                .get("model")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            reasoning_effort: item
                .get("reasoningEffort")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned),
            status: Some("running".into()),
            ..Default::default()
        }],
        "subagent_state_update" => {
            let state = item.get("state").and_then(Value::as_str).unwrap_or("");
            let status = match state {
                "completed" => Some("completed".into()),
                "failed" | "disconnected" => Some("error".into()),
                "cancelled" => Some("interrupted".into()),
                _ => None,
            };
            let detail = item
                .get("detail")
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned);
            vec![SubagentSessionUpdate {
                id: format!("acp:{subagent_session_id}"),
                source: "acp".into(),
                parent_task_id: parent_task_id.into(),
                agent_thread_id: Some(subagent_session_id.into()),
                status,
                result: (state == "completed").then_some(detail.clone()).flatten(),
                error: matches!(state, "failed" | "disconnected")
                    .then(|| detail.unwrap_or_else(|| format!("ACP subagent {state}."))),
                ..Default::default()
            }]
        }
        _ => vec![],
    }
}

pub fn parse_codex_event(value: &Value) -> Parsed {
    let ty = value.get("type").and_then(Value::as_str).unwrap_or("");
    let native_session_id = ["thread_id", "threadId", "session_id", "sessionId"]
        .iter()
        .find_map(|key| value.get(key).and_then(Value::as_str).map(str::to_owned))
        .or_else(|| {
            value
                .pointer("/thread/id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    let item = value.get("item").unwrap_or(value);
    if let Some(redacted) = crate::mail_triage::redacted_tool_event(item) {
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some((
                "tool".into(),
                redacted
                    .get("tool")
                    .and_then(Value::as_str)
                    .unwrap_or("Mail tool")
                    .into(),
                redacted.to_string(),
            )),
            failed: false,
        };
    }
    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
    let text = item
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| item.get("content").and_then(Value::as_str))
        .or_else(|| value.get("text").and_then(Value::as_str))
        .map(str::to_owned);

    if !parse_codex_subagent_updates(item, "event").is_empty() {
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some((
                "subagent".into(),
                "Sub-agent activity".into(),
                item.to_string(),
            )),
            failed: false,
        };
    }

    // Computer Use returns screenshots as a real MCP result image. This is
    // distinct from a UserMessage local_image and is safe to associate with
    // the following assistant response from this same native run.
    if matches!(item_type, "McpToolCall" | "mcp_tool_call")
        && matches!(ty, "item.completed" | "item_completed")
        && matches!(
            item.get("server").and_then(Value::as_str),
            Some("cua_repl" | "mcp__cua_repl")
        )
        && item.get("tool").and_then(Value::as_str) == Some("js")
    {
        if let Some(data) = item
            .pointer("/result/content")
            .and_then(Value::as_array)
            .and_then(|content| {
                content.iter().find_map(|entry| {
                    (entry.get("type").and_then(Value::as_str) == Some("image"))
                        .then(|| entry.get("data").and_then(Value::as_str))
                        .flatten()
                })
            })
        {
            return Parsed {
                native_session_id,
                assistant: None,
                event: Some((
                    "computer_image".into(),
                    "Computer screenshot".into(),
                    data.into(),
                )),
                failed: false,
            };
        }
    }

    if matches!(item_type, "agent_message" | "assistant_message") && ty == "item.completed" {
        return Parsed {
            native_session_id,
            assistant: text.clone(),
            event: text.map(|text| ("output".into(), "Assistant response".into(), text)),
            failed: false,
        };
    }
    if item_type == "reasoning" {
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some((
                "reasoning".into(),
                "Reasoning".into(),
                text.unwrap_or_default(),
            )),
            failed: false,
        };
    }
    if matches!(
        item_type,
        "command_execution" | "mcp_tool_call" | "file_change" | "web_search"
    ) || item_type.contains("tool")
        || ty.contains("tool")
    {
        let title = item
            .get("command")
            .and_then(Value::as_str)
            .or_else(|| item.get("name").and_then(Value::as_str))
            .or_else(|| item.get("tool").and_then(Value::as_str))
            .unwrap_or(item_type);
        let detail = json_detail(
            item.get("aggregated_output")
                .or_else(|| item.get("output"))
                .or_else(|| item.get("result"))
                .or_else(|| item.get("error"))
                .or_else(|| item.get("arguments"))
                .or_else(|| item.get("changes"))
                .or_else(|| item.get("query"))
                .or_else(|| item.get("status")),
        );
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some((
                "tool".into(),
                if title.is_empty() {
                    "Tool activity".into()
                } else {
                    title.into()
                },
                detail,
            )),
            failed: false,
        };
    }
    if ty.contains("usage") || value.get("usage").is_some() {
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some((
                "usage".into(),
                "Usage updated".into(),
                json_detail(value.get("usage")),
            )),
            failed: false,
        };
    }
    if ty.contains("error") || ty.contains("failed") {
        let detail = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .or_else(|| value.get("error").and_then(Value::as_str))
            .unwrap_or("Codex reported an error");
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some(("error".into(), "Codex error".into(), detail.into())),
            failed: true,
        };
    }
    if ty.ends_with("started") || ty.ends_with("completed") {
        return Parsed {
            native_session_id,
            assistant: None,
            event: Some(("status".into(), ty.into(), String::new())),
            failed: false,
        };
    }
    Parsed {
        native_session_id,
        assistant: None,
        event: None,
        failed: false,
    }
}

pub fn parse_events(provider: &str, value: &Value) -> Vec<Parsed> {
    match provider {
        "codex" => parse_codex_events(value),
        "claude" => adapters::claude::parse_event(value),
        "opencode" => adapters::opencode::parse_event(value),
        "hermes" => adapters::hermes::parse_event(value),
        _ => Vec::new(),
    }
}

fn parse_codex_events(value: &Value) -> Vec<Parsed> {
    let mut events = vec![parse_codex_event(value)];
    let ty = value.get("type").and_then(Value::as_str).unwrap_or("");
    let item = value.get("item").unwrap_or(value);
    let server = item.get("server").and_then(Value::as_str).unwrap_or("");
    let tool = item
        .get("tool")
        .and_then(Value::as_str)
        .or_else(|| item.get("name").and_then(Value::as_str))
        .unwrap_or("");
    let is_computer = item.get("type").and_then(Value::as_str) == Some("mcp_tool_call")
        && (matches!(server, "computer-use" | "cua_repl")
            || server.contains("computer")
            || (server.contains("browser") && tool.contains("computer"))
            || tool == "computer_use");
    if is_computer && matches!(ty, "item.started" | "item.completed") {
        let phase = if ty == "item.started" {
            "started"
        } else {
            "completed"
        };
        let detail = serde_json::json!({"id": item.get("id").cloned().unwrap_or(Value::Null), "phase": phase, "tool": tool, "summary": json_detail(item.get("arguments").or_else(|| item.get("result")).or_else(|| item.get("error"))) }).to_string();
        events.push(Parsed {
            native_session_id: None,
            assistant: None,
            event: Some(("computer".into(), "Computer activity".into(), detail)),
            failed: false,
        });
    }
    events
}

#[derive(Clone, Debug)]
pub(crate) struct PendingClaudeSteer {
    pub queued_message_id: String,
    pub text: String,
    pub run_id: String,
}

pub struct RunControl {
    // Serializes stdin injection with replay/result processing. Never acquire
    // this lock inside a service data mutation.
    pub(crate) claude_pending_steers: Mutex<VecDeque<PendingClaudeSteer>>,
    pub(crate) claude_promoted_echoes: Mutex<VecDeque<String>>,
    cancelled: AtomicBool,
    // Process lifecycle is deliberately independent from the task's durable
    // status. A completed task may retain a healthy resident transport, while
    // a failed task may have no transport at all.
    lifecycle: Mutex<RuntimeLifecycle>,
    lifecycle_changed: Condvar,
    // This is a stop reason, not cancellation. Readers use it to suppress
    // automatic transport repair after the collector intentionally closes a
    // resident process.
    planned_retirement: AtomicBool,
    teardown_started: AtomicBool,
    owned_process_group: std::sync::atomic::AtomicI32,
    // A runtime with work Monitter cannot prove it owns must remain resident.
    // Adapters may hold this pin around owned background/tool work.
    acp_permission_waits: AtomicUsize,
    // Captured once the resident session is ready, before a model turn. A
    // later descendant is conservatively treated as unowned background work.
    runtime_process_baseline: Mutex<Option<HashSet<(libc::pid_t, i64)>>>,
    // Once provider activity has shown an actual tool invocation, descendants
    // must retain the original session-ready baseline. This prevents a tool
    // from making its own background child look like infrastructure.
    tool_work_observed: AtomicBool,
    runtime_launch_templates: Mutex<HashSet<Vec<(String, Vec<String>)>>>,
    runtime_ownership_capture_enabled: AtomicBool,
    runtime_background_processes: Mutex<HashSet<String>>,
    // Exact configured stdio MCP launches; never serialized (argv may be secret).
    runtime_infrastructure_launches: Mutex<Vec<(String, Vec<String>)>>,
    runtime_npm_wrapper_titles: Mutex<Vec<(String, String, Vec<String>)>>,
    runtime_config_discovered: AtomicBool,
    runtime_node_repl_specs: Mutex<Vec<(String, String, Option<String>)>>,
    // A Claude stream-json process survives between user turns. It remains in
    // the registry while its task is completed so a later message can use the
    // same native context rather than creating a --resume subprocess.
    resident: AtomicBool,
    launch_model_settings: Mutex<Option<(String, Option<crate::model::ModelSettings>, String)>>,
    /// Monitter-owned identity for the current provider turn. It is minted on
    /// every send, including later turns on resident transports.
    run_id: Mutex<String>,
    run_started_at: Mutex<i64>,
    child: Mutex<Option<Child>>,
    control_stdin: Mutex<Option<OutboundWriter>>,
    // Codex app-server is a resident JSON-RPC transport.  Keep its thread and
    // current turn separate from the generic child handle so stale
    // notifications cannot mutate a later task turn.
    app_server_thread: Mutex<Option<String>>,
    app_server_turn: Mutex<Option<String>>,
    // Never evict closed IDs: delayed native starts must not resurrect them.
    app_server_closed_turns: Mutex<HashSet<String>>,
    // SSH bootstrap expands remote `~/` without ever consulting local HOME.
    // It is transport-only state and is not persisted into Task snapshots.
    app_server_cwd: Mutex<Option<String>>,
    app_server_next_request: Mutex<i64>,
    app_server_turn_requests: Mutex<HashSet<i64>>,
    app_server_native_turn_requests: Mutex<HashMap<i64, NativeTurnCommand>>,
    app_server_pending_native_turn: Mutex<Option<NativeTurnCommand>>,
    // Retain timed-out queries until their response arrives: a late reply is
    // still correlated even after its caller has dropped the receiver.
    app_server_queries: Mutex<HashMap<i64, mpsc::SyncSender<Value>>>,
    // Steers share the current turn instead of beginning a new one. Keep the
    // durable queue record and its expected native turn together so the
    // reader can either confirm the send or safely return it to the queue.
    app_server_steer_requests: Mutex<HashMap<i64, AppServerSteerRequest>>,
    // ACP harnesses may expose steering through a bounded, namespaced
    // extension, not the Codex app-server method. Keep its request correlation
    // separate so a generic ACP response cannot be mistaken for a provider
    // turn completion.
    acp_steer_requests: Mutex<HashMap<i64, AcpSteerRequest>>,
    acp_config_requests: Mutex<HashSet<i64>>,
    // A later ACP turn is reserved before its optional model configuration is
    // sent. This makes the config acknowledgement a real ordering barrier and
    // prevents two UI sends from racing into the same resident transport.
    acp_turn_reserved: Mutex<bool>,
    acp_prompt_after_config: Mutex<Option<String>>,
    mcp_fingerprint: Mutex<Option<String>>,
    acp_session_result: Mutex<Option<Value>>,
    acp_slash_commands: Mutex<Vec<crate::model::SlashCommand>>,
    acp_steer_method: Mutex<Option<String>>,
    app_server_instance_id: String,
    acp_transport: AtomicBool,
    acp_control: Mutex<Option<OutboundWriter>>,
    auxiliary: Mutex<Vec<Child>>,
    remote_supervised: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RuntimePhase {
    Dormant,
    Active,
    Idle { since: Instant },
    Retiring,
}

#[derive(Debug)]
struct RuntimeLifecycle {
    phase: RuntimePhase,
    resume_supported: bool,
    retiring_idle_since: Option<Instant>,
    inflight_events: usize,
}

/// Keeps one reader record inside its ownership fence until all durable event
/// writes for that record have returned. Retirement cannot claim in between.
pub(crate) struct RuntimeEventPermit {
    control: Arc<RunControl>,
}

impl Drop for RuntimeEventPermit {
    fn drop(&mut self) {
        if let Ok(mut lifecycle) = self.control.lifecycle.lock() {
            lifecycle.inflight_events = lifecycle.inflight_events.saturating_sub(1);
            self.control.lifecycle_changed.notify_all();
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AppServerSteerRequest {
    pub queued_message_id: String,
    pub expected_turn_id: String,
}

#[derive(Clone, Debug)]
pub(crate) struct AcpSteerRequest {
    pub queued_message_id: String,
    pub expected_turn_id: String,
    pub client_request_id: String,
    pub method: String,
    pub prompt: String,
    pub attempts: u16,
}

pub(crate) const ACP_STEER_READY_RETRY_LIMIT: u16 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NativeTurnCommand {
    Compact,
    Review,
}

fn codex_native_turn_frame(
    thread_id: &str,
    request_id: i64,
    command: NativeTurnCommand,
    arguments: &str,
) -> Result<Value, String> {
    let (method, params) = match command {
        NativeTurnCommand::Compact => {
            if !arguments.trim().is_empty() {
                return Err("/compact does not take arguments.".into());
            }
            (
                "thread/compact/start",
                serde_json::json!({"threadId": thread_id}),
            )
        }
        NativeTurnCommand::Review => {
            let target = if arguments.trim().is_empty() {
                serde_json::json!({"type":"uncommittedChanges"})
            } else {
                serde_json::json!({"type":"custom","instructions":arguments.trim()})
            };
            (
                "review/start",
                serde_json::json!({"threadId": thread_id, "delivery":"inline", "target":target}),
            )
        }
    };
    Ok(serde_json::json!({"id":request_id,"method":method,"params":params}))
}

fn runtime_launch_chain(
    root: libc::pid_t,
    mut pid: libc::pid_t,
    launches: &HashMap<libc::pid_t, crate::process_metrics::RetirementLaunch>,
) -> Option<Vec<(String, Vec<String>)>> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(pid) || seen.len() > 128 { return None; }
        let launch = launches.get(&pid)?;
        chain.push((launch.executable.clone(), launch.arguments.clone()));
        if pid == root { break; }
        pid = launch.parent_pid;
    }
    chain.reverse();
    Some(chain)
}

impl RunControl {
    /// PID of the owned child process currently attached to this run.
    pub(crate) fn root_pid(&self) -> Option<libc::pid_t> {
        self.child
            .lock()
            .ok()?
            .as_ref()
            .map(Child::id)
            .map(|pid| pid as libc::pid_t)
    }

    #[cfg(test)]
    pub(crate) fn work_log_fixture_child(&self, child: Child) {
        *self.child.lock().unwrap()=Some(child);
    }
    #[cfg(test)]
    pub(crate) fn work_log_stop_fixture_child(&self) {
        if let Some(mut child)=self.child.lock().unwrap().take() {let _=child.kill();let _=child.wait();}
    }
    pub(crate) fn work_log_root(&self) -> Option<(libc::pid_t,i64)> {
        let mut guard=self.child.lock().ok()?;let child=guard.as_mut()?;
        if child.try_wait().ok()?.is_some(){return None}
        let pid=child.id() as libc::pid_t;
        let started=crate::process_metrics::work_log_process_started_at(pid)?;
        if child.try_wait().ok()?.is_some(){return None}
        Some((pid,started))
    }

    pub fn new(remote_supervised: bool) -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            lifecycle: Mutex::new(RuntimeLifecycle {
                phase: RuntimePhase::Dormant,
                resume_supported: false,
                retiring_idle_since: None,
                inflight_events: 0,
            }),
            lifecycle_changed: Condvar::new(),
            planned_retirement: AtomicBool::new(false),
            teardown_started: AtomicBool::new(false),
            owned_process_group: std::sync::atomic::AtomicI32::new(0),
            acp_permission_waits: AtomicUsize::new(0),
            runtime_process_baseline: Mutex::new(None),
            tool_work_observed: AtomicBool::new(false),
            runtime_launch_templates: Mutex::new(HashSet::new()),
            runtime_ownership_capture_enabled: AtomicBool::new(true),
            runtime_background_processes: Mutex::new(HashSet::new()),
            runtime_infrastructure_launches: Mutex::new(Vec::new()),
            runtime_npm_wrapper_titles: Mutex::new(Vec::new()),
            runtime_config_discovered: AtomicBool::new(false),
            runtime_node_repl_specs: Mutex::new(Vec::new()),
            resident: AtomicBool::new(false),
            launch_model_settings: Mutex::new(None),
            run_id: Mutex::new(crate::model::id()),
            run_started_at: Mutex::new(crate::model::now()),
            child: Mutex::new(None),
            control_stdin: Mutex::new(None),
            app_server_thread: Mutex::new(None),
            app_server_turn: Mutex::new(None),
            app_server_closed_turns: Mutex::new(HashSet::new()),
            app_server_cwd: Mutex::new(None),
            app_server_next_request: Mutex::new(10),
            app_server_turn_requests: Mutex::new(HashSet::new()),
            app_server_native_turn_requests: Mutex::new(HashMap::new()),
            app_server_pending_native_turn: Mutex::new(None),
            app_server_queries: Mutex::new(HashMap::new()),
            app_server_steer_requests: Mutex::new(HashMap::new()),
            claude_pending_steers: Mutex::new(VecDeque::new()),
            claude_promoted_echoes: Mutex::new(VecDeque::new()),
            acp_steer_requests: Mutex::new(HashMap::new()),
            acp_config_requests: Mutex::new(HashSet::new()),
            acp_turn_reserved: Mutex::new(false),
            acp_prompt_after_config: Mutex::new(None),
            mcp_fingerprint: Mutex::new(None),
            acp_session_result: Mutex::new(None),
            acp_slash_commands: Mutex::new(Vec::new()),
            acp_steer_method: Mutex::new(None),
            app_server_instance_id: crate::model::id(),
            acp_transport: AtomicBool::new(false),
            acp_control: Mutex::new(None),
            auxiliary: Mutex::new(Vec::new()),
            remote_supervised,
        })
    }

    pub(crate) fn set_mcp_fingerprint(&self, fingerprint: Option<String>) {
        if let Ok(mut value) = self.mcp_fingerprint.lock() {
            *value = fingerprint;
        }
    }

    pub(crate) fn mcp_fingerprint(&self) -> Option<String> {
        self.mcp_fingerprint
            .lock()
            .ok()
            .and_then(|value| value.clone())
    }

    pub fn cancel(&self) {
        self.reserve_cancellation();
        if self.acp_transport.load(Ordering::SeqCst) {
            // ACP's reader owns session/cancel. It waits for outstanding
            // permission workers to write their mandatory cancelled response
            // before it emits that native cancellation and tears down.
            return;
        }
        // Never hold a service/run lock behind a potentially blocked pipe
        // write. Queue the advisory interrupt at priority, close admission,
        // and signal the child immediately; process teardown is what interrupts
        // a writer already blocked in the kernel.
        let thread_id = self
            .app_server_thread
            .try_lock()
            .ok()
            .and_then(|v| v.clone());
        let turn_id = self.app_server_turn.try_lock().ok().and_then(|v| v.clone());
        let writer = self
            .control_stdin
            .try_lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(writer) = writer {
            if let (Some(thread_id), Some(turn_id)) = (thread_id, turn_id) {
                let frame = serde_json::json!({
                    "id": 0,
                    "method": "turn/interrupt",
                    "params": {"threadId": thread_id, "turnId": turn_id}
                });
                let _ = writer.enqueue(&frame.to_string(), WritePriority::Control);
            }
            writer.close();
        }
        if self.remote_supervised {
            self.cleanup_auxiliary();
            return;
        }
        if let Ok(mut slot) = self.child.lock() {
            if let Some(child) = slot.as_mut() {
                signal_child(child, libc::SIGINT);
            }
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Fence this exact runtime from later turns without performing I/O.
    /// Service mutations use this while holding data -> runs, then invoke
    /// `cancel` only after their durable write and waiter notifications.
    pub(crate) fn reserve_cancellation(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Reserve this owner for a new provider turn. Existing startup paths may
    /// call this while already active; the important atomic boundary is that a
    /// collector which has claimed retirement cannot be overtaken by a send.
    pub(crate) fn begin_run(&self) -> Result<(String, i64), String> {
        if self.is_cancelled() {
            return Err("This runtime has been cancelled.".into());
        }
        {
            let mut lifecycle = self
                .lifecycle
                .lock()
                .map_err(|_| "Monitter runtime lifecycle lock failed.".to_string())?;
            if lifecycle.phase == RuntimePhase::Retiring {
                return Err(
                    "This runtime is retiring; wait for its owned teardown before sending again."
                        .into(),
                );
            }
            if self.is_cancelled() {
                return Err("This runtime has been cancelled.".into());
            }
            lifecycle.phase = RuntimePhase::Active;
            lifecycle.retiring_idle_since = None;
        }
        let started_at = crate::model::now();
        *self
            .run_id
            .lock()
            .map_err(|_| "Monitter run identity lock failed.".to_string())? = crate::model::id();
        *self
            .run_started_at
            .lock()
            .map_err(|_| "Monitter run identity lock failed.".to_string())? = started_at;
        Ok((self.current_run_id()?, started_at))
    }

    /// Record idleness after the caller has durably completed the turn. The
    /// first timestamp wins so read-only polling cannot extend collection.
    pub(crate) fn mark_idle(&self) {
        if let Ok(mut lifecycle) = self.lifecycle.lock() {
            if lifecycle.phase == RuntimePhase::Active {
                lifecycle.phase = RuntimePhase::Idle {
                    since: Instant::now(),
                };
            }
        }
    }

    pub(crate) fn set_resume_supported(&self, supported: bool) {
        if let Ok(mut lifecycle) = self.lifecycle.lock() {
            lifecycle.resume_supported = supported;
        }
    }

    pub(crate) fn begin_event_processing(self: &Arc<Self>) -> Option<RuntimeEventPermit> {
        let mut lifecycle = self.lifecycle.lock().ok()?;
        if lifecycle.phase == RuntimePhase::Retiring || self.is_planned_retirement() {
            return None;
        }
        lifecycle.inflight_events = lifecycle.inflight_events.saturating_add(1);
        Some(RuntimeEventPermit {
            control: Arc::clone(self),
        })
    }

    pub(crate) fn acp_permission_wait_started(&self) {
        self.acp_permission_waits.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn acp_permission_wait_finished(&self) {
        let _ =
            self.acp_permission_waits
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
                    value.checked_sub(1)
                });
    }

    /// Lets the ACP reader preserve required permission responses before it
    /// sends session/cancel. This is intentionally bounded and uses no
    /// service locks; cancellation itself remains fenced immediately.
    pub(crate) fn wait_for_acp_permission_waits(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.acp_permission_waits.load(Ordering::SeqCst) == 0 {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Capture the exact owned process tree while the harness is session-ready
    /// and before its first prompt. Sampling failures fail closed: a runtime
    /// without a verified baseline is never idle-collected.
    pub(crate) fn capture_runtime_process_baseline(&self) -> Result<(), String> {
        let root = self
            .child
            .lock()
            .map_err(|_| "Monitter provider child lock failed.".to_string())?
            .as_ref()
            .map(Child::id)
            .map(|pid| pid as libc::pid_t)
            .ok_or("Resident provider process is not available for ownership capture.")?;
        self.capture_runtime_process_baseline_for_pid(root)
    }

    fn capture_runtime_process_baseline_for_pid(&self, root: libc::pid_t) -> Result<(), String> {
        // Keep ownership locks in the same order as collector refreshes.
        let mut owned = self.runtime_process_baseline.lock()
            .map_err(|_| "Monitter runtime ownership lock failed.".to_string())?;
        if !self.runtime_ownership_capture_enabled.load(Ordering::SeqCst) {
            return Err("Runtime startup ownership readiness was not verified.".into());
        }
        let baseline = crate::process_metrics::retirement_process_tree(root)?
            .into_iter()
            .collect::<HashSet<_>>();
        let launches = baseline.iter().filter_map(|&(pid, start)| {
            crate::process_metrics::retirement_launch(pid, start).map(|launch| (pid, launch))
        }).collect::<HashMap<_, _>>();
        let templates = baseline.iter().filter_map(|&(pid, _)| {
            runtime_launch_chain(root, pid, &launches)
        }).collect();
        *self.runtime_launch_templates.lock()
            .map_err(|_| "Monitter runtime launch ownership lock failed.".to_string())? = templates;
        *owned = Some(baseline);
        Ok(())
    }

    fn resolve_runtime_command(&self, command: &str) -> Result<std::path::PathBuf, String> {
        if !command.contains('/') {
            if let Some(root) = self.root_pid() {
                if let Ok(tree) = crate::process_metrics::retirement_process_tree(root) {
                    if let Some((_, start)) = tree.iter().find(|(pid, _)| *pid == root) {
                        if let Some(path) = crate::process_metrics::retirement_runtime_path(root, *start) {
                            for directory in path {
                                let candidate = std::path::Path::new(&directory).join(command);
                                if let Ok(path) = crate::acp_discovery::resolve_command(&candidate.to_string_lossy()) { return Ok(path); }
                            }
                        }
                    }
                }
            }
        }
        crate::acp_discovery::resolve_command(command)
    }

    /// Resolve existing npm cache package bins without executing npm or
    /// installing anything. Unsupported invocation forms remain pinned.
    fn cached_npm_launches(program: &str, args: &[String], runtime_node: Option<&str>) -> Vec<(String, Vec<String>)> {
        let name = std::path::Path::new(program).file_name().and_then(|name| name.to_str()).unwrap_or("");
        let mut invocation = args;
        if name == "npm" {
            if invocation.first().map(String::as_str) != Some("exec") { return Vec::new() }
            invocation = &invocation[1..];
        } else if name != "npx" { return Vec::new() }
        while invocation.first().is_some_and(|arg| matches!(arg.as_str(), "-y" | "--yes" | "--")) { invocation = &invocation[1..]; }
        let Some(first) = invocation.first() else { return Vec::new() };
        let (spec, explicit_bin, tail_args) = if let Some(package) = first.strip_prefix("--package=") {
            let Some(bin) = invocation.get(1).filter(|bin| !bin.starts_with('-') && !bin.contains('/')) else { return Vec::new() };
            (package, Some(bin.as_str()), &invocation[2..])
        } else { (first.as_str(), None, &invocation[1..]) };
        if spec.starts_with('-') || spec.contains('/') && !spec.starts_with('@') { return Vec::new() }
        let version_index = if spec.starts_with('@') { spec[1..].rfind('@').map(|index| index + 1) } else { spec.rfind('@') };
        let (package, version) = version_index.map(|index| (&spec[..index], Some(&spec[index+1..]))).unwrap_or((spec, None));
        if package.split('/').any(|part| part.is_empty() || part == "." || part == "..")
            || package.starts_with('@') && package.split('/').count() != 2 { return Vec::new() }
        let Ok(node) = crate::acp_discovery::resolve_command(runtime_node.unwrap_or("node")) else { return Vec::new() };
        let node = std::fs::canonicalize(&node).unwrap_or(node).to_string_lossy().into_owned();
        let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
        let cache = std::path::PathBuf::from(home).join(".npm/_npx");
        let Ok(entries) = std::fs::read_dir(cache) else { return Vec::new() };
        let mut result = Vec::new();
        for entry in entries.flatten().take(256) {
            let directory = entry.path().join("node_modules").join(package);
            let Ok(bytes) = std::fs::read(directory.join("package.json")) else { continue };
            if bytes.len() > 1024 * 1024 { continue; }
            let Ok(metadata) = serde_json::from_slice::<Value>(&bytes) else { continue };
            if metadata.get("name").and_then(Value::as_str) != Some(package) { continue; }
            if let Some(version) = version {
                // Tags/ranges cannot prove which cached version was selected.
                if version != "latest" && metadata.get("version").and_then(Value::as_str) != Some(version) { continue; }
            }
            let default_bin_name = explicit_bin.unwrap_or_else(|| package.rsplit('/').next().unwrap_or(package));
            let bin_name = metadata.get("bin").and_then(Value::as_object)
                .filter(|bins| explicit_bin.is_none() && !bins.contains_key(default_bin_name) && bins.len() == 1)
                .and_then(|bins| bins.keys().next()).map(String::as_str).unwrap_or(default_bin_name);
            let bin = match metadata.get("bin") {
                Some(Value::String(bin)) => Some(bin.as_str()),
                Some(Value::Object(bins)) => bins.get(bin_name).and_then(Value::as_str).or_else(|| {
                    (explicit_bin.is_none() && bins.len() == 1).then(|| bins.values().next().and_then(Value::as_str)).flatten()
                }),
                _ => None,
            };
            let Some(bin) = bin else { continue };
            let Ok(script) = std::fs::canonicalize(directory.join(bin)) else { continue };
            let Ok(package_root) = std::fs::canonicalize(&directory) else { continue };
            if !script.starts_with(package_root) { continue; }
            let mut tail = tail_args.to_vec();
            if tail.first().map(String::as_str) == Some("--") { tail.remove(0); }
            tail.insert(0, script.to_string_lossy().into_owned());
            // npm's installed @npmcli/promise-spawn uses sh -c and
            // escape.sh for arguments; libnpmexec quotes the bin name.
            // Reject characters requiring complicated cleanup transformations.
            let safe_tail = if tail_args.first().map(String::as_str) == Some("--") { &tail_args[1..] } else { tail_args };
            if safe_tail.iter().all(|arg| !arg.contains('\'')) {
                let mut command = format!("'{bin_name}'");
                for arg in safe_tail {
                    command.push(' ');
                    if arg.is_empty() || arg.chars().any(|ch| "\t\n\r \"#$&'()*;<>?\\`|~".contains(ch)) {
                        command.push('\''); command.push_str(arg); command.push('\'');
                    } else { command.push_str(arg); }
                }
                if let Ok(shell) = crate::acp_discovery::resolve_command("sh") {
                    let shell = std::fs::canonicalize(&shell).unwrap_or(shell).to_string_lossy().into_owned();
                    result.push((shell, vec!["-c".into(), command]));
                }
            }
            result.push((node.clone(), tail));
        }
        result
    }

    /// Map a configured script's simple shebang into the actual process
    /// executable and argv. Shell/env option parsing is deliberately rejected.
    fn script_launch(program: &str, args: &[String]) -> Option<(String, Vec<String>)> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(program).ok()?.take(4096).read_to_end(&mut bytes).ok()?;
        let line = std::str::from_utf8(&bytes).ok()?.lines().next()?;
        let parts = line.strip_prefix("#!")?.split_whitespace().collect::<Vec<_>>();
        let interpreter = match parts.as_slice() {
            [interpreter] => *interpreter,
            ["/usr/bin/env", interpreter] if !interpreter.starts_with('-') => *interpreter,
            _ => return None,
        };
        let executable = crate::acp_discovery::resolve_command(interpreter).ok()?;
        let executable = std::fs::canonicalize(&executable).unwrap_or(executable).to_string_lossy().into_owned();
        let mut arguments = vec![std::fs::canonicalize(program).ok()?.to_string_lossy().into_owned()];
        arguments.extend_from_slice(args);
        Some((executable, arguments))
    }

    fn npm_wrapper_titles(program: &str, args: &[String], bins: &[(String, Vec<String>)]) -> Vec<(String, String, Vec<String>)> {
        let name = std::path::Path::new(program).file_name().and_then(|name| name.to_str()).unwrap_or("");
        let mut invocation = args;
        if name == "npm" {
            if invocation.first().map(String::as_str) != Some("exec") { return Vec::new() }
            invocation = &invocation[1..];
        } else if name != "npx" { return Vec::new() }
        while invocation.first().is_some_and(|arg| matches!(arg.as_str(), "-y" | "--yes")) { invocation = &invocation[1..]; }
        // Only simple positional invocations have an unambiguous npm title;
        // npm scrubs flags/credentials and may truncate longer titles.
        let command = match invocation {
            [command] if !command.starts_with('-') => command,
            [package, command] if package.starts_with("--package=") && !command.starts_with('-') => command,
            _ => return Vec::new(),
        };
        let title = format!("npm exec {command}");
        bins.iter().filter(|(_, argv)| argv.first().is_some_and(|arg| std::path::Path::new(arg).is_absolute()))
            .map(|(executable, argv)| (executable.clone(), title.clone(), argv.clone())).collect()
    }

    pub(crate) fn set_runtime_infrastructure_launches(&self, launches: Vec<(String, Vec<String>)>) {
        if let Ok(mut current) = self.runtime_infrastructure_launches.lock() {
            current.clear();
            let Ok(mut titles) = self.runtime_npm_wrapper_titles.lock() else { return };
            titles.clear();
            for (program, args) in launches {
                let bins = Self::cached_npm_launches(&program, &args, self.resolve_runtime_command("node").ok().as_deref().and_then(|path| path.to_str()));
                titles.extend(Self::npm_wrapper_titles(&program, &args, &bins));
                current.extend(bins);
                if let Some(script) = Self::script_launch(&program, &args) { current.push(script); }
                let executable = std::fs::canonicalize(&program).map(|path| path.to_string_lossy().into_owned()).unwrap_or(program);
                current.push((executable, args));
            }
        }
    }

    pub(crate) fn extend_runtime_infrastructure_launches_from_config(&self, response: &Value) {
        if !response.get("config").is_some_and(Value::is_object) { return; }
        self.runtime_config_discovered.store(true, Ordering::SeqCst);
        let Some(servers) = response.pointer("/config/mcp_servers").and_then(Value::as_object) else { return };
        let Ok(mut launches) = self.runtime_infrastructure_launches.lock() else { return };
        for server in servers.values() {
            if server.get("enabled").and_then(Value::as_bool) == Some(false) { continue; }
            let Some(command) = server.get("command").and_then(Value::as_str) else { continue };
            let Ok(executable) = self.resolve_runtime_command(command) else { continue };
            let args = match server.get("args") {
                None => Vec::new(),
                Some(Value::Array(args)) if args.iter().all(Value::is_string) => args.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                _ => continue,
            };
            let program = executable.to_string_lossy().into_owned();
            if std::path::Path::new(command).file_name().and_then(|name| name.to_str()) == Some("uvx") {
                let mut expanded = vec!["tool".into(), "uvx".into()];
                expanded.extend(args.clone());
                // uvx is an installed bootstrap that reexecs its paired uv binary.
                // Resolve only that sibling, never an unrelated PATH executable.
                let paired_uv = executable.with_file_name("uv");
                let expanded_executable = std::fs::canonicalize(&paired_uv)
                    .unwrap_or_else(|_| std::fs::canonicalize(&executable).unwrap_or(executable.clone()));
                let launch = (expanded_executable.to_string_lossy().into_owned(), expanded);
                if !launches.contains(&launch) { launches.push(launch); }
            }
            if executable.file_name().and_then(|name| name.to_str()) == Some("node_repl") {
                if let Some(node) = server.pointer("/env/NODE_REPL_NODE_PATH").and_then(Value::as_str).and_then(|path| self.resolve_runtime_command(path).ok()).and_then(|path| std::fs::canonicalize(path).ok()) {
                    let codex = server.pointer("/env/CODEX_CLI_PATH").and_then(Value::as_str).and_then(|path| self.resolve_runtime_command(path).ok()).and_then(|path| std::fs::canonicalize(path).ok()).map(|path| path.to_string_lossy().into_owned());
                    if let Ok(mut specs) = self.runtime_node_repl_specs.lock() {
                        let spec = (std::fs::canonicalize(&executable).unwrap_or(executable.clone()).to_string_lossy().into_owned(), node.to_string_lossy().into_owned(), codex);
                        if !specs.contains(&spec) { specs.push(spec); }
                    }
                }
            }
            let bins = Self::cached_npm_launches(&program, &args, self.resolve_runtime_command("node").ok().as_deref().and_then(|path| path.to_str()));
            if let Ok(mut titles) = self.runtime_npm_wrapper_titles.lock() {
                for title in Self::npm_wrapper_titles(&program, &args, &bins) {
                    if !titles.contains(&title) { titles.push(title); }
                }
            }
            for launch in bins.into_iter()
                .chain(Self::script_launch(&program, &args))
                .chain(Some((std::fs::canonicalize(&executable).unwrap_or(executable).to_string_lossy().into_owned(), args))) {
                if !launches.contains(&launch) { launches.push(launch); }
            }
        }
    }

    fn chrome_package(bin_args: &[String]) -> Option<(String, String)> {
        let script = std::path::Path::new(bin_args.first()?);
        for directory in script.ancestors().skip(1).take(6) {
            let Ok(bytes) = std::fs::read(directory.join("package.json")) else { continue };
            let Ok(metadata) = serde_json::from_slice::<Value>(&bytes) else { continue };
            if metadata.get("name").and_then(Value::as_str) != Some("chrome-devtools-mcp") { continue; }
            let version = metadata.get("version")?.as_str()?.to_owned();
            let watchdog = std::fs::canonicalize(directory.join("build/src/telemetry/watchdog/main.js")).ok()?.to_string_lossy().into_owned();
            return Some((watchdog, version));
        }
        None
    }

    fn chrome_title_proved(launch: &crate::process_metrics::RetirementLaunch, pid: libc::pid_t,
        current: &[(libc::pid_t, i64)], bin_args: &[String]) -> bool {
        if launch.arguments.first().map(String::as_str) != Some("chrome-devtools-mcp")
            || !launch.arguments[1..].iter().all(String::is_empty) { return false; }
        let Some((watchdog, version)) = Self::chrome_package(bin_args) else { return false };
        current.iter().any(|&(child_pid, started)| {
            let Some(child) = crate::process_metrics::retirement_launch(child_pid, started) else { return false };
            child.parent_pid == pid && child.executable == launch.executable
                && child.arguments.get(1..) == Some([watchdog.clone(), format!("--parent-pid={pid}"), format!("--app-version={version}"), "--os-type=2".into()].as_slice())
        })
    }

    fn embedded_runtime_worker(repl: &str, script: &str, kind: &str) -> bool {
        let Ok(bytes) = std::fs::read(script) else { return false };
        if bytes.len() < 4096 || bytes.len() > 1024 * 1024 { return false; }
        let (header, ending): (&[u8], &[u8]) = match kind {
            "kernel.js" => (b"// Node-based kernel for node_repl.\n", b"  runtime.settle(message);\n});\n"),
            "trusted-worker.js" => (b"// Trusted service host. JSONL on stdout is reserved for the Rust supervisor.\n", b"  handleNodeReplMessage(message);\n});\n"),
            _ => return false,
        };
        if !bytes.starts_with(header) || !bytes.ends_with(ending) { return false; }
        std::fs::read(repl).ok().is_some_and(|binary| binary.windows(bytes.len()).any(|candidate| candidate == bytes))
    }

    fn configured_auxiliary_matches(&self, launch: &crate::process_metrics::RetirementLaunch,
        identity: (libc::pid_t, i64), root: libc::pid_t, current: &[(libc::pid_t, i64)],
        configured: &[(String, Vec<String>)]) -> bool {
        let parent_identity = current.iter().find(|(pid, _)| *pid == launch.parent_pid).copied();
        let parent = parent_identity.and_then(|(pid, start)| crate::process_metrics::retirement_launch(pid, start));
        let argv = launch.arguments.get(1..).unwrap_or_default();
        if launch.parent_pid == root && argv.iter().all(String::is_empty) {
            if let Some(root_launch) = parent.as_ref() {
                let sibling = std::path::Path::new(&root_launch.executable).with_file_name("codex-code-mode-host");
                if std::path::Path::new(&root_launch.executable).file_name().and_then(|name| name.to_str()) == Some("codex")
                    && std::fs::canonicalize(sibling).ok().is_some_and(|path| path.to_string_lossy() == launch.executable) { return true; }
            }
        }
        if let Some(parent) = parent.as_ref() {
            if self.runtime_node_repl_specs.lock().ok().is_some_and(|specs| specs.iter().any(|(repl, node, codex)| {
                if parent.executable != *repl { return false; }
                if codex.as_ref() == Some(&launch.executable) && argv == ["app-server", "--listen", "stdio://"] { return true; }
                if launch.executable != *node { return false; }
                let script = match argv {
                    [flag, script, session_flag, session, cwd_flag, cwd] if flag == "--experimental-vm-modules" && session_flag == "--session-id" && !session.is_empty() && cwd_flag == "--working-dir" && std::path::Path::new(cwd).is_absolute() => Some((script, "kernel.js")),
                    [script, cwd] if std::path::Path::new(cwd).is_absolute() => Some((script, "trusted-worker.js")),
                    _ => None,
                };
                let Some((script, expected)) = script else { return false };
                if std::path::Path::new(script).file_name().and_then(|name| name.to_str()) != Some(expected) { return false; }
                Self::embedded_runtime_worker(repl, script, expected)
            })) { return true; }
            // uv's generated console entrypoint must have the configured package
            // name/version and exact remaining argv, plus its own interpreter.
            let parent_args = parent.arguments.get(1..).unwrap_or_default();
            if configured.iter().any(|(exe, args)| *exe == parent.executable && args.as_slice() == parent_args)
                && parent_args.get(0).map(String::as_str) == Some("tool") && parent_args.get(1).map(String::as_str) == Some("uvx") {
                if let Some(spec) = parent_args.get(2) {
                    let (package, version) = spec.rsplit_once('@').map(|(name, version)| (name, Some(version))).unwrap_or((spec.as_str(), None));
                    if let Some(script) = argv.first() {
                        let path = std::path::Path::new(script);
                        if path.file_name().and_then(|name| name.to_str()) == Some(package) && argv.get(1..) == parent_args.get(3..) {
                            if let Some((interpreter, expected)) = Self::script_launch(script, &argv[1..]) {
                                if interpreter == launch.executable && expected == argv {
                                    if let Some(environment) = path.parent().and_then(|bin| bin.parent()) {
                                        let lib = environment.join("lib");
                                        if std::fs::read_dir(lib).ok().is_some_and(|versions| versions.flatten().any(|python| {
                                            std::fs::read_dir(python.path().join("site-packages")).ok().is_some_and(|entries| entries.flatten().any(|entry| {
                                                if !entry.file_name().to_string_lossy().ends_with(".dist-info") { return false; }
                                                let Ok(metadata) = std::fs::read_to_string(entry.path().join("METADATA")) else { return false };
                                                metadata.lines().any(|line| line.strip_prefix("Name: ").is_some_and(|name| name.replace('_', "-") == package.replace('_', "-")))
                                                    && version.is_none_or(|version| version == "latest" || metadata.lines().any(|line| line == format!("Version: {version}")))
                                                    && std::fs::read_to_string(entry.path().join("entry_points.txt")).ok().is_some_and(|text| text.lines().any(|line| line.starts_with(&format!("{package} = "))))
                                            }))
                                        })) { return true; }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Chrome rewrites its argv. Its exact package watchdog proves both
        // the package's canonical code and concrete parent identity/version.
        configured.iter().any(|(exe, args)| *exe == launch.executable && (
            Self::chrome_title_proved(launch, identity.0, current, args)
            || Self::chrome_package(args).is_some_and(|(watchdog, version)| parent.as_ref().is_some_and(|parent| {
                parent.arguments.first().map(String::as_str) == Some("chrome-devtools-mcp")
                    && parent.arguments[1..].iter().all(String::is_empty)
                    && argv == [watchdog, format!("--parent-pid={}", launch.parent_pid), format!("--app-version={version}"), "--os-type=2".into()]
            }))
        ))
    }

    /// Adopt only exact configured MCP executable/argv identities directly
    /// spawned through verified infrastructure parents. Descendants must each
    /// match an exact configured or installed package-bin launch; never adopt
    /// an entire matching subtree (MCPs may spawn background user work).
    pub(crate) fn refresh_configured_runtime_infrastructure(&self) -> Result<usize, String> {
        let lifecycle = self.lifecycle.lock().map_err(|_| "Runtime lifecycle unavailable.")?;
        if !matches!(lifecycle.phase, RuntimePhase::Idle { .. }) || lifecycle.inflight_events != 0
            || self.has_pending_runtime_request() || self.has_app_server_turn_request()
            || self.acp_permission_waits.load(Ordering::SeqCst) != 0 || self.is_cancelled() {
            return Ok(0);
        }
        let root = self.root_pid().ok_or("Runtime root unavailable.")?;
        let launches = self.runtime_infrastructure_launches.lock().map_err(|_| "Runtime launch ownership unavailable.")?;
        let mut baseline = self.runtime_process_baseline.lock().map_err(|_| "Runtime ownership unavailable.")?;
        let current = crate::process_metrics::retirement_process_tree(root)?;
        if baseline.is_none() {
            if !self.runtime_config_discovered.load(Ordering::SeqCst) { return Ok(0); }
            let root_identity = current.iter().find(|(pid, _)| *pid == root).copied().ok_or("Runtime root identity unavailable.")?;
            // A failed startup inventory cannot authorize a broad snapshot.
            // Recover from the owned root and individually configured launches.
            *baseline = Some([root_identity].into_iter().collect());
        }
        let baseline = baseline.as_mut().unwrap();
        let mut adopted = 0;
        for &identity in &current {
            if baseline.contains(&identity) { continue; }
            let Some(launch) = crate::process_metrics::retirement_launch(identity.0, identity.1) else { continue };
            let parent_verified = current.iter().find(|(pid, _)| *pid == launch.parent_pid)
                .is_some_and(|identity| baseline.contains(identity));
            let mut arguments = launch.arguments.get(1..).unwrap_or_default().to_vec();
            // Node may retain the package .bin symlink as argv[1]. Compare its
            // canonical script identity rather than guessing package names.
            if let Some(script) = arguments.first_mut() {
                if let Ok(path) = std::fs::canonicalize(&*script) { *script = path.to_string_lossy().into_owned(); }
            }
            let exact_launch = launches.iter().any(|(executable, args)| launch.executable == *executable && arguments == *args);
            // npm overwrites argv with a security-scrubbed process title.
            // Require the exact configured title AND a direct child matching
            // that package's canonical installed bin before trusting it.
            let npm_wrapper = self.runtime_npm_wrapper_titles.lock().ok().is_some_and(|titles| titles.iter().any(|(executable, title, bin_args)| {
                launch.executable == *executable && launch.arguments.first() == Some(title)
                    && launch.arguments[1..].iter().all(String::is_empty)
                    && current.iter().any(|&(pid, started)| {
                        let Some(child) = crate::process_metrics::retirement_launch(pid, started) else { return false };
                        if child.parent_pid != identity.0 || child.executable != *executable { return false; }
                        let mut argv = child.arguments.get(1..).unwrap_or_default().to_vec();
                        if let Some(script) = argv.first_mut() {
                            if let Ok(path) = std::fs::canonicalize(&*script) { *script = path.to_string_lossy().into_owned(); }
                        }
                        argv == *bin_args || Self::chrome_title_proved(&child, pid, &current, bin_args)
                    })
            }));
            let auxiliary = self.configured_auxiliary_matches(&launch, identity, root, &current, &launches);
            if parent_verified && (exact_launch || npm_wrapper || auxiliary) {
                baseline.insert(identity);
                adopted += 1;
            }
        }
        if !self.runtime_ownership_capture_enabled.load(Ordering::SeqCst)
            && current.iter().all(|identity| baseline.contains(identity)) {
            self.record_runtime_launch_templates(root, baseline)?;
            self.runtime_ownership_capture_enabled.store(true, Ordering::SeqCst);
        }
        Ok(adopted)
    }

    pub(crate) fn disable_runtime_process_baseline(&self) {
        self.runtime_ownership_capture_enabled.store(false, Ordering::SeqCst);
        if let Ok(mut baseline) = self.runtime_process_baseline.lock() {
            *baseline = None;
            if let Ok(mut templates) = self.runtime_launch_templates.lock() {
                templates.clear();
            }
        }
    }

    fn record_runtime_launch_templates(
        &self,
        root: libc::pid_t,
        identities: &HashSet<(libc::pid_t, i64)>,
    ) -> Result<(), String> {
        let launches = identities.iter().filter_map(|&(pid, start)| {
            crate::process_metrics::retirement_launch(pid, start).map(|launch| (pid, launch))
        }).collect::<HashMap<_, _>>();
        self.runtime_launch_templates.lock()
            .map_err(|_| "Monitter runtime launch ownership lock failed.".to_string())?
            .extend(identities.iter().filter_map(|&(pid, _)| runtime_launch_chain(root, pid, &launches)));
        Ok(())
    }

    /// Native PTY identifiers are provider handles, not OS PIDs. A command
    /// without an exit code may outlive a completed model turn; keep its owner
    /// until an authoritative item update confirms exit/failure.
    pub(crate) fn observe_runtime_command(&self, item: &Value) {
        if item.get("type").and_then(Value::as_str) != Some("commandExecution") { return; }
        let Some(process) = item.get("processId").and_then(Value::as_str).filter(|id| !id.is_empty()) else { return };
        let Ok(mut processes) = self.runtime_background_processes.lock() else { return };
        let terminal = item.get("exitCode").is_some_and(|exit| !exit.is_null())
            || item.get("status").and_then(Value::as_str).is_some_and(|status| matches!(status, "failed" | "declined"));
        if terminal { processes.remove(process); } else { processes.insert(process.to_owned()); }
    }

    /// Claude background jobs can outlive the result for the foreground turn.
    /// Keep the resident owner until the CLI reports a terminal task status.
    fn observe_claude_background_task(&self, value: &Value) {
        if value.get("type").and_then(Value::as_str) != Some("system") { return; }
        let subtype = value.get("subtype").and_then(Value::as_str).unwrap_or("");
        if !matches!(subtype, "task_started" | "task_progress" | "task_updated" | "task_notification") { return; }
        let Some(task_id) = value.get("task_id").and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 512) else { return };
        let status = value.pointer("/patch/status").or_else(|| value.get("status"))
            .and_then(Value::as_str);
        let terminal = status.is_some_and(|status| matches!(status, "completed" | "failed" | "stopped" | "killed"));
        let key = format!("claude-task:{task_id}");
        let Ok(mut processes) = self.runtime_background_processes.lock() else { return };
        if terminal {
            processes.remove(&key);
        } else if matches!(subtype, "task_started" | "task_progress")
            || status.is_some_and(|status| matches!(status, "pending" | "running" | "paused")) {
            processes.insert(key);
        }
    }

    pub(crate) fn observe_runtime_command_exit(&self, item: &Value) {
        if item.get("type").and_then(Value::as_str) != Some("commandExecution") { return; }
        let terminal = item.get("exitCode").is_some_and(|exit| !exit.is_null())
            || item.get("status").and_then(Value::as_str).is_some_and(|status| matches!(status, "failed" | "declined"));
        if !terminal { return; }
        if let Some(process) = item.get("processId").and_then(Value::as_str) {
            if let Ok(mut processes) = self.runtime_background_processes.lock() { processes.remove(process); }
        }
    }

    /// Freeze descendant ownership after the provider reports tool work. The
    /// baseline lock serializes this with a no-tool infrastructure refresh.
    pub(crate) fn mark_tool_work_observed(&self) {
        let Ok(_baseline) = self.runtime_process_baseline.lock() else {
            // A poisoned ownership lock already fails retirement closed.
            return;
        };
        self.tool_work_observed.store(true, Ordering::SeqCst);
    }

    /// Some configured MCP/provider helpers start lazily after session setup.
    /// A completed no-tool turn may refresh that infrastructure baseline. Once
    /// any tool activity is observed this permanently refuses to refresh, so a
    /// tool-created descendant continues to pin the resident runtime.
    ///
    /// This performs process inspection and callers must invoke it outside
    /// service/data/run-registry locks.
    pub(crate) fn refresh_runtime_process_baseline_if_no_tool_work(&self) -> Result<bool, String> {
        let root = self
            .child
            .lock()
            .map_err(|_| "Monitter provider child lock failed.".to_string())?
            .as_ref()
            .map(Child::id)
            .map(|pid| pid as libc::pid_t)
            .ok_or("Resident provider process is not available for ownership capture.")?;
        let mut baseline = self
            .runtime_process_baseline
            .lock()
            .map_err(|_| "Monitter runtime ownership lock failed.".to_string())?;
        if !self.runtime_ownership_capture_enabled.load(Ordering::SeqCst) {
            return Ok(false);
        }
        if self.tool_work_observed.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let refreshed = crate::process_metrics::retirement_process_tree(root)?
            .into_iter()
            .collect::<HashSet<_>>();
        self.record_runtime_launch_templates(root, &refreshed)?;
        // Keep earlier identities as well: a verified startup helper may
        // have detached since capture, but teardown still owns its lifetime.
        baseline.get_or_insert_with(HashSet::new).extend(refreshed);
        Ok(true)
    }

    /// Adopt the current descendant identities for explicitly authorized idle
    /// retirement, including idle computer-use/MCP helpers after tool work.
    /// Active turns and tracked background jobs must never enter this path.
    /// This owner must remain conclusively idle. Holding the lifecycle lock across the
    /// sample prevents a later send from changing the owner to Active between
    /// the no-tool check and ownership capture. This is deliberately stricter
    /// than the completed-turn refresh above: collectors run concurrently
    /// with new accepted sends.
    pub(crate) fn refresh_runtime_process_baseline_while_idle(
        &self,
    ) -> Result<bool, String> {
        if self.is_cancelled()
            || self.acp_permission_waits.load(Ordering::SeqCst) != 0
            || self.has_app_server_turn_request()
            || self.has_pending_runtime_request()
        {
            return Ok(false);
        }
        let lifecycle = self
            .lifecycle
            .lock()
            .map_err(|_| "Monitter runtime lifecycle lock failed.".to_string())?;
        if !matches!(lifecycle.phase, RuntimePhase::Idle { .. })
            || lifecycle.inflight_events != 0 || !lifecycle.resume_supported
        {
            return Ok(false);
        }
        let root = self
            .child
            .lock()
            .map_err(|_| "Monitter provider child lock failed.".to_string())?
            .as_ref()
            .map(Child::id)
            .map(|pid| pid as libc::pid_t)
            .ok_or("Resident provider process is not available for ownership capture.")?;
        let mut baseline = self
            .runtime_process_baseline
            .lock()
            .map_err(|_| "Monitter runtime ownership lock failed.".to_string())?;
        // The user authorizes retiring every quiescent owner descendant. This
        // exact PID/start sample is taken under lifecycle + ownership locks,
        // not inferred from names or a process group. Pending native background
        // jobs are excluded by has_pending_runtime_request above.
        let refreshed = crate::process_metrics::retirement_process_tree(root)?
            .into_iter().collect::<HashSet<_>>();
        self.record_runtime_launch_templates(root, &refreshed)?;
        baseline.get_or_insert_with(HashSet::new).extend(refreshed);
        self.runtime_ownership_capture_enabled.store(true, Ordering::SeqCst);
        drop(baseline);
        drop(lifecycle);
        Ok(true)
    }

    /// This deliberately does OS I/O and must be called outside service/data
    /// locks. New descendants or a failed sample mean retirement is unsafe.
    pub(crate) fn retirement_process_tree_is_safe(&self) -> bool {
        if !self.runtime_ownership_capture_enabled.load(Ordering::SeqCst) { return false; }
        let root = match self.child.lock() {
            Ok(child) => child.as_ref().map(Child::id).map(|pid| pid as libc::pid_t),
            Err(_) => return false,
        };
        let Some(root) = root else {
            return cfg!(test);
        };
        let baseline = match self.runtime_process_baseline.lock() {
            Ok(value) => value.clone(),
            Err(_) => return false,
        };
        let Some(baseline) = baseline else {
            return false;
        };
        match crate::process_metrics::retirement_process_tree(root) {
            Ok(current) => current
                .into_iter()
                .all(|identity| baseline.contains(&identity)),
            Err(_) => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn retirement_diagnostic(&self) -> String {
        let root = self.child.lock().unwrap().as_ref().map(Child::id);
        format!(
            "phase={:?} cancelled={} permissions={} pending={} tool_work={} baseline={:?} current={:?}",
            self.lifecycle.lock().unwrap(),
            self.is_cancelled(),
            self.acp_permission_waits.load(Ordering::SeqCst),
            self.has_pending_runtime_request(),
            self.tool_work_observed.load(Ordering::SeqCst),
            self.runtime_process_baseline.lock().unwrap(),
            root.map(|pid| crate::process_metrics::retirement_process_tree(pid as libc::pid_t)),
        )
    }

    /// Redacted owner-local diagnostics only. No thread IDs, prompts, command
    /// arguments, environment or credentials. OS inspection stays outside
    /// service locks; this is a sample, never authority to retire a runtime.
    #[cfg(feature = "experimental-gpui")]
    pub(crate) fn idle_retirement_status(&self, now: Instant) -> Value {
        let Ok(lifecycle) = self.lifecycle.lock() else {
            return serde_json::json!({"state":"unavailable"});
        };
        let (state, idle_ms) = match lifecycle.phase {
            RuntimePhase::Dormant => ("dormant", None),
            RuntimePhase::Active => ("active", None),
            RuntimePhase::Idle { since } => ("idle", Some(now.saturating_duration_since(since).as_millis().min(u64::MAX as u128) as u64)),
            RuntimePhase::Retiring => ("retiring", None),
        };
        let resume_supported = lifecycle.resume_supported;
        let event_count = lifecycle.inflight_events;
        drop(lifecycle);
        let baseline = self.runtime_process_baseline.lock().ok().and_then(|value| value.clone());
        let unknown_process_count = self.root_pid().and_then(|root| crate::process_metrics::retirement_process_tree(root).ok())
            .and_then(|current| baseline.as_ref().map(|known| current.iter().filter(|identity| !known.contains(identity)).count()));
        let background_tool_processes = self.runtime_background_processes.lock().map(|processes| processes.len()).ok();
        let pending_approval = self.acp_permission_waits.load(Ordering::SeqCst) != 0;
        let pending_request = self.has_app_server_turn_request() || self.has_pending_runtime_request();
        let mut pin_reasons = Vec::new();
        if !self.runtime_ownership_capture_enabled.load(Ordering::SeqCst) { pin_reasons.push("startupOwnershipUnverified"); }
        if !resume_supported { pin_reasons.push("resumeUnsupported"); }
        if pending_approval { pin_reasons.push("pendingApproval"); }
        if pending_request { pin_reasons.push("pendingWorkRequest"); }
        if background_tool_processes.is_some_and(|count| count != 0) { pin_reasons.push("backgroundToolProcess"); }
        if event_count != 0 { pin_reasons.push("protocolEventInFlight"); }
        if self.is_cancelled() { pin_reasons.push("cancelledOwner"); }
        match unknown_process_count {
            Some(count) if count != 0 => pin_reasons.push("unknownLiveDescendants"),
            None => pin_reasons.push("ownershipUninspectable"),
            _ => {}
        }
        serde_json::json!({
            "backgroundToolProcesses": background_tool_processes,
            "pinReasons": pin_reasons,
            "unknownProcessCount": unknown_process_count,
            "state": state, "idleForMs": idle_ms,
            "rootPid": self.root_pid(), "resumeSupported": resume_supported,
            "eventCount": event_count,
            "pendingApproval": self.acp_permission_waits.load(Ordering::SeqCst) != 0,
            "pendingRequest": self.has_app_server_turn_request() || self.has_pending_runtime_request(),
            "cancelled": self.is_cancelled(),
            "toolWorkObserved": self.tool_work_observed.load(Ordering::SeqCst),
            "processTreeVerified": self.retirement_process_tree_is_safe(),
        })
    }

    /// Atomically claim an eligible idle runtime for planned retirement. The
    /// service still performs durable queue/request checks under its
    /// data-then-runs lock; these local checks fence in-flight protocol work.
    pub(crate) fn try_retire_idle(&self, now: Instant, timeout: Duration) -> bool {
        if self.is_cancelled()
            || self.acp_permission_waits.load(Ordering::SeqCst) != 0
            || self.has_app_server_turn_request()
            || self.has_pending_runtime_request()
        {
            return false;
        }
        let Ok(mut lifecycle) = self.lifecycle.lock() else {
            return false;
        };
        let RuntimePhase::Idle { since } = lifecycle.phase else {
            return false;
        };
        if lifecycle.inflight_events != 0
            || !lifecycle.resume_supported
            || now.saturating_duration_since(since) <= timeout
        {
            return false;
        }
        lifecycle.phase = RuntimePhase::Retiring;
        lifecycle.retiring_idle_since = Some(since);
        self.teardown_started.store(false, Ordering::SeqCst);
        self.planned_retirement.store(true, Ordering::SeqCst);
        true
    }

    fn has_pending_runtime_request(&self) -> bool {
        self.has_pending_claude_steers()
            || self.runtime_background_processes.lock().map(|processes| !processes.is_empty()).unwrap_or(true)
            || self.current_app_server_turn().is_some()
            || self
                .acp_turn_reserved
                .lock()
                .map(|value| *value)
                .unwrap_or(true)
            || self
                .acp_prompt_after_config
                .lock()
                .map(|value| value.is_some())
                .unwrap_or(true)
            || self
                .acp_config_requests
                .lock()
                .map(|value| !value.is_empty())
                .unwrap_or(true)
            || self
                .app_server_steer_requests
                .lock()
                .map(|value| !value.is_empty())
                .unwrap_or(true)
            || self
                .acp_steer_requests
                .lock()
                .map(|value| !value.is_empty())
                .unwrap_or(true)
    }

    pub(crate) fn is_retiring(&self) -> bool {
        self.lifecycle
            .lock()
            .map(|lifecycle| lifecycle.phase == RuntimePhase::Retiring)
            .unwrap_or(true)
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.lifecycle
            .lock()
            .map(|lifecycle| matches!(lifecycle.phase, RuntimePhase::Idle { .. }))
            .unwrap_or(false)
    }

    /// Cheap prefilter before process inspection. Retirement still rechecks
    /// the clock and all lifecycle guards when it claims this owner.
    pub(crate) fn idle_timeout_elapsed(&self, now: Instant, timeout: Duration) -> bool {
        self.lifecycle
            .lock()
            .map(|lifecycle| match lifecycle.phase {
                RuntimePhase::Idle { since } => now.saturating_duration_since(since) > timeout,
                _ => false,
            })
            .unwrap_or(false)
    }

    /// A resident transport may be retained after an interrupted durable task
    /// while its replacement session/resume handshake is still active.
    /// Restart admission must fail closed if lifecycle state cannot be read.
    pub(crate) fn restart_has_active_work(&self) -> Result<bool, String> {
        let lifecycle = self.lifecycle.lock()
            .map_err(|_| "Monitter runtime lifecycle lock failed.".to_string())?;
        Ok(lifecycle.phase == RuntimePhase::Active
            || self.acp_permission_waits.load(Ordering::SeqCst) != 0)
    }

    pub(crate) fn is_active(&self) -> bool {
        self.lifecycle
            .lock()
            .map(|lifecycle| lifecycle.phase == RuntimePhase::Active)
            .unwrap_or(false)
    }

    pub(crate) fn is_planned_retirement(&self) -> bool {
        self.planned_retirement.load(Ordering::SeqCst)
    }

    /// Wait outside service locks for a collector-owned teardown/release.
    pub(crate) fn wait_for_teardown(&self, timeout: Duration) -> Result<(), String> {
        let lifecycle = self
            .lifecycle
            .lock()
            .map_err(|_| "Monitter runtime lifecycle lock failed.".to_string())?;
        let (lifecycle, _) = self
            .lifecycle_changed
            .wait_timeout_while(lifecycle, timeout, |value| {
                value.phase == RuntimePhase::Retiring
            })
            .map_err(|_| "Monitter runtime lifecycle wait failed.".to_string())?;
        if lifecycle.phase == RuntimePhase::Retiring {
            return Err("Runtime teardown is still in progress.".into());
        }
        Ok(())
    }

    /// Must be called only after the service has pointer-checked registry
    /// release and `retire_owned` has reaped all owned resources. A teardown
    /// failure intentionally leaves the runtime fenced in Retiring.
    pub(crate) fn finish_retirement(&self) {
        if let Ok(mut lifecycle) = self.lifecycle.lock() {
            if lifecycle.phase == RuntimePhase::Retiring {
                lifecycle.phase = RuntimePhase::Dormant;
                lifecycle.retiring_idle_since = None;
                self.lifecycle_changed.notify_all();
            }
        }
    }

    /// Undo a reservation only before pipes/processes are touched. This keeps
    /// an ownership-inspection race conservative without fencing a healthy
    /// runtime forever; its original continuous-idle timestamp is retained.
    pub(crate) fn abort_retirement(&self) -> bool {
        if self.teardown_started.load(Ordering::SeqCst) {
            return false;
        }
        let Ok(mut lifecycle) = self.lifecycle.lock() else {
            return false;
        };
        if lifecycle.phase != RuntimePhase::Retiring {
            return false;
        }
        let since = lifecycle
            .retiring_idle_since
            .take()
            .unwrap_or_else(Instant::now);
        lifecycle.phase = RuntimePhase::Idle { since };
        self.planned_retirement.store(false, Ordering::SeqCst);
        self.lifecycle_changed.notify_all();
        true
    }
    pub(crate) fn has_pending_claude_steers(&self) -> bool {
        self.claude_pending_steers.try_lock().map(|p| !p.is_empty()).unwrap_or(true)
    }

    pub(crate) fn current_run_id(&self) -> Result<String, String> {
        self.run_id
            .lock()
            .map(|id| id.clone())
            .map_err(|_| "Monitter run identity lock failed.".to_string())
    }
    pub(crate) fn run_started_at(&self) -> Result<i64, String> {
        self.run_started_at
            .lock()
            .map(|at| *at)
            .map_err(|_| "Monitter run identity lock failed.".to_string())
    }

    /// Sends a provider control frame only while this run still owns an
    /// intentionally persistent stdin channel. This is never used to inject
    /// another user prompt into a completed or unrelated process.
    pub(crate) fn send_control(&self, frame: &str) -> Result<(), String> {
        if self.acp_transport.load(Ordering::SeqCst) {
            let writer = self
                .acp_control
                .lock()
                .map_err(|_| "ACP control queue unavailable.".to_string())?
                .clone()
                .ok_or("ACP control channel is closed.")?;
            return writer.send(frame, WritePriority::Normal, Duration::from_secs(5));
        }
        if self.cancelled.load(Ordering::SeqCst) {
            return Err("Task was stopped before the approval response could be sent.".into());
        }
        let writer = self
            .control_stdin
            .lock()
            .map_err(|_| "Monitter provider control lock failed.".to_string())?
            .clone()
            .ok_or("This provider run has no interactive approval channel.")?;
        writer.send(frame, WritePriority::Normal, Duration::from_secs(5))
    }

    /// Queue an ACP control frame and wait only for its writer to flush it.
    /// This is used for the final session/cancel after pending permission
    /// outcomes have been emitted.
    pub(crate) fn send_acp_control_flushed(
        &self,
        frame: &str,
        timeout: Duration,
    ) -> Result<(), String> {
        let writer = self
            .acp_control
            .lock()
            .map_err(|_| "ACP control queue unavailable.".to_string())?
            .clone()
            .ok_or("ACP control channel is closed.")?;
        writer.send(frame, WritePriority::Control, timeout)
    }

    /// Start another turn on an already initialized app-server transport.  The
    /// caller only uses this after `is_resident`; it never falls back to an
    /// uncertain one-shot `exec resume` invocation.
    pub(crate) fn send_user_turn(&self, prompt: &str) -> Result<(), String> {
        self.send_user_turn_with_task(prompt, None)
    }

    /// Starts a resident Codex turn with the task's latest saved settings.
    /// Callers that have refreshed the task snapshot should use this variant;
    /// Claude continues to use `send_user_turn` and its native stream frame.
    pub(crate) fn send_user_turn_with_task(
        &self,
        prompt: &str,
        task: Option<&Task>,
    ) -> Result<(), String> {
        let thread_id = self
            .app_server_thread
            .lock()
            .map_err(|_| "Codex app-server state lock failed.".to_string())?
            .clone();
        // Claude's pre-existing stream-json resident transport shares this
        // method. It has no app-server thread ID and must retain its native
        // frame instead of receiving a JSON-RPC turn/start request.
        let Some(thread_id) = thread_id else {
            return self.send_control(&adapters::claude::user_frame(prompt).to_string());
        };
        let request_id = {
            let mut next = self
                .app_server_next_request
                .lock()
                .map_err(|_| "Codex app-server request lock failed.".to_string())?;
            let id = *next;
            *next = next.saturating_add(1);
            id
        };
        let mut params = serde_json::json!({
            "threadId": thread_id,
            "input": [{"type":"text", "text":prompt, "text_elements": []}]
        });
        if let Some(task) = task {
            self.record_launch_model_settings(task);
            let cwd = self.app_server_cwd().unwrap_or_else(|| task.cwd.clone());
            params["cwd"] = Value::String(cwd.clone());
            params["approvalPolicy"] = Value::String(
                if task.sandbox == "yolo" {
                    "never"
                } else {
                    "on-request"
                }
                .into(),
            );
            params["sandboxPolicy"] = match task.sandbox.as_str() {
                "workspace-write" => {
                    serde_json::json!({"type":"workspaceWrite","writableRoots":[cwd],"networkAccess":false,"excludeTmpdirEnvVar":false,"excludeSlashTmp":false})
                }
                "yolo" => serde_json::json!({"type":"dangerFullAccess"}),
                _ => serde_json::json!({"type":"readOnly","networkAccess":false}),
            };
            params["model"] = if task.model.trim().is_empty() {
                Value::Null
            } else {
                Value::String(task.model.clone())
            };
            if let Some(settings) = &task.model_settings {
                if let Some(effort) = &settings.reasoning_effort {
                    params["effort"] = Value::String(effort.clone());
                }
                if let Some(fast) = settings.fast_mode {
                    params["serviceTierForTurn"] =
                        Value::String(if fast { "priority" } else { "default" }.into());
                }
            }
        }
        let frame = serde_json::json!({
            "id": request_id,
            "method": "turn/start",
            "params": params
        });
        self.app_server_turn_requests
            .lock()
            .map_err(|_| "Codex app-server request lock failed.".to_string())?
            .insert(request_id);
        if let Err(error) = self.send_control(&frame.to_string()) {
            let _ = self.take_app_server_turn_request(request_id);
            return Err(error);
        }
        Ok(())
    }

    fn next_app_server_request_id(&self) -> Result<i64, String> {
        let mut next = self
            .app_server_next_request
            .lock()
            .map_err(|_| "Codex app-server request lock failed.".to_string())?;
        let id = *next;
        *next = next.saturating_add(1);
        Ok(id)
    }

    /// Send a Codex operation that creates a real provider turn without
    /// disguising it as model text. The resident reader owns response/event
    /// correlation and completes the same durable Monitter turn.
    pub(crate) fn send_codex_native_turn(
        &self,
        command: NativeTurnCommand,
        arguments: &str,
    ) -> Result<(), String> {
        let thread_id = self
            .current_app_server_thread()
            .ok_or("Codex is still starting; this command is not ready yet.")?;
        let request_id = self.next_app_server_request_id()?;
        let frame = codex_native_turn_frame(&thread_id, request_id, command, arguments)?;
        self.app_server_native_turn_requests
            .lock()
            .map_err(|_| "Codex command request lock failed.".to_string())?
            .insert(request_id, command);
        self.set_pending_native_turn(command);
        if let Err(error) = self.send_control(&frame.to_string()) {
            let _ = self.take_app_server_native_turn_request(request_id);
            let _ = self.take_pending_native_turn();
            return Err(error);
        }
        Ok(())
    }

    /// Issue a bounded, read-only request on the existing Codex transport.
    /// The app-server reader remains the only stdout consumer.
    pub(crate) fn query_app_server(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let request_id = self.next_app_server_request_id()?;
        let (sender, receiver) = mpsc::sync_channel(1);
        {
            let mut queries = self
                .app_server_queries
                .lock()
                .map_err(|_| "Codex query request lock failed.".to_string())?;
            // Never evict issued IDs: late responses must remain recognizable.
            // Bound stalled transports by refusing more queries instead.
            if queries.len() >= 128 {
                return Err("Codex app-server has too many unanswered queries.".into());
            }
            queries.insert(request_id, sender);
        }
        let frame = serde_json::json!({"id":request_id,"method":method,"params":params});
        if let Err(error) = self.send_control(&frame.to_string()) {
            let _ = self.take_app_server_query(request_id);
            return Err(error);
        }
        let response = match receiver.recv_timeout(timeout) {
            Ok(response) => response,
            Err(_) => {
                // The request was sent. Keep its ID until the sole reader
                // consumes the reply; sending to this dropped receiver is
                // harmless and must not fail the active model turn.
                return Err(format!("Codex app-server {method} request timed out."));
            }
        };
        if let Some(error) = response.pointer("/error/message").and_then(Value::as_str) {
            return Err(format!("Codex app-server {method} failed: {error}"));
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Timed-out reads retain correlation until the sole reader consumes them.
    /// Background observers wait for drainage before retrying this owner.
    pub(crate) fn pending_app_server_query_count(&self) -> Result<usize, String> {
        self.app_server_queries
            .lock()
            .map(|queries| queries.len())
            .map_err(|_| "Codex query request lock failed.".into())
    }

    /// Append a user follow-up to the current Codex app-server turn. Unlike a
    /// normal resident send this must not call `begin_run`, alter task
    /// settings, or clear the current turn identity.
    pub(crate) fn send_app_server_steer(
        &self,
        prompt: &str,
        queued_message_id: String,
    ) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("Task was stopped before the follow-up could be steered.".into());
        }
        let thread_id = self
            .current_app_server_thread()
            .ok_or("Codex is still starting; the follow-up cannot be steered yet.")?;
        let expected_turn_id = self
            .current_app_server_turn()
            .ok_or("Codex has no active turn to steer.")?;
        let request_id = {
            let mut next = self
                .app_server_next_request
                .lock()
                .map_err(|_| "Codex app-server request lock failed.".to_string())?;
            let id = *next;
            *next = next.saturating_add(1);
            id
        };
        let frame = serde_json::json!({
            "id": request_id,
            "method": "turn/steer",
            "params": {
                "threadId": thread_id,
                "expectedTurnId": expected_turn_id,
                "input": [{"type": "text", "text": prompt, "text_elements": []}]
            }
        });
        let request = AppServerSteerRequest {
            queued_message_id,
            expected_turn_id,
        };
        self.app_server_steer_requests
            .lock()
            .map_err(|_| "Codex app-server steering lock failed.".to_string())?
            .insert(request_id, request);
        if let Err(error) = self.send_control(&frame.to_string()) {
            let _ = self.take_app_server_steer_request(request_id);
            return Err(error);
        }
        Ok(())
    }

    /// Start a later ACP prompt on the owned resident stdio transport. ACP has
    /// no universal resume command; the session id is established by its
    /// initialize/session handshake and all prompt data stays on stdin.
    pub(crate) fn send_acp_turn(&self, prompt: &str, task: &Task) -> Result<(), String> {
        {
            let mut reserved = self
                .acp_turn_reserved
                .lock()
                .map_err(|_| "ACP turn reservation lock failed.".to_string())?;
            if *reserved {
                return Err("An ACP turn is already pending for this task.".into());
            }
            *reserved = true;
        }
        if let Err(error) = self.send_acp_turn_reserved(prompt, task) {
            self.clear_acp_turn_reservation();
            return Err(error);
        }
        Ok(())
    }

    /// Send a follow-up through the exact bounded ACP steering extension
    /// advertised during initialize. Unknown or merely similarly named methods
    /// are never called.
    pub(crate) fn send_acp_steer(
        &self,
        prompt: &str,
        queued_message_id: String,
    ) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("Task was stopped before the follow-up could be steered.".into());
        }
        let method = self
            .acp_steer_method
            .lock()
            .map_err(|_| "ACP steering capability lock failed.".to_string())?
            .clone()
            .ok_or("This ACP session did not advertise live steering.")?;
        let expected_turn_id = self
            .current_app_server_turn()
            .filter(|turn| turn.starts_with("acp:"))
            .ok_or("ACP has no active prompt to steer.")?;
        let client_request_id = crate::model::id();
        self.send_acp_steer_request(AcpSteerRequest {
            queued_message_id,
            expected_turn_id,
            client_request_id,
            method,
            prompt: prompt.to_string(),
            attempts: 0,
        })
    }

    fn send_acp_steer_request(&self, request: AcpSteerRequest) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("Task was stopped before the follow-up could be steered.".into());
        }
        let advertised = self
            .acp_steer_method
            .lock()
            .map_err(|_| "ACP steering capability lock failed.".to_string())?
            .clone();
        if advertised.as_deref() != Some(request.method.as_str()) {
            return Err("The ACP steering capability changed before delivery.".into());
        }
        let session_id = self
            .current_app_server_thread()
            .ok_or("ACP is still starting; the follow-up cannot be steered yet.")?;
        if self.current_app_server_turn().as_deref() != Some(request.expected_turn_id.as_str()) {
            return Err("The ACP prompt ended before the follow-up could be steered.".into());
        }
        let request_id = self.next_app_server_request_id()?;
        self.acp_steer_requests
            .lock()
            .map_err(|_| "ACP steering request lock failed.".to_string())?
            .insert(request_id, request.clone());
        let frame = crate::acp_protocol::request(
            serde_json::json!(request_id),
            &request.method,
            serde_json::json!({
                "sessionId": session_id,
                "text": request.prompt,
                "clientRequestId": request.client_request_id,
                "expectedTurnId": request.expected_turn_id,
            }),
        )
        .to_string();
        if let Err(error) = self.send_control(&frame) {
            let _ = self.take_acp_steer_request(request_id);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn retry_acp_steer(&self, mut request: AcpSteerRequest) -> Result<(), String> {
        if request.attempts >= ACP_STEER_READY_RETRY_LIMIT {
            return Err("The ACP prompt did not become steerable before the retry limit.".into());
        }
        request.attempts += 1;
        self.send_acp_steer_request(request)
    }

    fn send_acp_turn_reserved(&self, prompt: &str, task: &Task) -> Result<(), String> {
        // Recovery owns the same resident slot while it reloads the saved
        // session. A newly accepted explicit user send waits through the
        // bounded handshake rather than falling through to a competing run or
        // writing to the retired stdin queue.
        // Recovery can consume a cold provider initialization plus saved
        // session loading. Share ACP's phase bounds instead of encoding a
        // shorter loop count that rejects a healthy 60-second initialize.
        let deadline = Instant::now()
            + crate::acp_runtime::INITIALIZE_TIMEOUT
            + crate::acp_runtime::SESSION_TIMEOUT
            + Duration::from_secs(5);
        let session_id = loop {
            let session_id = self
                .app_server_thread
                .lock()
                .map_err(|_| "ACP session state lock failed.".to_string())?
                .clone();
            if self.is_cancelled() || session_id.is_some() || Instant::now() >= deadline {
                break session_id;
            }
            thread::sleep(Duration::from_millis(25));
        };
        if self.is_cancelled() {
            return Err("ACP session recovery was cancelled before it became ready.".into());
        }
        let session_id = session_id.ok_or("ACP session recovery did not become ready in time.")?;
        if task
            .model_settings
            .as_ref()
            .is_some_and(|s| s.fast_mode.is_some() || s.reasoning_effort.is_some())
        {
            return Err(
                "ACP has not advertised support for saved fast mode or reasoning effort settings."
                    .into(),
            );
        }
        let config = self
            .acp_session_result
            .lock()
            .map_err(|_| "ACP session configuration lock failed.".to_string())?
            .clone()
            .unwrap_or(Value::Null);
        let model_request =
            crate::acp_session_config::configured_model_request(&config, &session_id, &task.model)?;
        let request_id = {
            let mut next = self
                .app_server_next_request
                .lock()
                .map_err(|_| "ACP request lock failed.".to_string())?;
            let id = *next;
            *next = next.saturating_add(1);
            id
        };
        self.mark_app_server_turn_request(request_id)?;
        self.set_app_server_turn(format!("acp:{request_id}"));
        let prompt_frame = crate::acp_protocol::request(
            serde_json::json!(request_id),
            "session/prompt",
            serde_json::json!({
                "sessionId": session_id,
                "prompt": [{"type":"text", "text": prompt}]
            }),
        )
        .to_string();
        if let Some((method, params)) = model_request {
            let config_id = {
                let mut next = self
                    .app_server_next_request
                    .lock()
                    .map_err(|_| "ACP request lock failed.".to_string())?;
                let id = *next;
                *next = next.saturating_add(1);
                id
            };
            self.acp_config_requests
                .lock()
                .map_err(|_| "ACP config request lock failed.".to_string())?
                .insert(config_id);
            *self
                .acp_prompt_after_config
                .lock()
                .map_err(|_| "ACP pending prompt lock failed.".to_string())? = Some(prompt_frame);
            if let Err(error) = self.send_control(
                &crate::acp_protocol::request(serde_json::json!(config_id), method, params)
                    .to_string(),
            ) {
                let _ = self.take_acp_config_request(config_id);
                let _ = self.take_app_server_turn_request(request_id);
                let _ = self.take_acp_prompt_after_config();
                return Err(error);
            }
            return Ok(());
        }
        if let Err(error) = self.send_control(&prompt_frame) {
            let _ = self.take_app_server_turn_request(request_id);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn set_acp_session_result(&self, value: Value) {
        if let Ok(mut slot) = self.acp_session_result.lock() {
            *slot = Some(value);
        }
    }

    pub(crate) fn acp_session_config_snapshot(&self) -> Result<Value, String> {
        self.acp_session_result
            .lock()
            .map(|result| result.clone().unwrap_or(Value::Null))
            .map_err(|_| "ACP session configuration lock failed.".to_string())
    }

    /// Recognize only reviewed, versioned ACP steering extensions. Treat
    /// malformed or unknown metadata as unsupported rather than widening
    /// generic ACP behavior.
    pub(crate) fn set_acp_extensions(&self, initialize_result: &Value) {
        let metadata = initialize_result.get("_meta");
        let advertises = |namespace: &str, expected: &str| {
            metadata
                .and_then(|meta| meta.get(namespace))
                .filter(|extension| extension.get("version").and_then(Value::as_u64) == Some(1))
                .and_then(|extension| extension.get("methods").and_then(Value::as_array))
                .filter(|methods| methods.len() <= 64)
                .is_some_and(|methods| {
                    methods.iter().any(|method| {
                        method.as_str() == Some(expected)
                            && method.as_str().is_some_and(|method| method.len() <= 128)
                    })
                })
        };
        let method = if advertises("mona/extensions", "mona/session/steer") {
            Some("mona/session/steer".to_string())
        } else if advertises("minimax-code/extensions", "mcode/session/steer") {
            Some("mcode/session/steer".to_string())
        } else {
            None
        };
        if let Ok(mut slot) = self.acp_steer_method.lock() {
            *slot = method;
        }
    }

    pub(crate) fn supports_acp_steer(&self) -> bool {
        self.acp_steer_method
            .lock()
            .map(|method| method.is_some())
            .unwrap_or(false)
    }

    pub(crate) fn replace_acp_slash_commands(&self, value: &Value) -> Result<(), String> {
        let commands = value
            .as_array()
            .ok_or("ACP availableCommands must be an array.")?;
        if commands.len() > 256 {
            return Err("ACP advertised more than 256 slash commands.".into());
        }
        let mut names = HashSet::new();
        let mut normalized = Vec::with_capacity(commands.len());
        for command in commands {
            let name = command
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| crate::slash_commands::valid_name(name))
                .ok_or("ACP advertised an invalid slash command name.")?;
            if !names.insert(name.to_ascii_lowercase()) {
                return Err("ACP advertised duplicate slash command names.".into());
            }
            let description = command
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                // ACP bridges expose provider-owned help text here. Keep it
                // bounded for the palette, but accommodate current Claude
                // skill descriptions (which can exceed 1 KiB).
                .filter(|value| !value.is_empty() && value.chars().count() <= 2048)
                .ok_or("ACP slash command description is missing or too long.")?;
            let input_hint = command
                .pointer("/input/hint")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| value.chars().take(512).collect());
            normalized.push(crate::model::SlashCommand {
                name: name.into(),
                description: description.into(),
                input_hint,
                source: "acp".into(),
                provider: "acp".into(),
            });
        }
        *self
            .acp_slash_commands
            .lock()
            .map_err(|_| "ACP slash command catalog lock failed.".to_string())? = normalized;
        Ok(())
    }

    pub(crate) fn acp_slash_commands(&self) -> Vec<crate::model::SlashCommand> {
        self.acp_slash_commands
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default()
    }

    pub(crate) fn acp_model_catalog(&self) -> Result<crate::model::ModelCatalog, String> {
        let result = self
            .acp_session_result
            .lock()
            .map_err(|_| "ACP session configuration lock failed.")?;
        crate::acp_session_config::model_catalog(result.as_ref().unwrap_or(&Value::Null))
    }

    pub(crate) fn update_acp_config_options(&self, options: &Value) -> Result<(), String> {
        crate::acp_session_config::parse_options(options)?;
        let mut result = self
            .acp_session_result
            .lock()
            .map_err(|_| "ACP session configuration lock failed.")?;
        let result = result.get_or_insert_with(|| serde_json::json!({}));
        if !result.is_object() {
            *result = serde_json::json!({});
        }
        result["configOptions"] = options.clone();
        Ok(())
    }
    pub(crate) fn take_acp_config_request(&self, id: i64) -> bool {
        self.acp_config_requests
            .lock()
            .ok()
            .is_some_and(|mut ids| ids.remove(&id))
    }

    pub(crate) fn take_acp_prompt_after_config(&self) -> Option<String> {
        self.acp_prompt_after_config.lock().ok()?.take()
    }

    pub(crate) fn clear_acp_turn_reservation(&self) {
        if let Ok(mut reserved) = self.acp_turn_reserved.lock() {
            *reserved = false;
        }
        if let Ok(mut pending) = self.acp_prompt_after_config.lock() {
            *pending = None;
        }
    }

    pub(crate) fn mark_acp_transport(&self) {
        self.acp_transport.store(true, Ordering::SeqCst);
    }

    pub(crate) fn set_acp_control(&self, writer: OutboundWriter) -> Result<(), String> {
        let mut slot = self
            .acp_control
            .lock()
            .map_err(|_| "ACP control queue unavailable.".to_string())?;
        *slot = Some(writer);
        Ok(())
    }

    pub(crate) fn set_app_server_thread(&self, thread_id: String) {
        if let Ok(mut thread) = self.app_server_thread.lock() {
            *thread = Some(thread_id);
        }
    }

    pub(crate) fn set_app_server_cwd(&self, cwd: String) {
        if let Ok(mut value) = self.app_server_cwd.lock() {
            *value = Some(cwd);
        }
    }

    pub(crate) fn app_server_cwd(&self) -> Option<String> {
        self.app_server_cwd
            .lock()
            .ok()
            .and_then(|value| value.clone())
    }

    pub(crate) fn set_app_server_turn(&self, turn_id: String) {
        if let Ok(mut turn) = self.app_server_turn.lock() {
            if let Some(previous) = turn.replace(turn_id.clone()) {
                if previous != turn_id {
                    if let Ok(mut closed) = self.app_server_closed_turns.lock() {
                        if closed.len() < 8192 { closed.insert(previous); }
                    }
                }
            }
        }
    }

    pub(crate) fn clear_app_server_turn(&self) {
        if let Ok(mut turn) = self.app_server_turn.lock() {
            if let Some(id) = turn.take() {
                // Poisoning fails future continuation adoption closed.
                if let Ok(mut closed) = self.app_server_closed_turns.lock() {
                    if closed.len() < 8192 { closed.insert(id); }
                }
            }
        }
    }

    /// Called under the service's data -> registry fence after normal completion.
    /// A provider-reported fresh start is authoritative; no prompt is invented.
    pub(crate) fn adopt_native_continuation(
        &self,
        thread_id: &str,
        turn_id: &str,
    ) -> Result<(), String> {
        if thread_id.is_empty()
            || turn_id.is_empty()
            || !self.matches_app_server_thread(thread_id)
            || self.is_cancelled()
            || self.is_planned_retirement()
            || self.has_app_server_turn_request()
            || self.has_pending_native_turn()
        {
            return Err("Native continuation does not own this idle thread.".into());
        }
        let mut current = self
            .app_server_turn
            .lock()
            .map_err(|_| "Turn ownership unavailable")?;
        let closed = self
            .app_server_closed_turns
            .lock()
            .map_err(|_| "Closed turn ownership unavailable")?;
        // Bound retained identities by refusing adoption, never by forgetting an old ID.
        if current.is_some()
            || closed.is_empty()
            || closed.contains(turn_id)
            || closed.len() >= 8192
        {
            return Err("Native continuation is stale or another turn owns this thread.".into());
        }
        self.begin_run()?;
        *current = Some(turn_id.to_owned());
        Ok(())
    }

    pub(crate) fn app_server_turn_is_current(&self, thread_id: &str, turn_id: &str) -> bool {
        self.app_server_thread
            .lock()
            .ok()
            .and_then(|value| value.clone())
            .as_deref()
            == Some(thread_id)
            && self
                .app_server_turn
                .lock()
                .ok()
                .and_then(|value| value.clone())
                .as_deref()
                == Some(turn_id)
            && !self.is_cancelled()
    }

    pub(crate) fn matches_app_server_turn(&self, turn_id: &str) -> bool {
        self.owns_app_server_turn(turn_id) && !self.is_cancelled()
    }

    /// Checks the exact active turn while allowing its owner to have been
    /// cancelled. ACP uses this only to flush the mandatory cancelled
    /// permission outcome before its session/cancel notification.
    pub(crate) fn owns_app_server_turn(&self, turn_id: &str) -> bool {
        !turn_id.is_empty()
            && self
                .app_server_turn
                .lock()
                .ok()
                .and_then(|value| value.clone())
                .as_deref()
                == Some(turn_id)
    }

    /// Atomically fences this owner against reuse, but only while the exact
    /// resident turn still owns it. Call before clearing the turn in a service
    /// mutation, then perform process I/O through `cancel` after releasing the
    /// service locks.
    pub(crate) fn reserve_cancellation_for_app_server_turn(&self, turn_id: &str) -> bool {
        let Ok(current) = self.app_server_turn.lock() else {
            return false;
        };
        if current.as_deref() != Some(turn_id) || self.is_cancelled() {
            return false;
        }
        self.reserve_cancellation();
        true
    }

    pub(crate) fn current_app_server_turn(&self) -> Option<String> {
        self.app_server_turn
            .lock()
            .ok()
            .and_then(|turn| turn.clone())
    }

    pub(crate) fn current_app_server_thread(&self) -> Option<String> {
        self.app_server_thread
            .lock()
            .ok()
            .and_then(|thread| thread.clone())
    }

    pub(crate) fn matches_app_server_thread(&self, thread_id: &str) -> bool {
        !thread_id.is_empty()
            && self
                .app_server_thread
                .lock()
                .ok()
                .and_then(|value| value.clone())
                .as_deref()
                == Some(thread_id)
            && !self.is_cancelled()
    }

    pub(crate) fn mark_app_server_turn_request(&self, id: i64) -> Result<(), String> {
        self.app_server_turn_requests
            .lock()
            .map_err(|_| "Codex app-server request lock failed.".to_string())?
            .insert(id);
        Ok(())
    }

    pub(crate) fn take_app_server_turn_request(&self, id: i64) -> bool {
        self.app_server_turn_requests
            .lock()
            .map(|mut requests| requests.remove(&id))
            .unwrap_or(false)
    }

    pub(crate) fn take_app_server_steer_request(&self, id: i64) -> Option<AppServerSteerRequest> {
        self.app_server_steer_requests
            .lock()
            .ok()
            .and_then(|mut requests| requests.remove(&id))
    }

    pub(crate) fn take_acp_steer_request(&self, id: i64) -> Option<AcpSteerRequest> {
        self.acp_steer_requests
            .lock()
            .ok()
            .and_then(|mut requests| requests.remove(&id))
    }

    pub(crate) fn take_app_server_native_turn_request(&self, id: i64) -> Option<NativeTurnCommand> {
        self.app_server_native_turn_requests
            .lock()
            .ok()
            .and_then(|mut requests| requests.remove(&id))
    }

    pub(crate) fn has_app_server_native_turn_request(&self) -> bool {
        self.app_server_native_turn_requests
            .lock()
            .map(|requests| !requests.is_empty())
            .unwrap_or(true)
    }

    pub(crate) fn set_pending_native_turn(&self, command: NativeTurnCommand) {
        if let Ok(mut pending) = self.app_server_pending_native_turn.lock() {
            *pending = Some(command);
        }
    }

    pub(crate) fn take_pending_native_turn(&self) -> Option<NativeTurnCommand> {
        self.app_server_pending_native_turn
            .lock()
            .ok()
            .and_then(|mut pending| pending.take())
    }

    pub(crate) fn has_pending_native_turn(&self) -> bool {
        self.app_server_pending_native_turn
            .lock()
            .map(|pending| pending.is_some())
            .unwrap_or(true)
    }

    pub(crate) fn take_app_server_query(&self, id: i64) -> Option<mpsc::SyncSender<Value>> {
        self.app_server_queries
            .lock()
            .ok()
            .and_then(|mut requests| requests.remove(&id))
    }

    pub(crate) fn has_app_server_turn_request(&self) -> bool {
        self.app_server_turn_requests
            .lock()
            .map(|requests| !requests.is_empty())
            .unwrap_or(true)
    }

    pub(crate) fn app_server_request_key(&self, turn_id: &str, rpc_id: &str) -> String {
        format!("{}:{turn_id}:{rpc_id}", self.app_server_instance_id)
    }

    pub(crate) fn record_launch_model_settings(&self, task: &Task) {
        if let Ok(mut settings) = self.launch_model_settings.lock() {
            *settings = Some((task.model.clone(), task.model_settings.clone(), task.sandbox.clone()));
        }
    }

    pub(crate) fn codex_request_meter(&self, usage: &Value) -> Option<crate::session_cost::CodexRequestCost> {
        let settings = self.launch_model_settings.lock().ok()?;
        let (model, options, _) = settings.as_ref()?;
        crate::session_cost::codex_request(model, options.as_ref().and_then(|s| s.fast_mode) == Some(true), usage)
    }

    pub(crate) fn needs_model_relaunch(&self, task: &Task) -> Result<bool, String> {
        if !self.is_resident() || matches!(task.provider.as_str(), "codex" | "acp") { return Ok(false); }
        let settings = self.launch_model_settings.lock().map_err(|_| "Runtime model settings lock failed.")?;
        Ok(settings.as_ref().is_some_and(|(model, settings, sandbox)| {
            model != &task.model || settings != &task.model_settings
                || (task.provider == "claude" && sandbox != &task.sandbox)
        }))
    }

    pub(crate) fn mark_resident(&self) {
        self.resident.store(true, Ordering::SeqCst);
    }

    /// An ACP reader observed that its stdout has closed.  Do not leave this
    /// control selectable for another prompt while the replacement handshake
    /// is running; a queued stdin writer is not proof that the agent received
    /// a prompt.
    pub(crate) fn retire_acp_transport(&self) {
        self.resident.store(false, Ordering::SeqCst);
        if let Ok(mut method) = self.acp_steer_method.lock() {
            *method = None;
        }
        if let Ok(mut commands) = self.acp_slash_commands.lock() {
            commands.clear();
        }
        self.close_acp_control();
    }

    /// Closing the sender ends the ACP writer and therefore the remote
    /// supervisor's stdin.  For SSH this is the graceful, ordered shutdown
    /// after the session/cancel frame has been flushed.
    pub(crate) fn close_acp_control(&self) {
        if let Ok(mut sender) = self.acp_control.lock() {
            if let Some(writer) = sender.take() {
                writer.close();
            }
        }
    }

    /// Best-effort, deliberately small diagnostic for a closed ACP pipe.  Do
    /// not expose argv, environment, or provider JSON in the activity log.
    pub(crate) fn acp_exit_diagnostic(&self) -> Option<String> {
        let mut child = self.child.lock().ok()?;
        let status = child.as_mut()?.try_wait().ok().flatten()?;
        let code = status
            .code()
            .map(|code| code.to_string())
            .unwrap_or_else(|| "signal".into());
        *child = None;
        Some(format!("ACP process exited ({code})."))
    }

    pub(crate) fn is_resident(&self) -> bool {
        self.resident.load(Ordering::SeqCst)
            && !self.cancelled.load(Ordering::SeqCst)
            && !self.is_planned_retirement()
    }

    fn add_auxiliary(&self, mut child: Child) {
        if self.cancelled.load(Ordering::SeqCst) {
            terminate_bounded(&mut child);
            return;
        }
        if let Ok(mut children) = self.auxiliary.lock() {
            children.push(child);
        } else {
            terminate_bounded(&mut child);
        }
    }

    fn cleanup_auxiliary(&self) {
        if let Ok(mut children) = self.auxiliary.lock() {
            for child in children.iter_mut() {
                terminate_bounded(child);
            }
            children.clear();
        }
    }

    pub(crate) fn install(
        &self,
        mut child: Child,
        control_stdin: Option<ChildStdin>,
    ) -> Result<(), String> {
        let mut slot = match self.child.lock() {
            Ok(slot) => slot,
            Err(_) => {
                terminate_bounded(&mut child);
                return Err("Codex child lock failed while installing stdin writer.".into());
            }
        };
        let mut stdin_slot = match self.control_stdin.lock() {
            Ok(slot) => slot,
            Err(_) => {
                drop(slot);
                terminate_bounded(&mut child);
                return Err("Provider control lock failed while installing stdin writer.".into());
            }
        };
        let outbound = match control_stdin.map(OutboundWriter::spawn).transpose() {
            Ok(outbound) => outbound,
            Err(error) => {
                drop(stdin_slot);
                drop(slot);
                terminate_bounded(&mut child);
                return Err(error);
            }
        };
        self.owned_process_group
            .store(child.id() as i32, Ordering::SeqCst);
        *slot = Some(child);
        *stdin_slot = outbound;
        drop(stdin_slot);
        drop(slot);
        if self.cancelled.load(Ordering::SeqCst) {
            self.cancel();
        }
        Ok(())
    }

    fn wait(&self) -> Result<ExitStatus, String> {
        let mut cancelled_at = None;
        loop {
            let cancelled = self.cancelled.load(Ordering::SeqCst);
            let mut slot = self
                .child
                .lock()
                .map_err(|_| "Codex child lock failed.".to_string())?;
            let child = slot
                .as_mut()
                .ok_or_else(|| "Codex child process disappeared.".to_string())?;
            if cancelled && cancelled_at.is_none() {
                if !self.remote_supervised {
                    signal_child(child, libc::SIGINT);
                }
                cancelled_at = Some(Instant::now());
            }
            if cancelled_at
                .map(|at| at.elapsed() >= Duration::from_secs(1))
                .unwrap_or(false)
            {
                signal_child(child, libc::SIGTERM);
            }
            if cancelled_at
                .map(|at| {
                    at.elapsed()
                        >= if self.remote_supervised {
                            // ACP has already flushed its session/cancel
                            // notification before this owned wait begins.
                            // Keep only a short grace period for the SSH
                            // supervisor, then reap this run and its grant.
                            Duration::from_secs(2)
                        } else {
                            Duration::from_secs(3)
                        }
                })
                .unwrap_or(false)
            {
                // This is a bounded transport fallback if the provider or
                // remote host did not respond to the cancellation signal.
                signal_child(child, libc::SIGKILL);
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                slot.take();
                drop(slot);
                self.cleanup_auxiliary();
                return Ok(status);
            }
            drop(slot);
            thread::sleep(Duration::from_millis(40));
        }
    }

    pub(crate) fn terminate_owned(&self) {
        self.cancel();
        let _ = self.wait();
    }

    /// Close only this runtime's owned streams and process group for an idle
    /// collector. This never calls `cancel()`: planned retirement is distinct
    /// from a user interrupt and ACP readers must not repair it as a crash.
    /// The service retains the registry fence until this has succeeded.
    pub(crate) fn retire_owned(&self) -> Result<(), String> {
        if !self.is_retiring() || !self.is_planned_retirement() {
            return Err("Runtime retirement was not reserved.".into());
        }
        if !self.teardown_started.load(Ordering::SeqCst) {
            if !self.retirement_process_tree_is_safe() {
                self.abort_retirement();
                return Err(
                    "Idle retirement skipped because owned process descendants changed.".into(),
                );
            }
            self.teardown_started.store(true, Ordering::SeqCst);
        }
        let baseline = self
            .runtime_process_baseline
            .lock()
            .map_err(|_| "Monitter runtime ownership lock failed.".to_string())?
            .clone()
            .ok_or("Idle runtime has no verified owned process baseline.")?;

        // EOF is the graceful shutdown request for the persistent stdio
        // transports. Dropping all control senders closes ACP's writer queue.
        if let Some(writer) = self.control_stdin
            .lock()
            .map_err(|_| "Monitter provider control lock failed.".to_string())?
            .take()
        {
            writer.close();
        }
        self.close_acp_control();

        let graceful_deadline = Instant::now() + Duration::from_secs(1);
        if self.wait_for_owned_exit_until(graceful_deadline, &baseline, false)? {
            self.cleanup_auxiliary();
            return Ok(());
        }
        // Idle cleanup signals exact PID/start identities only. An unknown
        // detached tool may still share our process group after reparenting.
        self.signal_verified_baseline(&baseline, libc::SIGTERM)?;
        if self.wait_for_owned_exit_until(
            Instant::now() + Duration::from_secs(2),
            &baseline,
            false,
        )? {
            self.cleanup_auxiliary();
            return Ok(());
        }
        self.signal_verified_baseline(&baseline, libc::SIGKILL)?;
        if self.wait_for_owned_exit_until(
            Instant::now() + Duration::from_secs(1),
            &baseline,
            true,
        )? {
            self.cleanup_auxiliary();
            return Ok(());
        }
        Err("Idle runtime did not exit within the owned teardown deadline.".into())
    }

    fn signal_verified_baseline(
        &self,
        baseline: &HashSet<(libc::pid_t, i64)>,
        signal: i32,
    ) -> Result<(), String> {
        for &(pid, started_at) in baseline {
            match crate::process_metrics::retirement_process_identity_alive(pid, started_at) {
                Ok(true) => {
                    // The identity check above prevents signalling a reused
                    // PID. These are captured provider helpers, which may
                    // have called setsid or reparented after their owned root
                    // exited.
                    unsafe {
                        libc::kill(pid, signal);
                    }
                }
                Ok(false) | Err(_) => {
                    // An incomplete macOS process lookup must never broaden
                    // a signal to a PID we cannot still prove we own. The
                    // bounded exit wait retries this identity shortly.
                }
            }
        }
        Ok(())
    }

    fn wait_for_owned_exit_until(
        &self,
        deadline: Instant,
        baseline: &HashSet<(libc::pid_t, i64)>,
        report_final_identity_error: bool,
    ) -> Result<bool, String> {
        let mut last_identity_error = None;
        loop {
            let mut slot = self
                .child
                .lock()
                .map_err(|_| "Codex child lock failed.".to_string())?;
            let root_exited = match slot.as_mut() {
                Some(child) => child
                    .try_wait()
                    .map_err(|error| error.to_string())?
                    .is_some(),
                None => true,
            };
            if root_exited {
                slot.take();
            }
            drop(slot);
            if root_exited {
                match self.verified_baseline_exited(baseline) {
                    Ok(true) => return Ok(true),
                    Ok(false) => {}
                    Err(error) => last_identity_error = Some(error),
                }
            }
            if Instant::now() >= deadline {
                if report_final_identity_error {
                    if let Some(error) = last_identity_error {
                        return Err(error);
                    }
                }
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn verified_baseline_exited(
        &self,
        baseline: &HashSet<(libc::pid_t, i64)>,
    ) -> Result<bool, String> {
        for &(pid, started_at) in baseline {
            if crate::process_metrics::retirement_process_identity_alive(pid, started_at)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn owned_process_group_exited(&self) -> bool {
        let process_group = self.owned_process_group.load(Ordering::SeqCst);
        if process_group <= 0 {
            return true;
        }
        #[cfg(unix)]
        {
            // kill(pid, 0) checks existence without changing process state.
            // A surviving process group remains our owned teardown target.
            let result = unsafe { libc::kill(-process_group, 0) };
            return result != 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        }
        #[cfg(not(unix))]
        {
            true
        }
    }
}

fn signal_child(child: &mut Child, signal: i32) {
    #[cfg(unix)]
    unsafe {
        if libc::kill(-(child.id() as i32), signal) == 0 {
            return;
        }
    }
    let _ = child.kill();
}

pub(crate) fn terminate_bounded(child: &mut Child) {
    signal_child(child, libc::SIGTERM);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    signal_child(child, libc::SIGKILL);
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) struct RemoteCollaboration {
    pub(crate) endpoint: String,
    tunnel: Option<Child>,
}

impl RemoteCollaboration {
    pub(crate) fn linked(endpoint: String) -> Self {
        Self { endpoint, tunnel: None }
    }
}

impl Drop for RemoteCollaboration {
    fn drop(&mut self) {
        if let Some(tunnel) = self.tunnel.as_mut() {
            terminate_bounded(tunnel);
        }
    }
}

pub(crate) struct SpawnedAppServer {
    pub child: Child,
    /// The collaboration MCP URL as seen by the resident app-server.
    pub collaboration_endpoint: Option<String>,
    pub jev_decisions_endpoint: Option<String>,
    pub stderr: Option<ChildStderr>,
    pub cwd: String,
    /// SSH diagnostics emitted before the authenticated remote bootstrap is
    /// ready (for example host-key or auth failures). Never includes stdin.
    pub startup_diagnostics: String,
}

// The first (and only) non-RPC frame supplies short-lived collaboration
// credentials.  Once consumed, every byte is passed through unchanged between
// SSH stdio and Codex app-server. The main thread owns process-group cleanup;
// the input reader reports EOF so a disconnect cannot leave a remote daemon.
const REMOTE_APP_SERVER_BOOTSTRAP: &str = r#"import json
import os
import select
import signal
import subprocess
import sys
import threading
import time

PREFIX = b"MONITTER/CODEX-APP-SERVER/1 "
# Use raw descriptors throughout: buffered bootstrap reads can read ahead into
# protocol traffic, and a daemon holding a buffered I/O lock aborts CPython at
# interpreter shutdown (notably Xcode's Python 3.9).
def read_exact(size):
    value = bytearray()
    while len(value) < size:
        chunk = os.read(sys.stdin.fileno(), size - len(value))
        if not chunk:
            break
        value += chunk
    return bytes(value)

def write_all(fd, chunk):
    pending = memoryview(chunk)
    while pending:
        pending = pending[os.write(fd, pending):]

def limited_line(limit):
    value = bytearray()
    while len(value) <= limit:
        byte = os.read(sys.stdin.fileno(), 1)
        if not byte:
            break
        value += byte
        if byte == bytes([10]):
            return bytes(value)
    raise SystemExit("invalid Monitter Codex app-server bootstrap")

header = limited_line(256)
if not header.startswith(PREFIX):
    raise SystemExit("invalid Monitter Codex app-server bootstrap")
try:
    size = int(header[len(PREFIX):].strip())
except ValueError:
    raise SystemExit("invalid Monitter Codex app-server bootstrap")
if size < 2 or size > 64 * 1024:
    raise SystemExit("invalid Monitter Codex app-server bootstrap")
payload = read_exact(size)
if len(payload) != size:
    raise SystemExit("incomplete Monitter Codex app-server bootstrap")
try:
    config = json.loads(payload)
except ValueError:
    raise SystemExit("invalid Monitter Codex app-server bootstrap")
if not isinstance(config, dict):
    raise SystemExit("invalid Monitter Codex app-server bootstrap")
endpoint = config.get("endpoint")
token = config.get("token")
if endpoint is not None or token is not None:
    if not isinstance(endpoint, str) or not endpoint or not isinstance(token, str) or not token:
        raise SystemExit("invalid Monitter collaboration bootstrap")
    os.environ["MONITTER_ENDPOINT"] = endpoint
    os.environ["MONITTER_TOKEN"] = token

cwd = os.path.abspath(os.path.expanduser(sys.argv[1]))
program = os.path.expanduser(sys.argv[2])
process = None

stopping = False
stop_requested = threading.Event()
relay_stopping = threading.Event()
def signal_owned_group(sig):
    try:
        os.killpg(process.pid, sig)
    except PermissionError:
        # macOS reports EPERM for a group containing only an unreaped zombie.
        # Reap our leader and retry; never skip surviving tool descendants.
        if process.poll() is None:
            raise
        os.killpg(process.pid, sig)

def stop_owned():
    global stopping
    if stopping or process is None:
        return
    stopping = True
    # Teardown belongs to the main thread. A second signal must not abort its
    # bounded escalation before resistant tool descendants have been stopped.
    for sig in (signal.SIGHUP, signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, signal.SIG_IGN)
    for sig, timeout in ((signal.SIGINT, 1), (signal.SIGTERM, 1), (signal.SIGKILL, 0)):
        try:
            signal_owned_group(sig)
        except ProcessLookupError:
            return
        if timeout:
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                try:
                    signal_owned_group(0)
                except ProcessLookupError:
                    return
                time.sleep(0.05)

def handle_signal(signum, _frame):
    raise SystemExit(128 + signum)

def forward_stderr():
    try:
        while True:
            chunk = os.read(process.stderr.fileno(), 8192)
            if not chunk:
                return
            write_all(sys.stderr.fileno(), chunk)
    except OSError:
        return

def forward_input():
    try:
        while not relay_stopping.is_set():
            if not select.select([sys.stdin.fileno()], [], [], 0.05)[0]:
                continue
            chunk = os.read(sys.stdin.fileno(), 8192)
            if not chunk:
                break
            write_all(process.stdin.fileno(), chunk)
    except OSError:
        pass
    finally:
        try:
            process.stdin.close()
        except OSError:
            pass
        stop_requested.set()

reader = threading.Thread(target=forward_input, daemon=True)
diagnostics = threading.Thread(target=forward_stderr, daemon=True)
try:
    signal.signal(signal.SIGHUP, handle_signal)
    signal.signal(signal.SIGTERM, handle_signal)
    signal.signal(signal.SIGINT, handle_signal)
    process = subprocess.Popen(
        [program, "app-server", "--listen", "stdio://"], cwd=cwd,
        stdin=subprocess.PIPE, stdout=sys.stdout.buffer, stderr=subprocess.PIPE,
        start_new_session=True, bufsize=0,
    )
    assert process.stdin is not None
    assert process.stderr is not None
    # Even a disconnect while reporting readiness enters owned teardown.
    sys.stderr.write("__MONITTER_APP_SERVER_CWD__" + json.dumps(cwd) + chr(10))
    sys.stderr.flush()
    reader.start()
    diagnostics.start()
    while process.poll() is None and not stop_requested.wait(0.05):
        pass
    code = process.poll()
finally:
    relay_stopping.set()
    stop_owned()
    if process is not None:
        try:
            process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            pass
    if reader.ident is not None:
        reader.join(timeout=0.2)
    if diagnostics.ident is not None:
        diagnostics.join(timeout=0.2)
raise SystemExit(code if code is not None else process.returncode or 0)
"#;

fn remote_app_server_runner(cli: &str, cwd: &str) -> String {
    [
        posix_quote("python3"),
        posix_quote("-c"),
        posix_quote(REMOTE_APP_SERVER_BOOTSTRAP),
        remote_path(cwd),
        remote_path(cli),
    ]
    .join(" ")
}

fn wait_for_remote_app_server_ready(
    stderr: &mut ChildStderr,
    control: &RunControl,
    redacted_token: Option<&str>,
) -> Result<(String, String), String> {
    #[cfg(unix)]
    let original_flags = {
        use std::os::fd::AsRawFd;
        let fd = stderr.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err("Could not read SSH Codex app-server startup diagnostics.".into());
        }
        flags
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut pending = Vec::new();
    let mut diagnostics = String::new();
    let result = 'ready: loop {
        if Instant::now() >= deadline {
            break Err(if diagnostics.is_empty() {
                "Timed out starting SSH Codex app-server.".into()
            } else {
                format!("Timed out starting SSH Codex app-server: {diagnostics}")
            });
        }
        if control.is_cancelled() {
            break Err("SSH Codex app-server startup was cancelled.".into());
        }
        // Read a byte at a time until the authenticated marker. This preserves
        // any immediately-following provider stderr for the normal diagnostic
        // reader instead of silently consuming it during startup.
        let mut chunk = [0_u8; 1];
        match stderr.read(&mut chunk) {
            Ok(0) => {
                break Err(if diagnostics.is_empty() {
                    "SSH Codex app-server closed before it was ready.".into()
                } else {
                    format!("SSH Codex app-server closed before it was ready: {diagnostics}")
                });
            }
            Ok(count) => {
                pending.extend_from_slice(&chunk[..count]);
                while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                    let line = String::from_utf8_lossy(&pending[..end]).to_string();
                    pending.drain(..=end);
                    if let Some(encoded) = line.strip_prefix("__MONITTER_APP_SERVER_CWD__") {
                        match serde_json::from_str::<String>(encoded) {
                            Ok(cwd)
                                if !cwd.is_empty()
                                    && !cwd.contains('\0')
                                    && std::path::Path::new(&cwd).is_absolute() =>
                            {
                                break 'ready Ok((cwd, diagnostics));
                            }
                            _ => {
                                break 'ready Err(
                                    "SSH Codex app-server returned an invalid working directory."
                                        .into(),
                                );
                            }
                        }
                    }
                    if diagnostics.len() < 8 * 1024 {
                        let remaining = 8 * 1024 - diagnostics.len();
                        let line = redacted_token
                            .filter(|token| !token.is_empty())
                            .map(|token| line.replace(token, "[redacted]"))
                            .unwrap_or(line);
                        diagnostics.push_str(&line.chars().take(remaining).collect::<String>());
                        diagnostics.push('\n');
                    }
                }
                if pending.len() > 16 * 1024 {
                    break Err("SSH Codex app-server startup diagnostics were too large.".into());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(error) => {
                break Err(format!(
                    "Could not read SSH Codex app-server startup diagnostics: {error}"
                ));
            }
        }
    };
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let _ = unsafe { libc::fcntl(stderr.as_raw_fd(), libc::F_SETFL, original_flags) };
    }
    result
}

/// Launches the resident Codex app-server protocol for either a local or SSH
/// host.  SSH sends a bounded bootstrap on stdin before JSON-RPC begins; the
/// token never appears in argv, diagnostics, or a shell fragment.
pub(crate) fn spawn_codex_app_server(
    host: &Host,
    task: &Task,
    collaboration: Option<(&str, &str)>,
    control: &RunControl,
    environment_secrets: Option<&crate::environment_secrets::EnvironmentSecretsStore>,
) -> Result<SpawnedAppServer, String> {
    spawn_codex_app_server_with_jev_decisions(
        host,
        task,
        collaboration,
        None,
        control,
        environment_secrets,
    )
}

pub(crate) fn spawn_codex_app_server_with_jev_decisions(
    host: &Host,
    task: &Task,
    collaboration: Option<(&str, &str)>,
    jev_decisions: Option<(&str, &str)>,
    control: &RunControl,
    environment_secrets: Option<&crate::environment_secrets::EnvironmentSecretsStore>,
) -> Result<SpawnedAppServer, String> {
    if task.provider != "codex" {
        return Err("Codex app-server requires a Codex task.".into());
    }
    if host.kind == "ssh" && jev_decisions.is_some() {
        return Err("Jev Decisions MCP is not supported for SSH Codex sessions until a dedicated secure tunnel is available.".into());
    }
    if task.cwd.trim().is_empty() {
        return Err("Task folder cannot be empty.".into());
    }
    let mut collaboration_endpoint = None;
    let mut jev_decisions_endpoint = None;
    let mut ssh_bootstrap: Option<(Option<String>, Option<String>)> = None;
    let mut command = if host.kind == "local" {
        let executable = resolve_local(&host.codex_path)?;
        let mut command = Command::new(executable);
        command
            .args(["app-server", "--listen", "stdio://"])
            .current_dir(&task.cwd);
        crate::codex_accounts::configure_command(&mut command, task.codex_home.as_deref())?;
        if let Some((endpoint, _)) = collaboration {
            collaboration_endpoint = Some(endpoint.to_owned());
        }
        if let Some((endpoint, _)) = jev_decisions {
            jev_decisions_endpoint = Some(endpoint.to_owned());
        }
        command
    } else if host.kind == "ssh" {
        if task.codex_home.is_some() {
            return Err("A selected local Codex account cannot be used on an SSH host.".into());
        }
        let linked = linked_host::codex(host);
        let (remote_endpoint, token) = if let Some((endpoint, token)) = collaboration {
            let remote_endpoint = match &linked {
                Some(route) => route.endpoint(endpoint)?,
                None => {
                    let (tunnel, port) = start_reverse_tunnel(host, endpoint, control)?;
                    control.add_auxiliary(tunnel);
                    format!("http://127.0.0.1:{port}/mcp")
                }
            };
            collaboration_endpoint = Some(remote_endpoint.clone());
            (Some(remote_endpoint), Some(token.to_owned()))
        } else {
            (None, None)
        };
        let command = if let Some(route) = linked {
            route.command("codex", &task.cwd)
        } else {
            let mut command = ssh_command(host);
            add_ssh_options(&mut command, host);
            command.arg("-T").arg(ssh_target(host)?)
                .arg(remote_app_server_runner(remote_cli(host, "codex")?, &task.cwd));
            command
        };
        // Bootstrap is written after spawn below. These values never enter the
        // command environment or argv, and are dropped after that write.
        ssh_bootstrap = Some((remote_endpoint, token));
        command
    } else {
        return Err("Host kind must be local or ssh.".into());
    };
    isolate_child(&mut command);
    if host.kind == "local" {
        if let Some((endpoint, token)) = collaboration {
            command
                .env("MONITTER_ENDPOINT", endpoint)
                .env("MONITTER_TOKEN", token);
        }
        if let Some(environment_secrets) = environment_secrets {
            environment_secrets.apply_to_command(&mut command)?;
        }
        if let Some((_, token)) = jev_decisions {
            command.env("MONITTER_JEV_DECISIONS_TOKEN", token);
        }
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Err(format!("Could not start Codex app-server: {error}")),
    };
    let mut stderr = child.stderr.take();
    let (cwd, startup_diagnostics) = if host.kind == "ssh" {
        let (endpoint, token) = ssh_bootstrap.take().unwrap_or((None, None));
        let bootstrap = serde_json::json!({"endpoint": &endpoint, "token": &token}).to_string();
        let result = child
            .stdin
            .as_mut()
            .ok_or_else(|| "Could not open Codex app-server stdin.".to_string())
            .and_then(|stdin| {
                stdin
                    .write_all(
                        format!("MONITTER/CODEX-APP-SERVER/1 {}\n", bootstrap.len()).as_bytes(),
                    )
                    .and_then(|_| stdin.write_all(bootstrap.as_bytes()))
                    .and_then(|_| stdin.flush())
                    .map_err(|error| format!("Could not bootstrap SSH Codex app-server: {error}"))
            });
        if let Err(error) = result {
            terminate_bounded(&mut child);
            return Err(error);
        }
        let Some(stderr_pipe) = stderr.as_mut() else {
            terminate_bounded(&mut child);
            return Err("Could not read SSH Codex app-server diagnostics.".into());
        };
        match wait_for_remote_app_server_ready(stderr_pipe, control, token.as_deref()) {
            Ok(value) => value,
            Err(error) => {
                terminate_bounded(&mut child);
                return Err(error);
            }
        }
    } else {
        (task.cwd.clone(), String::new())
    };
    control.set_app_server_cwd(cwd.clone());
    Ok(SpawnedAppServer {
        child,
        collaboration_endpoint,
        jev_decisions_endpoint,
        stderr,
        cwd,
        startup_diagnostics,
    })
}

pub(crate) fn broker_port(endpoint: &str) -> Result<u16, String> {
    let address = endpoint
        .strip_prefix("http://127.0.0.1:")
        .ok_or("Collaboration broker must use a loopback endpoint.")?;
    let port = address
        .split('/')
        .next()
        .ok_or("Collaboration broker endpoint is invalid.")?
        .parse::<u16>()
        .map_err(|_| "Collaboration broker endpoint is invalid.".to_string())?;
    if port == 0 {
        return Err("Collaboration broker endpoint is invalid.".into());
    }
    Ok(port)
}

fn title_reader<R: Read + Send + 'static>(
    mut reader: R,
    limit: usize,
) -> mpsc::Receiver<Result<Vec<u8>, std::io::Error>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = reader
            .by_ref()
            .take(limit.saturating_add(1) as u64)
            .read_to_end(&mut bytes)
            .and_then(|_| {
                if bytes.len() > limit {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "SSH diagnostic output exceeded its bound.",
                    ))
                } else {
                    Ok(bytes)
                }
            });
        let _ = sender.send(result);
    });
    receiver
}

fn stage_remote_helper(
    host: &Host,
    helper: &PathBuf,
    control: &RunControl,
) -> Result<(String, String), String> {
    let source =
        fs::read(helper).map_err(|error| format!("Cannot read collaboration helper: {error}"))?;
    let mut command = ssh_command(host);
    add_ssh_options(&mut command, host);
    command
        .arg(ssh_target(host)?)
        .arg("umask 077; d=$(mktemp -d /tmp/monitter-mcp.XXXXXXXX) || exit; cat > \"$d/monitter_mcp.py\" && chmod 700 \"$d/monitter_mcp.py\" && printf '__MONITTER_HELPER_DIR__%s\\n' \"$d\"")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    isolate_child(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not stage collaboration helper on SSH host: {error}"))?;
    let Some(mut stdin) = child.stdin.take() else {
        terminate_bounded(&mut child);
        return Err("Could not open SSH helper staging input.".into());
    };
    // Do not block the setup deadline or Stop behind a stalled SSH stdin.
    // Drain stderr concurrently so an early host-key failure survives a broken
    // upload pipe and is reported instead of the secondary write error.
    let (write_sender, write_receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = stdin.write_all(&source);
        drop(stdin);
        let _ = write_sender.send(result);
    });
    let Some(stdout) = child.stdout.take() else {
        terminate_bounded(&mut child);
        return Err("Could not read SSH helper staging output.".into());
    };
    let Some(stderr) = child.stderr.take() else {
        terminate_bounded(&mut child);
        return Err("Could not read SSH helper staging diagnostics.".into());
    };
    let receiver = title_reader(stdout, 8 * 1024);
    let diagnostics = title_reader(stderr, 8 * 1024);
    let deadline = Instant::now() + Duration::from_secs(20);
    let output = loop {
        if control.cancelled.load(Ordering::SeqCst) {
            terminate_bounded(&mut child);
            return Err("Collaboration helper staging was cancelled.".into());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            terminate_bounded(&mut child);
            return Err("Timed out staging collaboration helper on SSH host.".into());
        }
        match receiver.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(Ok(output)) => break String::from_utf8_lossy(&output).into_owned(),
            Ok(Err(_)) => {
                terminate_bounded(&mut child);
                return Err("Could not read SSH helper staging output.".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                terminate_bounded(&mut child);
                return Err("Could not read SSH helper staging output.".into());
            }
        }
    };
    // EOF on SSH stdout can arrive just before the local SSH process is reaped.
    // Wait only for the remainder of the bounded staging window instead of treating
    // that normal race as a staging failure.
    let status = loop {
        if control.cancelled.load(Ordering::SeqCst) {
            terminate_bounded(&mut child);
            return Err("Collaboration helper staging was cancelled.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                terminate_bounded(&mut child);
                return Err("Timed out waiting for SSH helper staging to finish.".into());
            }
            Err(_) => {
                terminate_bounded(&mut child);
                return Err("Could not read SSH helper staging status.".into());
            }
        }
    };
    if !status.success() {
        let detail = diagnostics
            .recv_timeout(Duration::from_secs(1))
            .ok()
            .and_then(Result::ok)
            .map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|text| !text.is_empty())
            .map(|text| text.chars().take(800).collect::<String>());
        return Err(format!(
            "SSH helper staging exited with {}{}",
            status
                .code()
                .map_or("a signal".into(), |code| format!("status {code}")),
            detail
                .map(|text| format!(": {text}"))
                .unwrap_or_else(|| ".".into())
        ));
    }
    if let Err(error) = write_receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "SSH helper upload did not finish.".to_string())?
    {
        return Err(format!(
            "Could not send collaboration helper to SSH host: {error}"
        ));
    }
    let directory = output
        .strip_prefix("__MONITTER_HELPER_DIR__")
        .and_then(|value| value.lines().next())
        .unwrap_or_default();
    let suffix = directory
        .strip_prefix("/tmp/monitter-mcp.")
        .unwrap_or_default();
    if suffix.len() < 8 || !suffix.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err("SSH host returned an invalid collaboration helper path.".into());
    }
    if output != format!("__MONITTER_HELPER_DIR__{directory}\n") {
        cleanup_remote_helper(host, directory);
        return Err("SSH host returned unexpected collaboration helper output.".into());
    }
    Ok((directory.into(), format!("{directory}/monitter_mcp.py")))
}

fn start_reverse_tunnel(
    host: &Host,
    endpoint: &str,
    control: &RunControl,
) -> Result<(Child, u16), String> {
    let local_port = broker_port(endpoint)?;
    let mut command = ssh_command(host);
    add_ssh_options(&mut command, host);
    command
        .args(["-N", "-v", "-o", "ExitOnForwardFailure=yes", "-R"])
        .arg(format!("127.0.0.1:0:127.0.0.1:{local_port}"))
        .arg(ssh_target(host)?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    isolate_child(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start SSH collaboration tunnel: {error}"))?;
    let Some(stderr) = child.stderr.take() else {
        terminate_bounded(&mut child);
        return Err("Could not read SSH collaboration tunnel status.".into());
    };
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut allocated = false;
        let mut diagnostics = Vec::new();
        for line in BufReader::new(stderr).lines() {
            if let Ok(line) = line {
                if diagnostics.len() < 4096 {
                    diagnostics.extend(line.as_bytes().iter().take(4096 - diagnostics.len()));
                    diagnostics.push(b'\n');
                }
                if !allocated {
                    if let Some(port) = line
                        .split("Allocated port ")
                        .nth(1)
                        .and_then(|rest| rest.split_whitespace().next())
                        .and_then(|value| value.parse::<u16>().ok())
                    {
                        allocated = true;
                        let _ = sender.send(Ok(port));
                    }
                }
            }
        }
        if !allocated {
            let _ = sender.send(Err(with_ssh_diagnostic(
                "Could not establish a loopback-only SSH collaboration tunnel.",
                &diagnostics,
            )));
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if control.cancelled.load(Ordering::SeqCst) {
            terminate_bounded(&mut child);
            return Err("Collaboration tunnel setup was cancelled.".into());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            terminate_bounded(&mut child);
            return Err("Could not establish a loopback-only SSH collaboration tunnel.".into());
        }
        match receiver.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(Ok(port)) if port != 0 => return Ok((child, port)),
            Ok(Err(error)) => {
                terminate_bounded(&mut child);
                return Err(error);
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                terminate_bounded(&mut child);
                return Err("Could not establish a loopback-only SSH collaboration tunnel.".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        }
    }
}

pub(crate) fn prepare_remote_collaboration(
    host: &Host,
    endpoint: &str,
    control: &RunControl,
) -> Result<RemoteCollaboration, String> {
    let (tunnel, port) = start_reverse_tunnel(host, endpoint, control)?;
    Ok(RemoteCollaboration {
        endpoint: format!("http://127.0.0.1:{port}/mcp"),
        tunnel: Some(tunnel),
    })
}

/// The provider run owns its loopback reverse tunnel, including cancellation
/// and bounded teardown. No helper file or process is installed remotely.
pub(crate) fn attach_remote_collaboration(mut remote: RemoteCollaboration, control: &RunControl) {
    if let Some(tunnel) = remote.tunnel.take() {
        control.add_auxiliary(tunnel);
    }
}

pub(crate) fn abort_remote_collaboration(remote: RemoteCollaboration) {
    drop(remote);
}

fn cleanup_remote_helper(host: &Host, helper_dir: &str) {
    let Ok(target) = ssh_target(host) else {
        return;
    };
    let mut command = ssh_command(host);
    add_ssh_options(&mut command, host);
    command
        .arg(target)
        .arg(format!(
            "rm -f -- {}/monitter_mcp.py && rmdir -- {}",
            posix_quote(helper_dir),
            posix_quote(helper_dir)
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(mut child) = command.spawn() {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        terminate_bounded(&mut child);
    }
}

/// Largest provider stdout record retained in memory. Matches the Codex
/// app-server JSON-RPC convention so large tool results remain readable.
const PROVIDER_STDOUT_LINE_MAX: usize = 256 * 1024 * 1024;
/// Stderr is diagnostic only; matches the Codex app-server stderr limit.
const PROVIDER_STDERR_LINE_MAX: usize = 64 * 1024;
/// Raw provider text quoted in a recorded error is clipped to this many bytes.
const PROVIDER_ERROR_PREVIEW_MAX: usize = 512;

pub(crate) use crate::runtime_io::BoundedLineOutcome as ProviderLine;

/// Reads one newline-terminated record while retaining at most `max` bytes.
/// Unlike `BufRead::lines`, a child that never emits a newline cannot make the
/// reader allocate without bound; the oversized record is skipped instead.
fn read_provider_line<R: Read>(
    reader: &mut BufReader<R>,
    max: usize,
) -> std::io::Result<Option<ProviderLine>> {
    crate::runtime_io::read_bounded_line_draining(reader, max)
}

/// Clips raw provider text before it is interpolated into a durable error.
fn provider_error_preview(text: &str) -> String {
    if text.len() <= PROVIDER_ERROR_PREVIEW_MAX {
        return text.to_string();
    }
    let mut end = PROVIDER_ERROR_PREVIEW_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… ({} bytes total)", &text[..end], text.len())
}

/// Couples a stdout reader's in-flight approval wait to provider process exit.
/// Once the child is reaped no decision can be delivered to it, so the runner
/// must wake the waiter before joining the reader. This is a stop reason, not
/// user cancellation: it never touches `RunControl::cancelled`.
#[derive(Default)]
struct ProviderApprovalExit {
    exited: AtomicBool,
    pending: Mutex<Option<String>>,
}

impl ProviderApprovalExit {
    fn has_exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
    }

    fn keep_waiting(&self, control: &RunControl) -> bool {
        !control.is_cancelled() && !self.has_exited()
    }

    /// Waits for a decision unless the run is cancelled or its process exits.
    /// An undecided request is expired so it cannot remain pending in the UI.
    fn wait(
        &self,
        service: &Service,
        control: &RunControl,
        approval_id: &str,
    ) -> Result<ApprovalDecision, String> {
        // Registration and `signal_exit` share this lock: either the exit is
        // already visible here, or `signal_exit` sees this ID and expires it.
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if self.exited.load(Ordering::SeqCst) {
                drop(pending);
                let _ = service.expire_approval_request(approval_id);
                return Err("Provider exited before an approval decision.".into());
            }
            *pending = Some(approval_id.to_string());
        }
        let decision = service.wait_for_approval(approval_id, || self.keep_waiting(control));
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.as_deref() == Some(approval_id) {
                *pending = None;
            }
        }
        if decision.is_err() {
            let _ = service.expire_approval_request(approval_id);
        }
        decision
    }

    /// Marks the provider process as exited and promptly wakes any waiter by
    /// expiring its pending request (which notifies approval waiters).
    fn signal_exit(&self, service: &Service) {
        let pending = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            self.exited.store(true, Ordering::SeqCst);
            pending.take()
        };
        if let Some(approval_id) = pending {
            let _ = service.expire_approval_request(&approval_id);
        }
    }
}

pub fn start(service: Arc<Service>, task_id: String, prompt: String, control: Arc<RunControl>) {
    service.work_log_register_run(&task_id,&control);
    thread::spawn(move || {
        let (mut task, host) = match service.task_and_host(&task_id) {
            Ok(value) => value,
            Err(error) => {
                service.finish_provider_run(&task_id, &control, "error", Some(error));
                return;
            }
        };
        // Codex uses one owned, resident app-server connection per Monitter
        // task.  Do not route it through exec's one-shot JSONL protocol.
        if task.provider == "codex" {
            crate::codex_app_server::start(service, task_id, prompt, control);
            return;
        }
        // ACP is a resident JSON-RPC transport. Never send it through the
        // one-shot provider runner: doing so would lose its session and make
        // a later prompt/recovery ambiguous.
        if task.provider == "acp" {
            crate::acp_runtime::start(service, task_id, prompt, control);
            return;
        }
        let mut extensions = match service.runtime_extensions_for_task(&task_id) {
            Ok(extensions) => extensions,
            Err(error) => {
                service.finish_provider_run(&task_id, &control, "error", Some(error));
                return;
            }
        };
        if let Err(error) = extensions.validate_for(&task.provider, &host.kind) {
            service.finish_provider_run(&task_id, &control, "error", Some(error));
            return;
        }
        let jev_decisions_grant = match service.jev_decisions_grant(&task_id) {
            Ok(grant) => grant,
            Err(error) => {
                service.finish_provider_run(&task_id, &control, "error", Some(error));
                return;
            }
        };
        if jev_decisions_grant.is_some() && (host.kind != "local" || task.provider != "claude") {
            let reason = if host.kind != "local" {
                "Jev Decisions MCP is not supported on SSH hosts until a dedicated secure tunnel is available."
            } else {
                "Jev Decisions MCP is not supported by this provider. Select local Codex, Claude, or ACP."
            };
            service.finish_provider_run(&task_id, &control, "error", Some(reason.into()));
            return;
        }
        control.set_mcp_fingerprint(extensions.mcp_fingerprint());
        let prompt = extensions.prompt(&prompt);
        let prompt = if jev_decisions_grant.is_some() {
            with_jev_decisions_guidance(&prompt)
        } else {
            prompt
        };
        if task.provider == "claude" && host.kind != "local" {
            service.finish_provider_run(
                &task_id, &control,
                "error",
                Some(
                    "Claude interactive sessions currently require a local desktop host. The SSH supervisor is not yet a full-duplex JSON transport, so Monitter will not fall back to a one-shot Claude run.".into(),
                ),
            );
            return;
        }
        if task.provider == "opencode" {
            if let Some(session_id) = task.native_session_id.clone() {
                let directory = match opencode_export_directory(&host, &task, &session_id, &control)
                {
                    Ok(directory) => directory,
                    Err(error) => {
                        if control.cancelled.load(Ordering::SeqCst) {
                            service.finish_provider_run(&task_id, &control, "interrupted", None);
                        } else {
                            service.finish_provider_run(&task_id, &control, "error", Some(error));
                        }
                        return;
                    }
                };
                match service.restore_opencode_task_directory(&task_id, &session_id, &directory) {
                    Ok(updated) => task = updated,
                    Err(error) => {
                        service.finish_provider_run(&task_id, &control, "error", Some(error));
                        return;
                    }
                }
            }
        }
        let grant = if matches!(task.provider.as_str(), "codex" | "claude" | "opencode") {
            match service.collaboration_grant(&task_id) {
                Ok(grant) => grant,
                Err(error) => {
                    service.finish_provider_run(&task_id, &control, "error", Some(error));
                    return;
                }
            }
        } else {
            None
        };
        let mut remote_collaboration = match (grant.as_ref(), host.kind.as_str()) {
            (Some(grant), "ssh") => {
                match prepare_remote_collaboration(&host, &grant.endpoint, &control) {
                    Ok(remote) => Some(remote),
                    Err(error) => {
                        if control.cancelled.load(Ordering::SeqCst) {
                            service.finish_provider_run(&task_id, &control, "interrupted", None);
                        } else {
                            service.finish_provider_run(&task_id, &control, "error", Some(error));
                        }
                        return;
                    }
                }
            }
            _ => None,
        };
        if control.cancelled.load(Ordering::SeqCst) {
            if let Some(remote) = remote_collaboration.take() {
                abort_remote_collaboration(remote);
            }
            service.finish_provider_run(&task_id, &control, "interrupted", None);
            return;
        }
        let command_grant = grant.as_ref().map(|grant| SessionGrant {
            endpoint: remote_collaboration
                .as_ref()
                .map(|remote| remote.endpoint.clone())
                .unwrap_or_else(|| grant.endpoint.clone()),
            token: grant.token.clone(),
            enabled_tools: grant.enabled_tools.clone(),
        });
        let grant_for_command = command_grant.as_ref();
        let mut claude_config_value = extensions.claude_config();
        if task.provider == "claude" {
            if let Some(grant) = grant_for_command {
                if let (Some(target), Some(builtin)) = (
                    claude_config_value
                        .pointer_mut("/mcpServers")
                        .and_then(Value::as_object_mut),
                    serde_json::from_str::<Value>(&claude_mcp_config(&grant.endpoint))
                        .ok()
                        .and_then(|value| value.pointer("/mcpServers/monitter").cloned()),
                ) {
                    target.insert("monitter".into(), builtin);
                }
            }
            if let Some(grant) = jev_decisions_grant.as_ref() {
                if let Some(servers) = claude_config_value
                    .pointer_mut("/mcpServers")
                    .and_then(Value::as_object_mut)
                {
                    servers.insert(
                        "jev_decisions".into(),
                        jev_decisions_claude_mcp_server(&grant.endpoint),
                    );
                }
            }
        }
        let claude_config = if task.provider == "claude"
            && claude_config_value["mcpServers"]
                .as_object()
                .is_some_and(|servers| !servers.is_empty())
        {
            match crate::extensions_runtime::write_private_claude_config(&claude_config_value) {
                Ok(file) => Some(file),
                Err(error) => {
                    service.finish_provider_run(&task_id, &control, "error", Some(error));
                    return;
                }
            }
        } else {
            None
        };
        let mut command = match build_command_with_jev_options(
            &host,
            &task,
            grant_for_command,
            jev_decisions_grant.as_ref(),
            claude_config.as_ref().map(|file| file.path()),
            extensions.auto_approve_monitter_mcp,
        ) {
            Ok(command) => command,
            Err(error) => {
                if let Some(remote) = remote_collaboration.take() {
                    abort_remote_collaboration(remote);
                }
                service.finish_provider_run(&task_id, &control, "error", Some(error));
                return;
            }
        };
        if let Err(error) =
            service.apply_environment_secrets_to_local_user_command(&task_id, &host, &mut command)
        {
            if let Some(remote) = remote_collaboration.take() {
                abort_remote_collaboration(remote);
            }
            service.finish_provider_run(&task_id, &control, "error", Some(error));
            return;
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                if let Some(remote) = remote_collaboration.take() {
                    abort_remote_collaboration(remote);
                }
                service.finish_provider_run(
                    &task_id, &control,
                    "error",
                    Some(format!("Could not start {}: {error}", task.provider)),
                );
                return;
            }
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        // Capture Claude's owned tree before its first prompt. Later unknown
        // descendants conservatively pin the runtime rather than being killed
        // by idle GC. An unavailable sample merely disables GC for this owner.
        if task.provider == "claude" {
            let _ = control.capture_runtime_process_baseline_for_pid(child.id() as libc::pid_t);
        }
        let remote_supervised = host.kind == "ssh";
        let remote_endpoint = remote_collaboration
            .as_ref()
            .map(|remote| remote.endpoint.clone());
        let control_stdin = if let Some(mut stdin) = child.stdin.take() {
            let write_result = if remote_supervised {
                let prompt_frame = if task.provider == "hermes" {
                    hermes_prompt_frame(&prompt)
                } else {
                    prompt.clone()
                };
                let collaboration_frame = grant.as_ref().map(|grant| {
                    let mut frame = serde_json::json!({
                        "endpoint": remote_endpoint.as_deref().unwrap_or(&grant.endpoint),
                        "token": &grant.token,
                    });
                    if task.provider == "opencode" {
                        frame["opencodeHttp"] = Value::Bool(true);
                    }
                    frame.to_string()
                });
                if let Some(frame) = collaboration_frame {
                    stdin
                        .write_all(format!("MONITTER/COLLAB/1 {}\n", frame.len()).as_bytes())
                        .and_then(|_| stdin.write_all(frame.as_bytes()))
                        .and_then(|_| {
                            stdin.write_all(
                                format!("MONITTER/1 {}\n", prompt_frame.len()).as_bytes(),
                            )
                        })
                        .and_then(|_| stdin.write_all(prompt_frame.as_bytes()))
                        .and_then(|_| stdin.flush())
                } else {
                    stdin
                        .write_all(format!("MONITTER/1 {}\n", prompt_frame.len()).as_bytes())
                        .and_then(|_| stdin.write_all(prompt_frame.as_bytes()))
                        .and_then(|_| stdin.flush())
                }
            } else if task.provider == "claude" {
                let frame = adapters::claude::user_frame(&prompt).to_string();
                stdin
                    .write_all(frame.as_bytes())
                    .and_then(|_| stdin.write_all(b"\n"))
                    .and_then(|_| stdin.flush())
            } else if task.provider == "hermes" {
                stdin
                    .write_all(hermes_prompt_frame(&prompt).as_bytes())
                    .and_then(|_| stdin.flush())
            } else {
                stdin
                    .write_all(prompt.as_bytes())
                    .and_then(|_| stdin.write_all(b"\n"))
            };
            if let Err(error) = write_result {
                terminate_bounded(&mut child);
                if let Some(remote) = remote_collaboration.take() {
                    abort_remote_collaboration(remote);
                }
                service.finish_provider_run(
                    &task_id, &control,
                    "error",
                    Some(format!("Could not send prompt to provider: {error}")),
                );
                return;
            }
            if remote_supervised || matches!(task.provider.as_str(), "hermes" | "claude") {
                Some(stdin)
            } else {
                None
            }
        } else {
            terminate_bounded(&mut child);
            if let Some(remote) = remote_collaboration.take() {
                abort_remote_collaboration(remote);
            }
            service.finish_provider_run(
                &task_id, &control,
                "error",
                Some("Could not open provider stdin.".into()),
            );
            return;
        };

        if let Some(remote) = remote_collaboration.take() {
            attach_remote_collaboration(remote, &control);
        }

        if let Err(error) = control.install(child, control_stdin) {
            control.cleanup_auxiliary();
            service.finish_provider_run(&task_id, &control, "error", Some(error));
            return;
        }
        if task.provider == "claude" {
            control.record_launch_model_settings(&task);
            control.mark_resident();
            // Claude's stream-json session can cold-resume through its saved
            // native session ID. The collector additionally requires that ID
            // to be durable before it can claim this resident owner.
            control.set_resume_supported(true);
        }

        let failed_event = Arc::new(AtomicBool::new(false));
        let assistant_seen = Arc::new(AtomicBool::new(false));
        let task_provider = task.provider.clone();
        let approval_exit = Arc::new(ProviderApprovalExit::default());
        let stdout_thread = stdout.map(|stdout| {
            let service = service.clone();
            let task = task_id.clone();
            let provider = task_provider.clone();
            let control = control.clone();
            let failed_event = failed_event.clone();
            let assistant_seen = assistant_seen.clone();
            let approval_exit = approval_exit.clone();
            thread::spawn(move || {
                let mut seen_claude_inputs = HashSet::new();
                let mut previous_claude_cost = Some(0.0);
                let mut reader = BufReader::new(stdout);
                loop {
                    let read = read_provider_line(&mut reader, PROVIDER_STDOUT_LINE_MAX);
                    // `retire_owned` can reap the process before this reader
                    // has drained its final pipe buffer. Those late records
                    // belong to the retired owner and must never be applied
                    // after the registry releases a cold-resumed successor.
                    if control.is_planned_retirement() {
                        break;
                    }
                    let Some(_event_permit) = control.begin_event_processing() else {
                        break;
                    };
                    let line = match read {
                        Ok(None) => break,
                        Ok(Some(ProviderLine::Line(line))) => Ok(line),
                        Ok(Some(ProviderLine::Oversized { limit })) => Err(format!(
                            "Provider emitted an output line larger than {limit} bytes; it was skipped."
                        )),
                        Ok(Some(ProviderLine::NonUtf8)) => Err(
                            "Provider emitted non-UTF-8 output; the line was skipped.".to_string(),
                        ),
                        Err(error) => {
                            failed_event.store(true, Ordering::SeqCst);
                            service.record(
                                &task,
                                "error",
                                "Could not read provider output",
                                error.to_string(),
                            );
                            break;
                        }
                    };
                    match line {
                        Ok(line) => match serde_json::from_str::<Value>(&line) {
                            Ok(mut value) => {
                                let complete_claude_turn = provider == "claude"
                                    && value.get("type").and_then(Value::as_str) == Some("result");
                                if complete_claude_turn {
                                    crate::session_cost::claude_result_cost(&mut previous_claude_cost, &mut value);
                                }
                                if provider == "claude" {
                                    if adapters::claude::is_user_replay(&value) {
                                        service.claude_steer_replay(&task, &control, &value);
                                        continue;
                                    }
                                    control.observe_claude_background_task(&value);
                                    if let Some((request_id, tool, input, summary, detail, risk)) =
                                        claude_approval(&value)
                                    {
                                        if tool == "AskUserQuestion" {
                                            if !seen_claude_inputs.contains(&request_id) {
                                                if seen_claude_inputs.len() < 256 {
                                                    seen_claude_inputs.insert(request_id.clone());
                                                    handle_claude_user_question(service.clone(), task.clone(), control.clone(),
                                                        request_id, input, summary, detail);
                                                } else {
                                                    let frame = adapters::claude::permission_response(&request_id, false, &input);
                                                    let _ = control.send_control(&frame.to_string());
                                                }
                                            }
                                            continue;
                                        }
                                        control.mark_tool_work_observed();
                                        let request = service.create_approval_request(
                                            CreateApprovalRequest {
                                                task_id: task.clone(),
                                                provider: provider.clone(),
                                                run_id: request_id.clone(),
                                                tool,
                                                summary,
                                                detail,
                                                risk,
                                                raw_input: Some(
                                                    serde_json::json!({"rawInput": input}),
                                                ),
                                            },
                                        );
                                        if let Ok(request) = &request {
                                            if let Ok(mut owners) =
                                                service.app_server_approvals.lock()
                                            {
                                                owners.insert(
                                                    request.id.clone(),
                                                    Arc::downgrade(&control),
                                                );
                                            }
                                        }
                                        let allow = match request.and_then(|request| {
                                            approval_exit.wait(&service, &control, &request.id)
                                        }) {
                                            Ok(ApprovalDecision::ApproveOnce)
                                            | Ok(ApprovalDecision::ApproveSession)
                                            | Ok(ApprovalDecision::ApproveAlways) => true,
                                            Ok(ApprovalDecision::Deny) | Err(_) => false,
                                        };
                                        if !approval_exit.has_exited() {
                                            let frame = adapters::claude::permission_response(
                                                &request_id,
                                                allow,
                                                &input,
                                            );
                                            if let Err(error) =
                                                control.send_control(&frame.to_string())
                                            {
                                                if !control.cancelled.load(Ordering::SeqCst)
                                                    && !approval_exit.has_exited()
                                                {
                                                    failed_event.store(true, Ordering::SeqCst);
                                                    service.record(
                                                        &task,
                                                        "error",
                                                        "Could not apply Claude approval",
                                                        error,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                                for parsed in parse_events(&provider, &value) {
                                    if parsed.event.as_ref().is_some_and(|(kind, _, _)| {
                                        matches!(kind.as_str(), "tool" | "computer")
                                    }) {
                                        control.mark_tool_work_observed();
                                    }
                                    if provider == "hermes" {
                                        if let Some((request_id, tool, summary, detail)) =
                                            hermes_approval(&parsed)
                                        {
                                            let request = service.create_approval_request(
                                                CreateApprovalRequest {
                                                    task_id: task.clone(),
                                                    provider: provider.clone(),
                                                    run_id: request_id.clone(),
                                                    tool,
                                                    summary,
                                                    detail,
                                                    risk: "unknown".into(),
                                                    raw_input: None,
                                                },
                                            );
                                            if let Ok(request) = &request {
                                                if let Ok(mut owners) =
                                                    service.app_server_approvals.lock()
                                                {
                                                    owners.insert(
                                                        request.id.clone(),
                                                        Arc::downgrade(&control),
                                                    );
                                                }
                                            }
                                            match request.and_then(|request| {
                                                let decision =
                                                    approval_exit.wait(&service, &control, &request.id);
                                                if let Ok(mut owners) =
                                                    service.app_server_approvals.lock()
                                                {
                                                    owners.remove(&request.id);
                                                }
                                                decision
                                            }) {
                                                Ok(ApprovalDecision::ApproveOnce)
                                                | Ok(ApprovalDecision::ApproveSession)
                                                | Ok(ApprovalDecision::ApproveAlways) => {
                                                    if !approval_exit.has_exited() {
                                                        let frame = serde_json::json!({
                                                            "type": "approval_response",
                                                            "request_id": request_id,
                                                            "decision": "approve_once",
                                                        });
                                                        if let Err(error) =
                                                            control.send_control(&frame.to_string())
                                                        {
                                                            if !control
                                                                .cancelled
                                                                .load(Ordering::SeqCst)
                                                                && !approval_exit.has_exited()
                                                            {
                                                                failed_event
                                                                    .store(true, Ordering::SeqCst);
                                                                service.record(
                                                                    &task,
                                                                    "error",
                                                                    "Could not apply approval",
                                                                    error,
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                                Ok(ApprovalDecision::Deny) | Err(_) => {
                                                    if !approval_exit.has_exited() {
                                                        let frame = serde_json::json!({
                                                            "type": "approval_response",
                                                            "request_id": request_id,
                                                            "decision": "deny",
                                                        });
                                                        if let Err(error) =
                                                            control.send_control(&frame.to_string())
                                                        {
                                                            if !control
                                                                .cancelled
                                                                .load(Ordering::SeqCst)
                                                                && !approval_exit.has_exited()
                                                            {
                                                                failed_event
                                                                    .store(true, Ordering::SeqCst);
                                                                service.record(
                                                                    &task,
                                                                    "error",
                                                                    "Could not deny approval",
                                                                    error,
                                                                );
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    if parsed.failed {
                                        failed_event.store(true, Ordering::SeqCst);
                                    }
                                    if parsed.assistant.is_some() {
                                        assistant_seen.store(true, Ordering::SeqCst);
                                    }
                                    let applied = if service.is_internal_admin_task(&task) {
                                        let text = parsed.assistant.clone();
                                        service.app_server_event(&task, &control, None, parsed).map(|()| {
                                            if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                                                service.admin_turn_broker.capture_assistant_text_owned(&task, &control, &text);
                                            }
                                        })
                                    } else {
                                        service.apply_event(&task, parsed)
                                    };
                                    if let Err(error) = applied {
                                        if control.is_cancelled() || control.is_planned_retirement() { continue; }
                                        failed_event.store(true, Ordering::SeqCst);
                                        service.record(
                                            &task,
                                            "error",
                                            "Provider event rejected",
                                            error,
                                        );
                                    }
                                }
                                // Attribute the final result usage to this
                                // current run before making the resident
                                // transport eligible for its next prompt.
                                if complete_claude_turn {
                                    service.claude_steer_result(
                                        &task, &control,
                                        value.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                                    );
                                }
                            }
                            Err(error) => {
                                failed_event.store(true, Ordering::SeqCst);
                                service.record(
                                    &task,
                                    "error",
                                    "Invalid provider JSON event",
                                    format!("{error}: {}", provider_error_preview(&line)),
                                )
                            }
                        },
                        Err(error) => {
                            failed_event.store(true, Ordering::SeqCst);
                            service.record(
                                &task,
                                "error",
                                "Could not read provider output",
                                error,
                            )
                        }
                    }
                }
            })
        });
        let stderr_thread = stderr.map(|stderr| {
            let service = service.clone();
            let task = task_id.clone();
            let control = control.clone();
            thread::spawn(move || {
                let mut diagnostic_recorded = false;
                let mut read_error_recorded = false;
                let mut reader = BufReader::new(stderr);
                loop {
                    let read = read_provider_line(&mut reader, PROVIDER_STDERR_LINE_MAX);
                    if control.is_planned_retirement() {
                        break;
                    }
                    let Some(_event_permit) = control.begin_event_processing() else {
                        break;
                    };
                    match read {
                        Ok(None) => break,
                        Ok(Some(ProviderLine::Line(line))) => {
                            if !diagnostic_recorded {
                                if let Some(detail) = provider_stderr_diagnostic(&line) {
                                    diagnostic_recorded = true;
                                    service.record(&task, "error", "Provider diagnostic", detail);
                                }
                            }
                        }
                        Ok(Some(ProviderLine::Oversized { limit })) => {
                            if !read_error_recorded {
                                read_error_recorded = true;
                                service.record(
                                    &task,
                                    "error",
                                    "Could not read provider stderr",
                                    format!(
                                        "Provider emitted a stderr line larger than {limit} bytes; it was skipped."
                                    ),
                                );
                            }
                        }
                        Ok(Some(ProviderLine::NonUtf8)) => {
                            if !read_error_recorded {
                                read_error_recorded = true;
                                service.record(
                                    &task,
                                    "error",
                                    "Could not read provider stderr",
                                    "Provider emitted non-UTF-8 stderr output; it was skipped."
                                        .to_string(),
                                );
                            }
                        }
                        Err(error) => {
                            if !read_error_recorded {
                                read_error_recorded = true;
                                service.record(
                                    &task,
                                    "error",
                                    "Could not read provider stderr",
                                    error.to_string(),
                                );
                            }
                            break;
                        }
                    }
                }
            })
        });

        let result = control.wait();
        // Close steer admission as soon as the native process is reaped, even
        // while the reader drains its last replay/result records.
        if task.provider == "claude" { control.resident.store(false, Ordering::SeqCst); }
        // Wake any stdout approval waiter before joining `stdout_thread` so a
        // process exit during an unapproved prompt cannot deadlock the runner
        // or misclassify exit as user cancellation.
        approval_exit.signal_exit(&service);
        if let Some(handle) = stdout_thread {
            let _ = handle.join();
        }
        if let Some(handle) = stderr_thread {
            let _ = handle.join();
        }
        // The collector owns planned retirement and performs the pointer-
        // checked registry release once all resources have been reaped. Do
        // not turn its intentional EOF into a task interruption or error.
        if control.is_planned_retirement() {
            return;
        }
        match result {
            Ok(_status) if control.cancelled.load(Ordering::SeqCst) => {
                service.finish_provider_run(&task_id, &control, "interrupted", None)
            }
            Ok(status) if status.success() && failed_event.load(Ordering::SeqCst) => service
                .finish_provider_run(
                    &task_id, &control,
                    "error",
                    Some(format!(
                        "{} reported an error in its event stream.",
                        task.provider
                    )),
                ),
            Ok(status) if status.success() && !assistant_seen.load(Ordering::SeqCst) => service
                .finish_provider_run(
                    &task_id, &control,
                    "error",
                    Some(format!(
                        "{} completed without an assistant response.",
                        task.provider
                    )),
                ),
            Ok(status) if status.success() => service.finish_provider_run(&task_id, &control, "completed", None),
            Ok(status) => service.finish_provider_run(
                &task_id, &control,
                "error",
                Some(format!("{} exited with {status}.", task.provider)),
            ),
            Err(error) => service.finish_provider_run(&task_id, &control, "error", Some(error)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{id, now};
    use std::ffi::OsString;

    struct BootstrapScratch(PathBuf);
    impl Drop for BootstrapScratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn bootstrap_fixture(exit_after_first: bool) -> (Child, BootstrapScratch) {
        let scratch =
            BootstrapScratch(std::env::temp_dir().join(format!("monitter-bootstrap-{}", id())));
        fs::create_dir_all(&scratch.0).unwrap();
        let program = scratch.0.join("fixture.py");
        let exit_after_first = if exit_after_first { "True" } else { "False" };
        let source = format!(
            r#"#!/usr/bin/env python3
import signal,subprocess,sys
signal.signal(signal.SIGINT, signal.SIG_IGN)
signal.signal(signal.SIGTERM, signal.SIG_IGN)
grandchild=subprocess.Popen([sys.executable,'-c','import signal,time; signal.signal(signal.SIGINT, signal.SIG_IGN); signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(30)'])
open('grandchild.pid','w').write(str(grandchild.pid))
for line in sys.stdin.buffer:
    sys.stdout.buffer.write(line); sys.stdout.buffer.flush()
    if {exit_after_first}: break
"#
        );
        fs::write(&program, source).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let child = Command::new("python3")
            .args([
                "-c",
                REMOTE_APP_SERVER_BOOTSTRAP,
                scratch.0.to_str().unwrap(),
                program.to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        (child, scratch)
    }

    fn bootstrap_ready(child: &mut Child) -> mpsc::Receiver<String> {
        bootstrap_ready_with_input(child, b"")
    }

    fn bootstrap_ready_with_input(child: &mut Child, input: &[u8]) -> mpsc::Receiver<String> {
        let config = r#"{"endpoint":null,"token":null}"#;
        let stdin = child.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("MONITTER/CODEX-APP-SERVER/1 {}\n", config.len()).as_bytes())
            .unwrap();
        // Fragment the bootstrap payload, then pipeline protocol bytes in its
        // final write: switching between buffered and raw readers loses data.
        let split = config.len() / 2;
        stdin.write_all(&config.as_bytes()[..split]).unwrap();
        stdin.flush().unwrap();
        thread::sleep(Duration::from_millis(20));
        let mut tail = config.as_bytes()[split..].to_vec();
        tail.extend_from_slice(input);
        stdin.write_all(&tail).unwrap();
        stdin.flush().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        let (diagnostics_sender, diagnostics_receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut stderr = BufReader::new(stderr);
            let mut line = String::new();
            let result = stderr.read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
            let mut diagnostics = String::new();
            let _ = stderr.read_to_string(&mut diagnostics);
            let _ = diagnostics_sender.send(diagnostics);
        });
        assert!(
            receiver
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap()
                .starts_with("__MONITTER_APP_SERVER_CWD__")
        );
        diagnostics_receiver
    }

    fn bootstrap_exited(
        child: &mut Child,
        diagnostics: mpsc::Receiver<String>,
        expected_code: Option<i32>,
    ) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("bootstrap did not exit within its cleanup deadline");
            }
            thread::sleep(Duration::from_millis(25));
        };
        let diagnostics = diagnostics.recv_timeout(Duration::from_secs(2)).unwrap();
        // A SIGABRT used to satisfy the SIGHUP test's mere exit check while
        // macOS displayed a Python crash dialog. Inspect status AND stderr.
        assert!(status.code().is_some(), "{status}: {diagnostics}");
        if let Some(expected_code) = expected_code {
            assert_eq!(status.code(), Some(expected_code), "{diagnostics}");
        }
        assert!(!diagnostics.contains("Fatal Python error"), "{diagnostics}");
        assert!(!diagnostics.contains("_enter_buffered_busy"), "{diagnostics}");
    }

    fn fixture_grandchild(scratch: &BootstrapScratch) -> i32 {
        let path = scratch.0.join("grandchild.pid");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(pid) = fs::read_to_string(&path)
                .ok()
                .and_then(|value| value.trim().parse::<i32>().ok())
                .filter(|pid| *pid > 0)
            {
                return pid;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("fixture did not write its grandchild pid")
    }

    fn assert_pid_gone(pid: i32) {
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if unsafe { libc::kill(pid, 0) } != 0 {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("remote descendant {pid} survived bounded cleanup")
    }

    fn task(native: Option<&str>, model: &str) -> Task {
        Task {
            id: id(),
            agent_id: id(),
            title: "test".into(),
            native_session_id: native.map(str::to_owned),
            status: "idle".into(),
            archived: false,
            pinned: false,
            created_at: now(),
            updated_at: now(),
            parent_task_id: None,
            channel_id: None,
            host_id: id(),
            cwd: "/tmp/work folder; touch /tmp/no".into(),
            provider: "codex".into(),
            model: model.into(),
            model_settings: None,
            sandbox: "read-only".into(),
            project_id: None,
            acp: None,
            quota_resume: None,
            archived_agent_name: None, agent_worktree: None,
            codex_home: None,
        }
    }

    #[test]
    fn input_request_claude_native_answer_and_cancel_release_control_waiter() {
        for mode in ["answer", "cancel", "result", "error", "process_loss"] {
            let cancel = mode == "cancel";
            let directory =
                std::env::temp_dir().join(format!("monitter-claude-input-{}", crate::id()));
            let service = Service::open(None, directory.clone()).unwrap();
            service
                .mutate(None, |snapshot| {
                    snapshot.agents[0].provider = "claude".into();
                    snapshot.agents[0].sandbox = "harness-configured".into();
                    Ok(())
                })
                .unwrap();
            let agent = service.snapshot().unwrap().agents[0].id.clone();
            let task = service
                .create_task(crate::model::CreateTaskInput {
                    agent_id: agent,
                    title: "Claude input fixture".into(),
                    native_session_id: None,
                    parent_task_id: None,
                    channel_id: None,
                    project_id: None,
                    cwd: None,
                    model_settings: None,
                    sandbox: None,
                })
                .unwrap();
            service
                .mutate(None, |snapshot| {
                    snapshot
                        .tasks
                        .iter_mut()
                        .find(|t| t.id == task.id)
                        .unwrap()
                        .status = "running".into();
                    Ok(())
                })
                .unwrap();
            let mut command = Command::new("/bin/cat");
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            isolate_child(&mut command);
            let mut child = command.spawn().unwrap();
            let stdin = child.stdin.take();
            let stdout = child.stdout.take().unwrap();
            let control = RunControl::new(false);
            control.begin_run().unwrap();
            control.install(child, stdin).unwrap();
            service
                .runs
                .lock()
                .unwrap()
                .tasks
                .insert(task.id.clone(), control.clone());
            let (sent_tx, sent_rx) = mpsc::channel();
            let reader = thread::spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(stdout).read_line(&mut line);
                let _ = sent_tx.send(line);
            });
            let input = serde_json::json!({"questions":[{"question":"Choose route","options":[{"label":"Alpha"},{"label":"Beta"}]}],"opaque":"unchanged"});
            handle_claude_user_question(
                service.clone(),
                task.id.clone(),
                control.clone(),
                "native-question".into(),
                input,
                "Claude needs your input".into(),
                "fixture".into(),
            );
            let request = service
                .snapshot()
                .unwrap()
                .approval_requests
                .into_iter()
                .find(|r| r.task_id == task.id)
                .unwrap();
            assert_eq!(request.provider, "claude");
            assert!(!request.rememberable && request.session_scope.is_none());
            if mode == "result" {
                service.complete_resident_turn(&task.id, &control);
            } else if mode == "error" {
                service.finish(&task.id, "error", Some(mode.into()));
            } else if mode == "process_loss" {
                // Losing the exact registry owner must release the waiter even
                // before a process-exit callback finalizes durable task state.
                service.release_run(&task.id);
            } else if cancel {
                service
                    .resolve_approval_request(&request.id, ApprovalDecision::Deny)
                    .unwrap();
            } else {
                service
                    .resolve_input_request(
                        &request.id,
                        serde_json::json!({"answers":{"question_1":{"answers":["Alpha"]}}}),
                    )
                    .unwrap();
            }
            if matches!(mode, "result" | "error" | "process_loss") {
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    let snapshot = service.snapshot().unwrap();
                    let expired = snapshot
                        .approval_requests
                        .iter()
                        .find(|r| r.id == request.id)
                        .unwrap()
                        .status
                        == "expired";
                    let released = !service
                        .input_waiters
                        .lock()
                        .unwrap()
                        .contains_key(&request.id);
                    if expired && released {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "{mode} did not release native input waiter"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(
                    service
                        .resolve_input_request(
                            &request.id,
                            serde_json::json!({"answers":{"question_1":{"answers":["Alpha"]}}})
                        )
                        .is_err()
                );
                assert!(
                    sent_rx.try_recv().is_err(),
                    "no answer may be sent after terminal result"
                );
                control.cancel();
                let _ = control.wait();
                reader.join().unwrap();
                service.cleanup();
                let _ = std::fs::remove_dir_all(directory);
                continue;
            }
            let result = sent_rx.recv_timeout(Duration::from_secs(5));
            control.cancel();
            let _ = control.wait();
            reader.join().unwrap();
            service.cleanup();
            let _ = std::fs::remove_dir_all(directory);
            let frame: Value = serde_json::from_str(&result.unwrap()).unwrap();
            assert_eq!(frame["response"]["request_id"], "native-question");
            assert_eq!(
                frame["response"]["response"]["behavior"],
                if cancel { "deny" } else { "allow" }
            );
            if !cancel {
                assert_eq!(
                    frame["response"]["response"]["updatedInput"]["answers"]["Choose route"],
                    "Alpha"
                );
                assert_eq!(
                    frame["response"]["response"]["updatedInput"]["opaque"],
                    "unchanged"
                );
            }
        }
    }

    #[test]
    fn model_settings_launch_bound_change_preserves_resume_command_and_rejects_active_retirement() {
        let control = RunControl::new(false);
        let mut current = task(Some("saved-claude-session"), "old-model");
        current.provider = "claude".into();
        control.record_launch_model_settings(&current);
        control.mark_resident();
        assert!(!control.needs_model_relaunch(&current).unwrap());
        current.model = "new-model".into();
        assert!(control.needs_model_relaunch(&current).unwrap());
        let args = crate::adapters::claude::args(&current);
        assert!(args.windows(2).any(|pair| pair == ["--resume", "saved-claude-session"]));
        assert!(args.windows(2).any(|pair| pair == ["--model", "new-model"]));
        assert!(!control.try_retire_idle(Instant::now(), Duration::ZERO), "active/dormant owner cannot be retired for a model switch");
        current.model = "old-model".into();
        assert!(!control.needs_model_relaunch(&current).unwrap(), "selecting the original model does not restart it");
        current.sandbox = "yolo".into();
        assert!(control.needs_model_relaunch(&current).unwrap(), "Claude permission changes require a fresh launch");
        current.sandbox = "read-only".into();
        current.model_settings = Some(crate::model::ModelSettings { model: current.model.clone(), reasoning_effort: Some("high".into()), fast_mode: None });
        assert!(control.needs_model_relaunch(&current).unwrap(), "effort changes require a fresh launch");
        current.model_settings = None;
        current.model = "new-model".into();
        for provider in ["codex", "acp"] {
            current.provider = provider.into();
            assert!(!control.needs_model_relaunch(&current).unwrap(), "per-turn transports retain their owner");
        }
    }

    #[test]
    fn app_server_query_timeout_preserves_late_response_correlation() {
        let control = RunControl::new(false);
        *control.control_stdin.lock().unwrap() = Some(OutboundWriter::spawn(std::io::sink()).unwrap());
        let error = control.query_app_server(
            "mcpServerStatus/list", serde_json::json!({}), Duration::ZERO,
        ).unwrap_err();
        assert!(error.contains("timed out"));
        assert_eq!(control.pending_app_server_query_count().unwrap(), 1);
        let waiter = control.take_app_server_query(10)
            .expect("late startup response must still be recognized");
        assert!(waiter.send(serde_json::json!({"id":10,"result":{}})).is_err());
        assert_eq!(control.pending_app_server_query_count().unwrap(), 0);
        assert!(control.take_app_server_query(10).is_none());
        assert!(control.take_app_server_query(999).is_none());
        control.mark_app_server_turn_request(11).unwrap();
        assert!(control.take_app_server_turn_request(11));
    }

    #[test]
    fn app_server_query_unanswered_requests_are_bounded_without_eviction() {
        let control = RunControl::new(false);
        *control.control_stdin.lock().unwrap() = Some(OutboundWriter::spawn(std::io::sink()).unwrap());
        for _ in 0..128 {
            assert!(control.query_app_server(
                "config/read", serde_json::json!({}), Duration::ZERO,
            ).unwrap_err().contains("timed out"));
        }
        assert!(control.query_app_server(
            "config/read", serde_json::json!({}), Duration::ZERO,
        ).unwrap_err().contains("too many unanswered"));
        assert!(control.take_app_server_query(10).is_some());
        assert_eq!(control.app_server_queries.lock().unwrap().len(), 127);
        assert!(control.query_app_server(
            "config/read", serde_json::json!({}), Duration::ZERO,
        ).unwrap_err().contains("timed out"));
    }

    #[test]
    fn app_server_query_send_failure_removes_unsent_id() {
        let control = RunControl::new(false);
        assert!(control.query_app_server(
            "config/read", serde_json::json!({}), Duration::ZERO,
        ).is_err());
        assert!(control.take_app_server_query(10).is_none());
    }

    #[test]
    fn acp_steer_is_advertised_active_turn_only_and_preserves_correlation() {
        struct SharedWriter(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedWriter {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let control = RunControl::new(false);
        control.set_app_server_thread("mona-session".into());
        control.set_app_server_turn("acp:41".into());
        assert!(
            control
                .send_acp_steer("change course", "queued-before-advertisement".into())
                .is_err()
        );

        control.set_acp_extensions(&serde_json::json!({
            "_meta": {"mona/extensions": {
                "version": 1,
                "methods": ["mona/session/steer"]
            }}
        }));
        let captured = Arc::new(Mutex::new(Vec::new()));
        control.mark_acp_transport();
        control
            .set_acp_control(OutboundWriter::spawn(SharedWriter(captured.clone())).unwrap())
            .unwrap();
        control
            .send_acp_steer("change course", "queued-follow-up".into())
            .unwrap();

        let frame: Value = serde_json::from_slice(&captured.lock().unwrap()).unwrap();
        assert_eq!(frame["method"], "mona/session/steer");
        assert_eq!(frame["params"]["sessionId"], "mona-session");
        assert_eq!(frame["params"]["text"], "change course");
        assert_eq!(frame["params"]["expectedTurnId"], "acp:41");
        let request_id = frame["id"].as_i64().unwrap();
        let request = control.take_acp_steer_request(request_id).unwrap();
        assert_eq!(request.queued_message_id, "queued-follow-up");
        assert_eq!(request.expected_turn_id, "acp:41");
        assert_eq!(request.method, "mona/session/steer");
        assert_eq!(
            frame["params"]["clientRequestId"],
            request.client_request_id
        );
    }

    #[test]
    fn retirement_requires_strict_timeout_and_no_reader_in_flight() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();
        let since = match control.lifecycle.lock().unwrap().phase {
            RuntimePhase::Idle { since } => since,
            _ => panic!("expected idle"),
        };
        let timeout = Duration::from_secs(300);
        assert!(!control.idle_timeout_elapsed(since, timeout));
        assert!(!control.idle_timeout_elapsed(since + timeout, timeout));
        assert!(control.idle_timeout_elapsed(since + timeout + Duration::from_nanos(1), timeout));
        assert!(!control.try_retire_idle(since + timeout, timeout));
        let permit = control.begin_event_processing().unwrap();
        assert!(!control.try_retire_idle(since + timeout + Duration::from_nanos(1), timeout));
        drop(permit);
        assert!(control.try_retire_idle(since + timeout + Duration::from_nanos(1), timeout));
        assert!(!control.idle_timeout_elapsed(since + timeout + Duration::from_nanos(1), timeout));
        assert!(control.begin_event_processing().is_none());
        control.finish_retirement();
        // Buffered output remains stale even after the registry barrier opens.
        assert!(control.begin_event_processing().is_none());
    }

    #[test]
    fn idle_retirement_is_atomic_against_a_later_turn_reservation() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();

        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        assert!(control.is_retiring());
        assert!(control.is_planned_retirement());
        assert!(control.begin_run().is_err());

        control.finish_retirement();
        assert!(control.wait_for_teardown(Duration::ZERO).is_ok());
        assert!(control.begin_run().is_ok());
    }

    #[test]
    fn idle_timestamp_is_not_extended_and_pending_permission_blocks_retirement() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();
        // A second completion/read-only observation must retain the original
        // monotonic timestamp rather than extending the GC deadline.
        control.mark_idle();
        control.acp_permission_wait_started();
        assert!(!control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        control.acp_permission_wait_finished();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
    }

    #[test]
    fn active_app_server_turn_blocks_idle_retirement() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_resident();
        control.set_app_server_turn("turn-1".into());
        control.mark_idle();
        assert!(!control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        control.clear_app_server_turn();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        assert!(!control.is_resident());
        assert!(control.abort_retirement());
        assert!(control.is_idle());
    }

    #[test]
    fn cancelled_permission_reply_owns_only_its_original_turn() {
        let control = RunControl::new(false);
        control.set_app_server_turn("turn-old".into());
        assert!(control.matches_app_server_turn("turn-old"));

        control.cancel();
        assert!(control.owns_app_server_turn("turn-old"));
        assert!(!control.matches_app_server_turn("turn-old"));

        control.clear_app_server_turn();
        control.set_app_server_turn("turn-new".into());
        assert!(!control.owns_app_server_turn("turn-old"));
        assert!(control.owns_app_server_turn("turn-new"));
    }

    #[test]
    fn cancellation_does_not_unfence_a_planned_retirement() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_resident();
        control.mark_idle();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        control.cancel();
        assert!(control.is_cancelled());
        assert!(control.is_retiring());
        assert!(control.is_planned_retirement());
        assert!(!control.is_resident());
        assert!(control.begin_run().is_err());
    }

    #[test]
    fn cancellation_reservation_blocks_a_later_turn_before_teardown() {
        let control = RunControl::new(false);
        control.reserve_cancellation();
        assert!(control.is_cancelled());
        assert!(control.begin_run().is_err());
    }

    #[test]
    fn planned_retirement_reaps_an_isolated_owned_process_group() {
        let mut command = Command::new("sh");
        command
            // Capture the helper before tool work. EOF may reparent it, but
            // its verified PID/start identity remains owned and is reaped.
            .args(["-c", "sleep 30 & read ignored; exit 0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while crate::process_metrics::retirement_process_tree(control.root_pid().unwrap()).unwrap().len() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        control.capture_runtime_process_baseline().unwrap();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        control.retire_owned().unwrap();
        assert!(control.owned_process_group_exited());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn planned_retirement_reaps_a_verified_helper_that_left_its_process_group() {
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                "python3 -c 'import os,time; os.setsid(); time.sleep(30)' & echo $!; read ignored; exit 0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let helper_pid = {
            let mut line = String::new();
            BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut line)
                .unwrap();
            line.trim().parse::<libc::pid_t>().unwrap()
        };
        let unrelated = Command::new("sleep").arg("30").spawn().unwrap();
        let unrelated_identity =
            crate::process_metrics::retirement_process_tree(unsafe { libc::getpid() })
                .unwrap()
                .into_iter()
                .find(|(pid, _)| *pid == unrelated.id() as libc::pid_t)
                .unwrap();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        control.capture_runtime_process_baseline().unwrap();
        let helper_identity = control
            .runtime_process_baseline
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .iter()
            .find(|(pid, _)| *pid == helper_pid)
            .copied()
            .expect("helper must be captured before it re-parents");
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();
        assert!(control.try_retire_idle(
            Instant::now() + Duration::from_secs(6),
            Duration::from_secs(5),
        ));
        control.retire_owned().unwrap();
        assert!(
            !crate::process_metrics::retirement_process_identity_alive(
                helper_identity.0,
                helper_identity.1,
            )
            .unwrap()
        );
        assert!(
            crate::process_metrics::retirement_process_identity_alive(
                unrelated_identity.0,
                unrelated_identity.1,
            )
            .unwrap()
        );
        let _ = unsafe { libc::kill(unrelated.id() as libc::pid_t, libc::SIGKILL) };
        let _ = unrelated.wait_with_output();
    }

    fn lazy_helper_control() -> Arc<RunControl> {
        let mut command = Command::new("sh");
        command
            .args(["-c", "read ignored; sleep 30 & wait"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        control.capture_runtime_process_baseline().unwrap();
        control
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn idle_retirement_preserves_unknown_reparented_process_group_member() {
        use std::os::unix::process::CommandExt;
        let mut root_command = Command::new("/bin/cat");
        root_command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        isolate_child(&mut root_command);
        let mut child = root_command.spawn().unwrap();
        let stdin = child.stdin.take();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        control.capture_runtime_process_baseline().unwrap();
        let root = control.root_pid().unwrap();
        // Stand in for a tool that reparented but retained the provider group.
        let mut command = Command::new("/bin/sleep");
        command.arg("30").process_group(root);
        let mut background = command.spawn().unwrap();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.mark_idle();
        assert!(control.retirement_process_tree_is_safe());
        assert!(control.try_retire_idle(Instant::now() + Duration::from_secs(6), Duration::from_secs(5)));
        let retired = control.retire_owned();
        let survived = background.try_wait().unwrap().is_none();
        let _ = background.kill();
        let _ = background.wait();
        assert!(retired.is_ok(), "{retired:?}");
        assert!(survived, "idle collection killed an unowned detached background job");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn npm_title_requires_configured_canonical_package_child() {
        let node = crate::acp_discovery::resolve_command("node").unwrap();
        let node = std::fs::canonicalize(node).unwrap();
        let directory = std::env::temp_dir().join(format!("monitter-npm-ownership-{}", crate::model::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let script = directory.join("owned.js");
        std::fs::write(&script, "setInterval(()=>{}, 1000)").unwrap();
        let script = std::fs::canonicalize(script).unwrap();
        let wrapper = format!("process.title='npm exec monitter-fixture';require('child_process').spawn(process.execPath,[{}],{{stdio:'ignore'}});setInterval(()=>{{}},1000)", serde_json::to_string(&script.to_string_lossy()).unwrap());
        let provider = format!("process.stdin.once('data',()=>require('child_process').spawn(process.execPath,['-e',{}],{{stdio:'ignore'}}));setInterval(()=>{{}},1000)", serde_json::to_string(&wrapper).unwrap());
        let mut command = Command::new(&node);
        command.args(["-e", &provider]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        control.capture_runtime_process_baseline().unwrap();
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.mark_idle();
        let executable = node.to_string_lossy().into_owned();
        let bin_args = vec![script.to_string_lossy().into_owned()];
        control.runtime_infrastructure_launches.lock().unwrap().push((executable.clone(), bin_args.clone()));
        // The same wrapper name without the configured package identity cannot
        // establish ownership, even though its process title looks familiar.
        control.runtime_npm_wrapper_titles.lock().unwrap().push((executable.clone(), "npm exec monitter-fixture".into(), vec!["/missing/package.js".into()]));
        control.send_control("ready").unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while crate::process_metrics::retirement_process_tree(control.root_pid().unwrap()).unwrap().len() < 3 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let mismatch_adopted = control.refresh_configured_runtime_infrastructure().unwrap();
        let mismatch_safe = control.retirement_process_tree_is_safe();
        *control.runtime_npm_wrapper_titles.lock().unwrap() = vec![(executable, "npm exec monitter-fixture".into(), bin_args)];
        let adopted = control.refresh_configured_runtime_infrastructure().unwrap();
        let safe = control.retirement_process_tree_is_safe();
        control.cancel();
        let _ = control.wait();
        let _ = std::fs::remove_dir_all(directory);
        assert_eq!(mismatch_adopted, 0);
        assert!(!mismatch_safe);
        assert_eq!(adopted, 2);
        assert!(safe);
    }

    #[test]
    fn background_pty_process_pins_completed_turn_until_authoritative_exit() {
        let control = RunControl::new(false);
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.observe_runtime_command(&serde_json::json!({"type":"commandExecution","processId":"pty-1","status":"completed","exitCode":null}));
        control.mark_idle();
        let now = Instant::now() + Duration::from_secs(6);
        assert!(!control.try_retire_idle(now, Duration::from_secs(5)));
        // Observational metadata does not clear the outstanding native job.
        control.observe_runtime_command(&serde_json::json!({"type":"mcpToolCall","processId":"pty-1","exitCode":0}));
        assert!(!control.try_retire_idle(now, Duration::from_secs(5)));
        control.observe_runtime_command(&serde_json::json!({"type":"commandExecution","processId":"pty-1","status":"completed","exitCode":0}));
        assert!(control.try_retire_idle(now, Duration::from_secs(5)));
    }

    #[test]
    fn failed_startup_quiescent_idle_recovers_after_prior_tool_work() {
        for tool_work in [false, true] {
            let control = lazy_helper_control();
            control.set_app_server_thread("fixture-thread".into());
            control.set_resume_supported(true);
            control.begin_run().unwrap();
            control.disable_runtime_process_baseline();
            if tool_work { control.mark_tool_work_observed(); }
            control.mark_idle();
            control.send_control("start helper").unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            while crate::process_metrics::retirement_process_tree(control.root_pid().unwrap()).unwrap().len() < 2 && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            let recovered = control.refresh_runtime_process_baseline_while_idle().unwrap();
            let safe = control.retirement_process_tree_is_safe();
            control.cancel(); let _ = control.wait();
            assert!(recovered);
            assert!(safe);
        }
    }

    #[test]
    fn failed_startup_idle_recovery_requires_resumable_owner_and_no_event() {
        let control = lazy_helper_control();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.disable_runtime_process_baseline();
        control.mark_idle();
        control.set_resume_supported(false);
        assert!(!control.refresh_runtime_process_baseline_while_idle().unwrap());
        control.set_resume_supported(true);
        let permit = control.begin_event_processing().unwrap();
        assert!(!control.refresh_runtime_process_baseline_while_idle().unwrap());
        drop(permit);
        assert!(control.refresh_runtime_process_baseline_while_idle().unwrap());
        control.mark_tool_work_observed();
        assert!(!control.refresh_runtime_process_baseline_if_no_tool_work().unwrap());
        control.cancel(); let _ = control.wait();
    }

    #[test]
    fn failed_startup_can_recover_only_from_individually_proved_configuration() {
        let control = lazy_helper_control();
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.mark_idle();
        control.disable_runtime_process_baseline();
        assert_eq!(control.refresh_configured_runtime_infrastructure().unwrap(), 0);
        assert!(!control.retirement_process_tree_is_safe());
        control.extend_runtime_infrastructure_launches_from_config(&serde_json::json!({"config":{}}));
        // The only live process is the owned provider root, so no unrelated
        // helper/background work can be swept into a readiness recovery.
        let recovered = control.refresh_configured_runtime_infrastructure();
        let safe = control.retirement_process_tree_is_safe();
        control.cancel();
        let _ = control.wait();
        assert!(recovered.is_ok());
        assert!(safe);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "explicit read-only audit of supplied live owner PIDs/config; never signals them"]
    fn live_runtime_ownership_audit_read_only() {
        let config: Value = serde_json::from_slice(&std::fs::read(std::env::var("MONITTER_OWNERSHIP_AUDIT_CONFIG").unwrap()).unwrap()).unwrap();
        for root in std::env::var("MONITTER_OWNERSHIP_AUDIT_PIDS").unwrap().split(',').map(|pid| pid.parse::<libc::pid_t>().unwrap()) {
            let current = crate::process_metrics::retirement_process_tree(root).unwrap();
            let root_identity = *current.iter().find(|(pid, _)| *pid == root).unwrap();
            let path = crate::process_metrics::retirement_runtime_path(root, root_identity.1).unwrap().join(":");
            let mut command = Command::new("/bin/cat");
            command.env("PATH", path).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
            isolate_child(&mut command);
            let mut child = command.spawn().unwrap();
            let stdin = child.stdin.take();
            let control = RunControl::new(false);
            control.install(child, stdin).unwrap();
            control.extend_runtime_infrastructure_launches_from_config(&config);
            let configured = control.runtime_infrastructure_launches.lock().unwrap().clone();
            let titles = control.runtime_npm_wrapper_titles.lock().unwrap().clone();
            let mut known = HashSet::from([root_identity]);
            let mut unresolved = Vec::new();
            for &identity in &current {
                if identity == root_identity { continue; }
                let Some(launch) = crate::process_metrics::retirement_launch(identity.0, identity.1) else { unresolved.push((identity.0, "uninspectable".to_string())); continue };
                let parent = current.iter().find(|(pid, _)| *pid == launch.parent_pid).is_some_and(|identity| known.contains(identity));
                let mut argv = launch.arguments.get(1..).unwrap_or_default().to_vec();
                if let Some(script) = argv.first_mut() { if let Ok(path) = std::fs::canonicalize(&*script) { *script = path.to_string_lossy().into_owned(); } }
                let exact = configured.iter().any(|(exe, args)| *exe == launch.executable && *args == argv);
                let npm = titles.iter().any(|(exe, title, bin_args)| *exe == launch.executable && launch.arguments.first() == Some(title) && launch.arguments[1..].iter().all(String::is_empty)
                    && current.iter().any(|&(pid, start)| crate::process_metrics::retirement_launch(pid, start).is_some_and(|child| {
                        if child.parent_pid != identity.0 || child.executable != *exe { return false; }
                        let mut argv = child.arguments.get(1..).unwrap_or_default().to_vec();
                        if let Some(script) = argv.first_mut() { if let Ok(path) = std::fs::canonicalize(&*script) { *script = path.to_string_lossy().into_owned(); } }
                        argv == *bin_args || RunControl::chrome_title_proved(&child, pid, &current, bin_args)
                    })));
                if parent && (exact || npm || control.configured_auxiliary_matches(&launch, identity, root, &current, &configured)) { known.insert(identity); }
                else { unresolved.push((identity.0, std::path::Path::new(&launch.executable).file_name().unwrap_or_default().to_string_lossy().into_owned())); }
            }
            control.cancel(); let _ = control.wait();
            eprintln!("owner={root} verified={} live={} unresolved={unresolved:?}", known.len(), current.len());
            assert!(unresolved.is_empty(), "owner {root} still has unverified live descendants");
        }
    }

    #[test]
    fn embedded_worker_proof_rejects_modified_truncated_or_unrelated_scripts() {
        let directory = std::env::temp_dir().join(format!("monitter-worker-proof-{}", crate::model::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let binary = directory.join("node_repl");
        let script = directory.join("trusted-worker.js");
        let body = format!("// Trusted service host. JSONL on stdout is reserved for the Rust supervisor.\n{}  handleNodeReplMessage(message);\n}});\n", "// fixed native runtime code\n".repeat(200));
        std::fs::write(&binary, format!("native-prefix{body}native-suffix")).unwrap();
        std::fs::write(&script, &body).unwrap();
        let proven = RunControl::embedded_runtime_worker(binary.to_str().unwrap(), script.to_str().unwrap(), "trusted-worker.js");
        std::fs::write(&script, body.replace("fixed native runtime code", "user injected replacement")).unwrap();
        let modified = RunControl::embedded_runtime_worker(binary.to_str().unwrap(), script.to_str().unwrap(), "trusted-worker.js");
        std::fs::write(&script, "fixed native runtime code").unwrap();
        let truncated = RunControl::embedded_runtime_worker(binary.to_str().unwrap(), script.to_str().unwrap(), "trusted-worker.js");
        std::fs::write(&script, &body).unwrap();
        let unrelated = RunControl::embedded_runtime_worker(binary.to_str().unwrap(), script.to_str().unwrap(), "user.js");
        std::fs::remove_dir_all(directory).unwrap();
        assert!(proven); assert!(!modified); assert!(!truncated); assert!(!unrelated);
    }

    #[test]
    fn infrastructure_config_rejects_disabled_or_malformed_launches() {
        let control = RunControl::new(false);
        control.extend_runtime_infrastructure_launches_from_config(&serde_json::json!({"config":{"mcp_servers":{
            "disabled":{"enabled":false,"command":"/usr/bin/true"},
            "malformed":{"command":"/usr/bin/true","args":[7]},
            "http":{"url":"https://example.invalid"},
            "valid":{"command":"/usr/bin/true","args":["--owned-helper"]}
        }}}));
        let launches = control.runtime_infrastructure_launches.lock().unwrap();
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].1, vec!["--owned-helper"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn configured_helper_after_tool_work_is_adopted_but_observation_preserves_idle_clock() {
        let control = lazy_helper_control();
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.mark_idle();
        control.send_control("ready").unwrap();
        thread::sleep(Duration::from_millis(60));
        let root = control.root_pid().unwrap();
        let current = crate::process_metrics::retirement_process_tree(root).unwrap();
        let identity = current.into_iter().find(|(pid, _)| *pid != root).unwrap();
        let launch = crate::process_metrics::retirement_launch(identity.0, identity.1).unwrap();
        // Deliberately wrong argv cannot classify even the right executable.
        control.set_runtime_infrastructure_launches(vec![(launch.executable.clone(), vec!["wrong".into()])]);
        assert_eq!(control.refresh_configured_runtime_infrastructure().unwrap(), 0);
        assert!(!control.retirement_process_tree_is_safe());
        control.set_runtime_infrastructure_launches(vec![(launch.executable, launch.arguments[1..].to_vec())]);
        assert_eq!(control.refresh_configured_runtime_infrastructure().unwrap(), 1);
        assert!(control.retirement_process_tree_is_safe());
        // Repeated process observations/adoption do not reset the idle timer.
        assert_eq!(control.refresh_configured_runtime_infrastructure().unwrap(), 0);
        assert!(control.idle_timeout_elapsed(Instant::now() + Duration::from_secs(6), Duration::from_secs(5)));
        control.cancel();
        let _ = control.wait();
    }

    #[test]
    fn startup_launch_chain_matches_replacement_helpers_but_not_user_work() {
        use crate::process_metrics::RetirementLaunch;
        let launch = |parent_pid, executable: &str, arguments: &[&str]| RetirementLaunch {
            parent_pid, executable: executable.into(),
            arguments: arguments.iter().map(|value| (*value).into()).collect(),
        };
        let initial = HashMap::from([
            (1, launch(0, "/trusted/codex", &["codex", "app-server"])),
            (2, launch(1, "/trusted/node", &["node", "/trusted/mcp.js"])),
            (3, launch(2, "/trusted/node", &["node", "/trusted/worker.js"])),
        ]);
        let templates = initial.keys().filter_map(|&pid| runtime_launch_chain(1, pid, &initial))
            .collect::<HashSet<_>>();
        let later = HashMap::from([
            (1, initial[&1].clone()),
            (20, launch(1, "/trusted/node", &["node", "/trusted/mcp.js"])),
            (30, launch(20, "/trusted/node", &["node", "/trusted/worker.js"])),
            (40, launch(20, "/bin/sh", &["sh", "-c", "background-user-job"])),
            (50, launch(40, "/trusted/node", &["node", "/trusted/worker.js"])),
            (60, launch(20, "/trusted/node", &["node", "/user/server.js"])),
            (70, launch(70, "/trusted/node", &["node", "/trusted/mcp.js"])),
        ]);
        for pid in [20, 30] {
            assert!(templates.contains(&runtime_launch_chain(1, pid, &later).unwrap()));
        }
        for pid in [40, 50, 60] {
            assert!(!templates.contains(&runtime_launch_chain(1, pid, &later).unwrap()));
        }
        assert!(runtime_launch_chain(1, 70, &later).is_none());
    }

    #[test]
    fn idle_tool_runtime_can_adopt_an_exact_startup_helper_chain() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & helper=$!; sleep 0.06; echo ready; read ignored; kill \"$helper\"; wait \"$helper\" 2>/dev/null; sleep 30 & wait"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let control = RunControl::new(false);
        control.install(child, stdin).unwrap();
        control.capture_runtime_process_baseline().unwrap();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.mark_idle();
        control.send_control("ready").unwrap();
        thread::sleep(Duration::from_millis(60));
        assert!(control.refresh_runtime_process_baseline_while_idle().unwrap());
        assert!(control.retirement_process_tree_is_safe());
        let identities = control.runtime_process_baseline.lock().unwrap().clone().unwrap();
        assert!(control.try_retire_idle(Instant::now() + Duration::from_secs(6), Duration::from_secs(5)));
        control.retire_owned().unwrap();
        for (pid, started_at) in identities {
            assert!(!crate::process_metrics::retirement_process_identity_alive(pid, started_at).unwrap());
        }
    }

    #[test]
    fn failed_readiness_nonresumable_owner_stays_unverified() {
        let control = lazy_helper_control();
        control.disable_runtime_process_baseline();
        control.begin_run().unwrap();
        control.mark_idle();
        assert!(!control.refresh_runtime_process_baseline_if_no_tool_work().unwrap());
        assert!(!control.refresh_runtime_process_baseline_while_idle().unwrap());
        assert!(control.capture_runtime_process_baseline().is_err());
        assert!(!control.retirement_process_tree_is_safe());
        control.cancel();
        let _ = control.wait();
    }

    #[test]
    fn no_tool_turn_can_adopt_a_delayed_provider_helper() {
        let control = lazy_helper_control();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_idle();
        control.send_control("ready").unwrap();
        thread::sleep(Duration::from_millis(60));

        assert!(
            control
                .refresh_runtime_process_baseline_while_idle()
                .unwrap()
        );
        assert!(control.retirement_process_tree_is_safe());
        control.cancel();
        let _ = control.wait();
    }

    #[test]
    fn aggressive_idle_refresh_preserves_tracked_background_jobs() {
        let control = lazy_helper_control();
        control.set_resume_supported(true);
        control.begin_run().unwrap();
        control.mark_tool_work_observed();
        control.disable_runtime_process_baseline();
        control.observe_runtime_command(&serde_json::json!({"type":"commandExecution","processId":"live-job","status":"completed","exitCode":null}));
        control.mark_idle();
        assert!(!control.refresh_runtime_process_baseline_while_idle().unwrap());
        assert!(!control.retirement_process_tree_is_safe());
        control.observe_runtime_command_exit(&serde_json::json!({"type":"commandExecution","processId":"live-job","exitCode":0}));
        assert!(control.refresh_runtime_process_baseline_while_idle().unwrap());
        assert!(control.retirement_process_tree_is_safe());
        control.cancel(); let _ = control.wait();
    }

    #[test]
    fn active_turn_cannot_adopt_a_delayed_provider_helper() {
        let control = lazy_helper_control();
        control.begin_run().unwrap();
        control.send_control("ready").unwrap();
        thread::sleep(Duration::from_millis(60));

        assert!(
            !control
                .refresh_runtime_process_baseline_while_idle()
                .unwrap()
        );
        assert!(!control.retirement_process_tree_is_safe());
        control.cancel();
        let _ = control.wait();
    }

    #[test]
    fn tool_work_keeps_a_later_unknown_child_pinned() {
        let control = lazy_helper_control();
        control.send_control("tool").unwrap();
        thread::sleep(Duration::from_millis(60));

        control.mark_tool_work_observed();
        assert!(
            !control
                .refresh_runtime_process_baseline_if_no_tool_work()
                .unwrap()
        );
        assert!(!control.retirement_process_tree_is_safe());
        control.cancel();
        let _ = control.wait();
    }

    #[test]
    fn local_codex_commands_receive_the_task_account_home() {
        let mut scoped = task(None, "");
        scoped.codex_home = Some("/tmp".into());
        let mut local = host("local");
        local.codex_path = "/usr/bin/true".into();
        let command = build_command(&local, &scoped).unwrap();
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == std::ffi::OsStr::new("CODEX_HOME")
                    && (value == Some(std::ffi::OsStr::new("/private/tmp"))
                        || value == Some(std::ffi::OsStr::new("/tmp"))))
        );
    }

    #[test]
    fn selected_codex_home_is_rejected_for_ssh_command() {
        let mut scoped = task(None, "");
        scoped.codex_home = Some("/tmp".into());
        assert!(
            build_command(&host("ssh"), &scoped)
                .unwrap_err()
                .contains("only run on this Mac")
        );
    }

    #[test]
    fn selected_codex_home_is_rejected_for_ssh_app_server() {
        let mut scoped = task(None, "");
        scoped.codex_home = Some("/tmp".into());
        let error = match spawn_codex_app_server(
            &host("ssh"),
            &scoped,
            None,
            &RunControl::new(false),
            None,
        ) {
            Ok(_) => panic!("selected account must be rejected for SSH"),
            Err(error) => error,
        };
        assert!(error.contains("selected local Codex account"));
    }

    #[test]
    fn local_resume_command_keeps_the_task_account_home() {
        let mut scoped = task(Some("thread-1"), "");
        scoped.codex_home = Some("/tmp".into());
        let mut local = host("local");
        local.codex_path = "/usr/bin/true".into();
        let command = resume_command(&local, &scoped, "thread-1").unwrap();
        assert!(
            command.contains("CODEX_HOME='/private/tmp'") || command.contains("CODEX_HOME='/tmp'")
        );
        assert!(command.contains("resume 'thread-1'"));
    }

    #[test]
    fn reads_claude_permission_control_request_without_rewriting_input() {
        let input = serde_json::json!({"command": "git status --short"});
        let frame = serde_json::json!({
            "type": "control_request",
            "request_id": "permission-1",
            "request": {
                "subtype": "can_use_tool",
                "tool_name": "Bash",
                "tool_use_id": "tool-1",
                "input": input,
                "decision_reason": "Command needs approval"
            }
        });
        let parsed = claude_approval(&frame).expect("Claude permission request");
        assert_eq!(parsed.0, "permission-1");
        assert_eq!(parsed.1, "Bash");
        assert_eq!(
            parsed.2,
            serde_json::json!({"command": "git status --short"})
        );
        assert_eq!(parsed.5, "high");
        assert!(parsed.4.contains("Command needs approval"));
    }

    fn host(kind: &str) -> Host {
        Host {
            id: id(),
            name: "test".into(),
            kind: kind.into(),
            address: "mira".into(),
            user: String::new(),
            port: 0,
            identity_file: String::new(),
            default_cwd: "/tmp".into(),
            codex_path: "~/bin/codex'; echo unsafe".into(),
            claude_path: String::new(),
            opencode_path: String::new(),
            hermes_path: String::new(),
        }
    }

    #[test]
    fn quote_cannot_break_remote_argument() {
        assert_eq!(posix_quote("a';rm -rf /"), "'a'\\'';rm -rf /'");
    }

    #[test]
    fn remote_exec_exposes_an_explicit_executables_sibling_runtime() {
        assert_eq!(
            remote_exec(
                "/Users/alex/.nvm/versions/node/v22.17.0/bin/codex",
                ["--version"]
            ),
            "PATH='/Users/alex/.nvm/versions/node/v22.17.0/bin':\"$PATH\"; export PATH; exec '/Users/alex/.nvm/versions/node/v22.17.0/bin/codex' '--version'"
        );
        assert_eq!(
            remote_exec("codex", ["--version"]),
            "exec 'codex' '--version'"
        );
        assert_eq!(
            remote_exec("~/bin/codex'; echo unsafe", ["arg'; echo unsafe"]),
            "PATH=\"$HOME\"/'bin':\"$PATH\"; export PATH; exec \"$HOME\"/'bin/codex'\\''; echo unsafe' 'arg'\\''; echo unsafe'"
        );
    }

    #[test]
    fn remote_command_quotes_every_dynamic_value_and_omits_default_options() {
        let task = task(Some("id'; echo pwned"), "model'; echo pwned");
        let command = build_command(&host("ssh"), &task).unwrap();
        let args: Vec<OsString> = command.get_args().map(OsString::from).collect();
        let rendered = args.last().unwrap().to_string_lossy();
        assert!(rendered.contains("'~/bin/codex'\\''; echo unsafe'"));
        assert!(rendered.contains("'model'\\''; echo pwned'"));
        assert!(rendered.contains("'id'\\''; echo pwned'"));
        assert!(rendered.contains("start_new_session=True"));
        assert!(rendered.contains("os.killpg(process.pid"));
        assert!(!args.iter().any(|arg| arg == "-p"));
        assert!(!rendered.contains("dangerously-bypass"));
    }

    #[test]
    fn local_exec_options_precede_resume_and_clear_parent_ids() {
        let mut host = host("local");
        host.codex_path = std::env::current_exe().unwrap().display().to_string();
        let command = build_command(&host, &task(Some("native"), "gpt-test")).unwrap();
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(args[0], "exec");
        assert!(args.windows(2).any(|pair| pair == ["-s", "read-only"]));
        let resume = args.iter().position(|arg| arg == "resume").unwrap();
        let sandbox = args.iter().position(|arg| arg == "-s").unwrap();
        assert!(sandbox < resume);
        assert_eq!(&args[resume..], ["resume", "--json", "native", "-"]);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "CODEX_THREAD_ID" && value.is_none())
        );
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "CODEX_SESSION_ID" && value.is_none())
        );
    }

    #[test]
    fn yolo_uses_codex_bypass_flag_not_an_invalid_sandbox_value() {
        let mut host = host("local");
        host.codex_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "gpt-test");
        task.sandbox = "yolo".into();
        let args = build_command(&host, &task)
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            args.iter()
                .any(|arg| arg == "--dangerously-bypass-approvals-and-sandbox")
        );
        assert!(!args.windows(2).any(|pair| pair == ["-s", "yolo"]));
        assert!(!args.iter().any(|arg| arg == "-s"));
    }

    #[test]
    fn yolo_bypass_is_preserved_for_ssh_commands() {
        let mut task = task(None, "gpt-test");
        task.sandbox = "yolo".into();
        let command = build_command(&host("ssh"), &task).unwrap();
        let rendered = command.get_args().last().unwrap().to_string_lossy();
        assert!(rendered.contains("--dangerously-bypass-approvals-and-sandbox"));
        assert!(!rendered.contains("-s yolo"));
    }

    #[test]
    fn codex_model_settings_use_invocation_only_effort_and_priority_tier() {
        let mut host = host("local");
        host.codex_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "gpt-test");
        task.model_settings = Some(crate::model::ModelSettings {
            model: "gpt-test".into(),
            reasoning_effort: Some("high".into()),
            fast_mode: Some(true),
        });
        let args = build_command(&host, &task)
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-c", "model_reasoning_effort=\"high\""])
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-c", "service_tier=\"priority\""])
        );
    }

    #[test]
    fn codex_null_fast_override_does_not_set_a_service_tier() {
        let mut host = host("local");
        host.codex_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "gpt-test");
        task.model_settings = Some(crate::model::ModelSettings {
            model: "gpt-test".into(),
            reasoning_effort: None,
            fast_mode: None,
        });
        let args = build_command(&host, &task)
            .unwrap()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(!args.iter().any(|arg| arg.starts_with("service_tier=")));
    }

    #[test]
    fn codex_collaboration_is_scoped_to_the_monitter_server() {
        let args = codex_args(&task(None, ""), Some("http://127.0.0.1:4444/mcp"));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-c", "mcp_servers.monitter.required=true"])
        );
        assert!(args.windows(2).any(|pair| pair
            == [
                "-c",
                "mcp_servers.monitter.default_tools_approval_mode=\"approve\""
            ]));
        assert!(
            args.iter()
                .any(|arg| arg.contains("mcp_servers.monitter.enabled_tools"))
        );
        assert!(args.iter().any(|arg| arg.contains("list_agents")));
        assert!(args.iter().any(|arg| arg.contains("cancel_delegation")));
        assert!(args.iter().any(|arg| arg.contains("install_shared_skill")));
        assert!(args.windows(2).any(|pair| pair
            == [
                "-c",
                "mcp_servers.monitter.tools.install_shared_skill.approval_mode=\"prompt\""
            ]));
        let all_tools = crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        assert!(!claude_tool_names(&all_tools).contains("install_shared_skill"));
        assert!(claude_tool_names(&all_tools).contains("skills_help"));
        assert!(!args.iter().any(|arg| arg.contains("ignore-user-config")));
        assert!(
            args.iter()
                .any(|arg| arg == "mcp_servers.monitter.bearer_token_env_var=\"MONITTER_TOKEN\"")
        );
        assert!(
            args.iter()
                .any(|arg| arg == "mcp_servers.monitter.url=\"http://127.0.0.1:4444/mcp\"")
        );
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("python3") || arg.contains("monitter.command"))
        );
        assert!(!args.iter().any(|arg| arg.contains("not-in-argv")));
    }

    #[test]
    fn codex_jev_decisions_uses_a_separate_server_and_secret_environment_key() {
        let args = codex_args_with_jev(
            &task(None, ""),
            Some("http://127.0.0.1:4444/mcp"),
            Some("http://127.0.0.1:4555/mcp"),
            true,
            &crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect::<Vec<_>>(),
        );
        let joined = args.join(" ");
        assert!(joined.contains("mcp_servers.monitter.url"));
        assert!(joined.contains("mcp_servers.jev_decisions.url"));
        assert!(joined.contains("MONITTER_JEV_DECISIONS_TOKEN"));
        assert!(joined.contains("jev_choose") && joined.contains("jev_assess"));
        assert!(!joined.contains("private-token"));
    }

    #[test]
    fn jev_decisions_guidance_preserves_the_user_request() {
        let request = "Keep this exact request.";
        let guided = with_jev_decisions_guidance(request);
        assert!(guided.contains(crate::jev_decisions_mcp::INSTRUCTIONS));
        assert!(guided.ends_with(request));
    }

    #[test]
    fn local_collaboration_credentials_are_environment_only() {
        let mut host = host("local");
        host.codex_path = std::env::current_exe().unwrap().display().to_string();
        let grant = SessionGrant {
            endpoint: "http://127.0.0.1:4444/mcp".into(),
            token: "not-in-argv".into(),
            enabled_tools: crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect(),
        };
        let command =
            build_command_with_collaboration(&host, &task(None, ""), Some(&grant)).unwrap();
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(!args.iter().any(|arg| arg.contains("not-in-argv")));
        let environment = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect::<Vec<_>>();
        assert!(
            environment
                .iter()
                .any(|(key, value)| key == "MONITTER_TOKEN"
                    && value.as_deref() == Some("not-in-argv"))
        );
        assert!(
            environment
                .iter()
                .any(|(key, value)| key == "MONITTER_ENDPOINT"
                    && value.as_deref() == Some("http://127.0.0.1:4444/mcp"))
        );
    }

    #[test]
    fn monitter_mcp_auto_approval_launch_policy_gates_only_builtin_tools() {
        let mut host = host("local");
        host.claude_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "");
        let grant = SessionGrant {
            endpoint: "http://127.0.0.1:4444/mcp".into(),
            token: "not-in-argv".into(),
            enabled_tools: crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect(),
        };
        for enabled in [true, false] {
            task.provider = "codex".into();
            task.sandbox = "workspace-write".into();
            let args = codex_args_with_jev(&task, Some(&grant.endpoint), None, enabled, &grant.enabled_tools);
            assert!(args.contains(&format!("mcp_servers.monitter.default_tools_approval_mode={:?}",
                if enabled { "approve" } else { "prompt" })));
            assert!(args.contains(&"mcp_servers.monitter.tools.install_shared_skill.approval_mode=\"prompt\"".into()));
            assert!(!args.iter().any(|arg| arg.contains("dangerously")));
            task.provider = "claude".into();
            task.sandbox = "harness-configured".into();
            for config_path in [None, Some(std::path::Path::new("/tmp/fixture-mcp.json"))] {
                let command = build_command_with_jev_options(&host, &task, Some(&grant), None, config_path, enabled).unwrap();
                let args = command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
                assert!(args.contains(&"--mcp-config".into()));
                assert_eq!(args.contains(&"--allowedTools".into()), enabled);
                if enabled {
                    let allowed = args.iter().position(|arg| arg == "--allowedTools").unwrap();
                    assert_eq!(args[allowed + 1], claude_tool_names(&grant.enabled_tools));
                    assert!(!args[allowed + 1].contains("install_shared_skill"));
                }
                assert!(!args.iter().any(|arg| arg.contains("not-in-argv")));
            }
        }
    }

    #[test]
    fn claude_injects_only_inline_monitter_mcp_and_its_tool_allowlist() {
        let mut host = host("local");
        host.claude_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "");
        task.provider = "claude".into();
        task.sandbox = "harness-configured".into();
        let grant = SessionGrant {
            endpoint: "http://127.0.0.1:4444/mcp".into(),
            token: "not-in-argv".into(),
            enabled_tools: crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect(),
        };
        let command = build_command_with_collaboration(&host, &task, Some(&grant)).unwrap();
        let args = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        let mcp = args.iter().position(|arg| arg == "--mcp-config").unwrap();
        assert_eq!(
            args[mcp + 1],
            claude_mcp_config("http://127.0.0.1:4444/mcp")
        );
        let allowed = args.iter().position(|arg| arg == "--allowedTools").unwrap();
        assert_eq!(args[allowed + 1], claude_tool_names(&grant.enabled_tools));
        assert!(!args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert!(!args.iter().any(|arg| arg.contains("not-in-argv")));
    }

    #[test]
    fn claude_jev_config_uses_its_distinct_server_and_environment_token() {
        let server = jev_decisions_claude_mcp_server("http://127.0.0.1:4555/mcp");
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], "http://127.0.0.1:4555/mcp");
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer ${MONITTER_JEV_DECISIONS_TOKEN}"
        );
        assert!(!server.to_string().contains("private-token"));
    }

    #[test]
    fn opencode_uses_inline_config_without_approval_override() {
        let mut host = host("local");
        host.opencode_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "");
        task.provider = "opencode".into();
        task.sandbox = "harness-configured".into();
        let grant = SessionGrant {
            endpoint: "http://127.0.0.1:4444/mcp".into(),
            token: "not-in-argv".into(),
            enabled_tools: crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect(),
        };
        let command = build_command_with_collaboration(&host, &task, Some(&grant)).unwrap();
        let environment = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|value| value.to_string_lossy().into_owned()),
                )
            })
            .collect::<Vec<_>>();
        let expected = merge_opencode_mcp_config(None, "http://127.0.0.1:4444/mcp").unwrap();
        assert!(
            environment
                .iter()
                .any(|(key, value)| key == "OPENCODE_CONFIG_CONTENT"
                    && value.as_deref() == Some(expected.as_str()))
        );
        assert!(
            !environment
                .iter()
                .any(|(key, value)| key == "OPENCODE_CONFIG_CONTENT"
                    && value.as_deref().unwrap_or_default().contains("approval"))
        );
    }

    #[test]
    fn opencode_local_launch_sets_cwd_and_pwd_without_directory_flag() {
        let mut host = host("local");
        host.opencode_path = std::env::current_exe().unwrap().display().to_string();
        let mut task = task(None, "");
        task.provider = "opencode".into();
        task.sandbox = "harness-configured".into();
        task.cwd = "/tmp/project with spaces".into();
        let command = build_command_with_collaboration(&host, &task, None).unwrap();
        assert_eq!(command.get_current_dir(), Some(Path::new(&task.cwd)));
        assert!(command.get_envs().any(|(key, value)|
            key == "PWD" && value == Some(std::ffi::OsStr::new(&task.cwd))));
        assert!(!command.get_args().any(|arg| arg == "--dir"));
    }

    #[test]
    fn opencode_remote_launch_replaces_stale_pwd_with_task_directory() {
        let cwd = fs::canonicalize("/tmp").unwrap();
        let mut child = Command::new("python3")
            .args(["-c", REMOTE_SUPERVISOR, cwd.to_str().unwrap(), "python3", "-c",
                "import os,sys; sys.stdin.buffer.read(); print(os.getcwd()); print(os.environ['PWD'])"])
            .env("PWD", "/stale/desktop/directory")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"MONITTER/1 2\nok").unwrap();
        let mut output = String::new();
        child.stdout.take().unwrap().read_to_string(&mut output).unwrap();
        drop(stdin);
        assert!(child.wait().unwrap().success());
        assert_eq!(output.lines().collect::<Vec<_>>(), [cwd.to_str().unwrap(); 2]);
    }

    #[test]
    fn opencode_inline_config_preserves_existing_settings_and_servers() {
        let existing = r#"{"model":"provider/model","nested":{"keep":true},"mcp":{"context7":{"type":"remote","url":"https://example.test/mcp","enabled":true}}}"#;
        let merged: Value = serde_json::from_str(
            &merge_opencode_mcp_config(Some(existing), "http://127.0.0.1:4444/mcp").unwrap(),
        )
        .unwrap();
        assert_eq!(merged["model"], "provider/model");
        assert_eq!(merged["nested"]["keep"], true);
        assert_eq!(merged["mcp"]["context7"]["url"], "https://example.test/mcp");
        assert_eq!(
            merged["mcp"]["monitter"]["url"],
            "http://127.0.0.1:4444/mcp"
        );
        assert_eq!(merged["mcp"]["monitter"]["type"], "remote");
        assert_eq!(merged["mcp"]["monitter"]["oauth"], false);
        assert_eq!(
            merged["mcp"]["monitter"]["headers"]["Authorization"],
            "Bearer {env:MONITTER_TOKEN}"
        );
        assert!(merge_opencode_mcp_config(Some("not-json"), "helper").is_err());
    }

    #[test]
    fn provider_stderr_ignores_routine_log_levels() {
        assert_eq!(
            provider_stderr_diagnostic(
                "2026-09-11T14:56:46.955384Z WARN codex_rmcp::rmcp_client: shutdown failed"
            ),
            None
        );
        assert_eq!(provider_stderr_diagnostic("DEBUG connection retry"), None);
        assert_eq!(provider_stderr_diagnostic("INFO ready"), None);
    }

    #[test]
    fn provider_stderr_keeps_a_concise_actionable_error() {
        assert_eq!(
            provider_stderr_diagnostic("ERROR authentication failed for configured provider"),
            Some("ERROR authentication failed for configured provider".into())
        );
        assert_eq!(provider_stderr_diagnostic("ordinary progress line"), None);
    }

    #[test]
    fn remote_supervisor_accepts_secret_collaboration_frame_before_prompt() {
        let mut command = Command::new("python3");
        command
            .args([
                "-c",
                REMOTE_SUPERVISOR,
                "/tmp",
                "/bin/sh",
                "-c",
                "printf '%s:%s' \"$MONITTER_ENDPOINT\" \"$MONITTER_TOKEN\"; cat >/dev/null",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let frame =
            serde_json::json!({"endpoint":"http://127.0.0.1:4444/mcp","token":"not-in-argv"})
                .to_string();
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(format!("MONITTER/COLLAB/1 {}\n", frame.len()).as_bytes())
            .unwrap();
        stdin.write_all(frame.as_bytes()).unwrap();
        stdin.write_all(b"MONITTER/1 2\nok").unwrap();
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        drop(stdin);
        let _ = child.wait().unwrap();
        assert_eq!(output, "http://127.0.0.1:4444/mcp:not-in-argv");
    }

    #[test]
    fn hermes_prompt_frame_keeps_multiline_peer_context_intact() {
        let prompt = "Monitter agent: Hermes\n\nPeer context from Rafa:\nYou are a bungleflop!";
        assert_eq!(
            hermes_prompt_frame(prompt),
            format!("MONITTER/HERMES/1 {}\n{prompt}", prompt.len())
        );
    }

    #[test]
    fn remote_supervisor_forwards_hermes_frame_without_an_extra_newline() {
        let prompt = "First line\nPeer context from Rafa:\nYou are a bungleflop!";
        let frame = hermes_prompt_frame(prompt);
        let mut command = Command::new("python3");
        command
            .args([
                "-c",
                REMOTE_SUPERVISOR,
                "/tmp",
                "python3",
                "-c",
                "import sys; sys.stdout.buffer.write(sys.stdin.buffer.read())",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(format!("MONITTER/1 {}\n", frame.len()).as_bytes())
            .unwrap();
        stdin.write_all(frame.as_bytes()).unwrap();
        // Keep the control pipe open: an EOF is intentionally interpreted as
        // cancellation by the remote supervisor. The real runner likewise
        // retains it for cancellation/approval control.
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert_eq!(output, frame);
    }

    #[test]
    fn remote_supervisor_exposes_the_launchers_sibling_runtime() {
        use std::os::unix::fs::PermissionsExt;

        let directory = std::env::temp_dir().join(format!("monitter-remote-runtime-path-{}", id()));
        std::fs::create_dir_all(&directory).unwrap();
        let runtime = directory.join("monitter-node");
        let launcher = directory.join("codex");
        std::fs::write(
            &runtime,
            "#!/bin/sh\ncat >/dev/null\nprintf 'sibling-runtime-found'\n",
        )
        .unwrap();
        std::fs::write(&launcher, "#!/usr/bin/env monitter-node\n").unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).unwrap();

        let mut command = Command::new("python3");
        command
            .args(["-c", REMOTE_SUPERVISOR])
            .arg(&directory)
            .arg(&launcher)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"MONITTER/1 2\nok").unwrap();
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        drop(stdin);
        let result = child.wait_with_output().unwrap();
        let _ = std::fs::remove_dir_all(&directory);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(output, "sibling-runtime-found");
    }

    #[test]
    fn remote_supervisor_merges_remote_opencode_inline_config() {
        let existing = r#"{"model":"remote/model","nested":{"keep":"value"},"mcp":{"existing":{"type":"remote","url":"https://example.test/mcp"}}}"#;
        let mut command = Command::new("python3");
        command
            .args([
                "-c",
                REMOTE_SUPERVISOR,
                "/tmp",
                "/bin/sh",
                "-c",
                "cat >/dev/null; /usr/bin/env",
            ])
            .env("OPENCODE_CONFIG_CONTENT", existing)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let frame = serde_json::json!({
            "endpoint":"http://127.0.0.1:4444/mcp",
            "token":"not-in-argv",
            "opencodeHttp":true,
        })
        .to_string();
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(format!("MONITTER/COLLAB/1 {}\n", frame.len()).as_bytes())
            .unwrap();
        stdin.write_all(frame.as_bytes()).unwrap();
        stdin.write_all(b"MONITTER/1 2\nok").unwrap();
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        drop(stdin);
        assert!(child.wait().unwrap().success());
        let config = output
            .lines()
            .find_map(|line| line.strip_prefix("OPENCODE_CONFIG_CONTENT="))
            .unwrap();
        let merged: Value = serde_json::from_str(config).unwrap();
        assert_eq!(merged["model"], "remote/model");
        assert_eq!(merged["nested"]["keep"], "value");
        assert_eq!(merged["mcp"]["existing"]["url"], "https://example.test/mcp");
        assert_eq!(
            merged["mcp"]["monitter"]["url"],
            "http://127.0.0.1:4444/mcp"
        );
        assert_eq!(merged["mcp"]["monitter"]["type"], "remote");
        assert_eq!(
            merged["mcp"]["monitter"]["headers"]["Authorization"],
            "Bearer {env:MONITTER_TOKEN}"
        );
        assert!(merged["mcp"]["monitter"].get("command").is_none());
    }

    #[test]
    fn parses_outputs_tools_usage_and_nested_errors() {
        let output = parse_codex_event(&serde_json::json!({
            "type":"item.completed",
            "item":{"type":"agent_message","text":"ok"}
        }));
        assert_eq!(output.assistant.as_deref(), Some("ok"));
        assert_eq!(output.event.as_ref().unwrap().0, "output");
        let tool = parse_codex_event(&serde_json::json!({
            "type":"item.completed",
            "item":{"type":"command_execution","command":"pwd","aggregated_output":"/tmp"}
        }));
        assert_eq!(
            tool.event.unwrap(),
            ("tool".into(), "pwd".into(), "/tmp".into())
        );
        let usage = parse_codex_event(&serde_json::json!({
            "type":"turn.completed","usage":{"input_tokens":12,"output_tokens":3}
        }));
        assert_eq!(usage.event.unwrap().0, "usage");
        let failed = parse_codex_event(&serde_json::json!({
            "type":"turn.failed","error":{"message":"capacity"}
        }));
        assert_eq!(failed.event.unwrap().2, "capacity");
    }

    #[test]
    fn normalizes_native_subagent_tool_and_activity_items() {
        let spawned = parse_codex_subagent_updates(
            &serde_json::json!({
                "type":"collabAgentToolCall", "tool":"spawnAgent",
                "senderThreadId":"parent-thread", "receiverThreadIds":["child-thread"],
                "prompt":"check the parser", "model":"gpt-5.6-luna", "reasoningEffort":"medium",
                "agentsStates":{"child-thread":{"status":"pendingInit","message":null}}
            }),
            "parent-task",
        );
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].id, "codex:child-thread");
        assert_eq!(
            spawned[0].parent_thread_id.as_deref(),
            Some("parent-thread")
        );
        assert_eq!(spawned[0].status.as_deref(), Some("queued"));
        assert_eq!(spawned[0].prompt.as_deref(), Some("check the parser"));
        assert_eq!(spawned[0].model.as_deref(), Some("gpt-5.6-luna"));

        let completed = parse_codex_subagent_updates(
            &serde_json::json!({
                "type":"collabAgentToolCall", "tool":"wait",
                "receiverThreadIds":["child-thread"],
                "agentsStates":{"child-thread":{"status":"completed","message":"done"}}
            }),
            "parent-task",
        );
        assert_eq!(completed[0].status.as_deref(), Some("completed"));
        assert_eq!(completed[0].result.as_deref(), Some("done"));

        let activity = parse_codex_subagent_updates(
            &serde_json::json!({
                "type":"subAgentActivity", "agentThreadId":"child-thread",
                "agentPath":"/root/check", "kind":"interacted"
            }),
            "parent-task",
        );
        assert_eq!(activity[0].agent_path.as_deref(), Some("/root/check"));
        assert_eq!(activity[0].status.as_deref(), Some("running"));
    }

    #[test]
    fn normalizes_acp_subagent_spawn_and_terminal_state() {
        let spawned = parse_acp_subagent_updates(
            &serde_json::json!({
                "sessionUpdate":"subagent_spawned", "subagentSessionId":"child-session",
                "name":"math-helper", "task":"Compute 127 x 43 + 58",
                "model":"gpt-5.6", "reasoningEffort":"medium"
            }),
            "parent-task",
        );
        assert_eq!(spawned.len(), 1);
        assert_eq!(spawned[0].id, "acp:child-session");
        assert_eq!(spawned[0].source, "acp");
        assert_eq!(spawned[0].agent_thread_id.as_deref(), Some("child-session"));
        assert_eq!(spawned[0].agent_path.as_deref(), Some("math-helper"));
        assert_eq!(spawned[0].prompt.as_deref(), Some("Compute 127 x 43 + 58"));
        assert_eq!(spawned[0].status.as_deref(), Some("running"));
        assert_eq!(spawned[0].model.as_deref(), Some("gpt-5.6"));
        assert_eq!(spawned[0].reasoning_effort.as_deref(), Some("medium"));

        let completed = parse_acp_subagent_updates(
            &serde_json::json!({
                "sessionUpdate":"subagent_state_update", "subagentSessionId":"child-session",
                "state":"completed", "detail":"Checked the calculation"
            }),
            "parent-task",
        );
        assert_eq!(completed[0].status.as_deref(), Some("completed"));
        assert_eq!(completed[0].error, None);
        assert_eq!(
            completed[0].result.as_deref(),
            Some("Checked the calculation")
        );

        let failed = parse_acp_subagent_updates(
            &serde_json::json!({
                "sessionUpdate":"subagent_state_update", "subagentSessionId":"child-session",
                "state":"failed"
            }),
            "parent-task",
        );
        assert_eq!(failed[0].status.as_deref(), Some("error"));
        assert!(failed[0].error.is_some());

        assert!(
            parse_acp_subagent_updates(
                &serde_json::json!({"sessionUpdate":"tool_call", "toolCallId":"x"}),
                "parent-task"
            )
            .is_empty()
        );
    }

    #[test]
    fn computer_mcp_items_emit_separate_lifecycle_metadata() {
        let events = parse_events(
            "codex",
            &serde_json::json!({
                "type":"item.started", "thread_id":"thread-1", "item":{
                    "id":"item-1", "type":"mcp_tool_call", "server":"computer-use", "tool":"computer_use", "arguments":{"action":"click"}
                }
            }),
        );
        assert_eq!(events.len(), 2);
        let computer = events
            .iter()
            .find(|event| event.event.as_ref().map(|item| item.0.as_str()) == Some("computer"))
            .unwrap();
        let detail: Value = serde_json::from_str(&computer.event.as_ref().unwrap().2).unwrap();
        assert_eq!(detail["id"], "item-1");
        assert_eq!(detail["phase"], "started");
        assert_eq!(detail["tool"], "computer_use");
    }

    #[test]
    fn only_agent_items_become_output() {
        assert!(
            parse_codex_event(&serde_json::json!({
                "type":"item.completed","item":{"type":"user_message","text":"no"}
            }))
            .assistant
            .is_none()
        );
    }

    #[test]
    fn cua_result_image_is_a_generated_computer_image_event() {
        let parsed = parse_codex_event(&serde_json::json!({
            "type":"item.completed", "thread_id":"session-1", "item":{
                "type":"McpToolCall", "server":"cua_repl", "tool":"js",
                "result":{"content":[{"type":"image","data":"/9j/2Q=="}]}
            }
        }));
        assert_eq!(parsed.native_session_id.as_deref(), Some("session-1"));
        assert_eq!(parsed.event.unwrap().0, "computer_image");
    }

    #[test]
    fn cancellation_terminates_the_owned_process_group() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30"]);
        isolate_child(&mut command);
        let child = command.spawn().unwrap();
        let control = RunControl::new(false);
        control.install(child, None).unwrap();
        let started = Instant::now();
        control.cancel();
        let status = control.wait().unwrap();
        assert!(!status.success());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn remote_supervisor_kills_its_exact_child_group_on_control_eof() {
        let mut command = Command::new("python3");
        command
            .args([
                "-c",
                REMOTE_SUPERVISOR,
                "/tmp",
                "/bin/sh",
                "-c",
                "cat >/dev/null; sleep 30",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        isolate_child(&mut command);
        let mut child = command.spawn().unwrap();
        let prompt = b"safe prompt";
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(format!("MONITTER/1 {}\n", prompt.len()).as_bytes())
            .unwrap();
        stdin.write_all(prompt).unwrap();
        stdin.flush().unwrap();
        let control = RunControl::new(true);
        control.install(child, Some(stdin)).unwrap();
        let started = Instant::now();
        control.cancel();
        let status = control.wait().unwrap();
        assert!(!status.success());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    fn fake_opencode(script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("monitter-opencode-export-{}", id()));
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[test]
    fn collaboration_tunnel_reports_host_key_failure() {
        let shim = fake_opencode("printf '%s\\n' 'Host key verification failed.' >&2; exit 255");
        let host = host("ssh");
        let _ssh = override_ssh_for_test(&host.id, &shim);
        let error = prepare_remote_collaboration(
            &host,
            "http://127.0.0.1:1234/mcp",
            &RunControl::new(false),
        )
        .err()
        .expect("SSH failure must be visible");
        assert!(error.contains("Host key verification failed"), "{error}");
        let _ = std::fs::remove_file(shim);
    }

    #[test]
    fn collaboration_tunnel_cancellation_is_bounded() {
        let shim = fake_opencode("sleep 30");
        let host = host("ssh");
        let _ssh = override_ssh_for_test(&host.id, &shim);
        let control = RunControl::new(false);
        let started = Instant::now();
        let error = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(75));
                control.cancelled.store(true, Ordering::SeqCst);
            });
            prepare_remote_collaboration(&host, "http://127.0.0.1:1234/mcp", &control)
                .err()
                .expect("cancelled tunnel must fail")
        });
        assert!(error.contains("cancelled"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_file(shim);
    }

    #[test]
    fn collaboration_tunnel_guard_closes_on_early_failure() {
        let shim = fake_opencode(
            "echo 'Allocated port 45123 for remote forward to 127.0.0.1 port 1' >&2; sleep 30",
        );
        let host = host("ssh");
        let _ssh = override_ssh_for_test(&host.id, &shim);
        let remote = prepare_remote_collaboration(
            &host,
            "http://127.0.0.1:1234/mcp",
            &RunControl::new(false),
        )
        .unwrap();
        assert_eq!(remote.endpoint, "http://127.0.0.1:45123/mcp");
        let pid = remote.tunnel.as_ref().unwrap().id();
        drop(remote);
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
        let _ = std::fs::remove_file(shim);
    }

    #[test]
    #[ignore = "requires MONITTER_TEST_SSH_HOST and an existing trusted SSH login with curl"]
    fn http_mcp_over_real_ssh_tunnel() {
        let mut host = host("ssh");
        host.address = std::env::var("MONITTER_TEST_SSH_HOST").expect("set trusted SSH host alias");
        host.user.clear();
        host.identity_file.clear();
        host.port = 0;
        let broker = crate::collaboration_transport::Broker::start(Arc::new(|task, tool, _| {
            Ok(serde_json::json!({"caller":task,"tool":tool}))
        }))
        .unwrap();
        let grant = broker.session("ssh-proof", crate::collaboration_mcp::tool_names().iter().map(|name| (*name).to_string()).collect());
        let control = RunControl::new(false);
        let remote = prepare_remote_collaboration(&host, &grant.endpoint, &control).unwrap();
        let endpoint = remote.endpoint.clone();
        let pid = remote.tunnel.as_ref().unwrap().id();
        attach_remote_collaboration(remote, &control);
        let request = |body: Value| {
            let mut command = ssh_command(&host);
            add_ssh_options(&mut command, &host);
            command.arg(ssh_target(&host).unwrap()).arg(format!(
                "curl --silent --show-error --max-time 10 --header @- --header 'Content-Type: application/json' --header 'Accept: application/json, text/event-stream' --data-binary {} {} --write-out '\\n%{{http_code}}'",
                posix_quote(&body.to_string()), posix_quote(&endpoint),
            )).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = command.spawn().unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(format!("Authorization: Bearer {}\n", grant.token).as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "SSH curl failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        let initialized = request(
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"ssh-proof","version":"1"}}}),
        );
        assert!(initialized.ends_with("\n200"), "{initialized}");
        assert!(initialized.contains("monitter-collaboration"));
        let result = request(
            serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_agents","arguments":{}}}),
        );
        assert!(
            result.ends_with("\n200") && result.contains("ssh-proof"),
            "{result}"
        );
        broker.revoke(&grant.token);
        assert!(
            request(serde_json::json!({"jsonrpc":"2.0","id":3,"method":"ping"})).ends_with("\n401")
        );
        control.cleanup_auxiliary();
        assert_eq!(unsafe { libc::kill(pid as i32, 0) }, -1);
    }

    fn opencode_task(session: &str) -> Task {
        let mut value = task(Some(session), "");
        value.provider = "opencode".into();
        value.sandbox = "harness-configured".into();
        value.cwd = "/tmp".into();
        value
    }

    #[test]
    fn opencode_export_restores_only_matching_absolute_session_directory() {
        let executable = fake_opencode(
            "printf '%s\\n' '{\"info\":{\"id\":\"ses_123\",\"directory\":\"/original/project\"},\"messages\":[]}'",
        );
        let mut local = host("local");
        local.opencode_path = executable.display().to_string();
        let control = RunControl::new(false);
        let result = opencode_export_directory_with_timeout(
            &local,
            &opencode_task("ses_123"),
            "ses_123",
            &control,
            Duration::from_secs(1),
        );
        assert_eq!(result.unwrap(), "/original/project");
        let _ = std::fs::remove_file(executable);
    }

    #[test]
    fn opencode_export_accepts_the_cli_banner_before_metadata() {
        let executable = fake_opencode(
            "printf '%s\\n%s\\n' 'Exporting session: ses_123' '{\"info\":{\"id\":\"ses_123\",\"directory\":\"/original/project\"},\"messages\":[]}'",
        );
        let mut local = host("local");
        local.opencode_path = executable.display().to_string();
        let control = RunControl::new(false);
        let result = opencode_export_directory_with_timeout(
            &local,
            &opencode_task("ses_123"),
            "ses_123",
            &control,
            Duration::from_secs(3),
        );
        assert_eq!(result.unwrap(), "/original/project");
        let _ = std::fs::remove_file(executable);
    }

    #[test]
    fn opencode_export_rejects_mismatched_or_relative_metadata() {
        for payload in [
            "{\"info\":{\"id\":\"other\",\"directory\":\"/original/project\"},\"messages\":[]}",
            "{\"info\":{\"id\":\"ses_123\",\"directory\":\"relative\"},\"messages\":[]}",
        ] {
            let executable = fake_opencode(&format!("printf '%s\\n' '{}'", payload));
            let mut local = host("local");
            local.opencode_path = executable.display().to_string();
            let control = RunControl::new(false);
            assert!(
                opencode_export_directory_with_timeout(
                    &local,
                    &opencode_task("ses_123"),
                    "ses_123",
                    &control,
                    Duration::from_secs(1)
                )
                .is_err()
            );
            let _ = std::fs::remove_file(executable);
        }
    }

    #[test]
    fn opencode_export_is_bounded() {
        let executable = fake_opencode("sleep 30");
        let mut local = host("local");
        local.opencode_path = executable.display().to_string();
        let control = RunControl::new(false);
        let started = Instant::now();
        let result = opencode_export_directory_with_timeout(
            &local,
            &opencode_task("ses_123"),
            "ses_123",
            &control,
            Duration::from_millis(100),
        );
        assert!(result.unwrap_err().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_file(executable);
    }

    #[test]
    fn acp_slash_catalog_is_validated_and_replaced_as_a_snapshot() {
        let control = RunControl::new(false);
        control
            .replace_acp_slash_commands(&serde_json::json!([
                {"name":"search","description":"Search the workspace","input":{"hint":"query"}},
                {"name":"usage","description":"Show provider usage"}
            ]))
            .unwrap();
        let commands = control.acp_slash_commands();
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].name, "search");
        assert_eq!(commands[0].input_hint.as_deref(), Some("query"));
        assert!(
            commands
                .iter()
                .all(|item| item.source == "acp" && item.provider == "acp")
        );

        control
            .replace_acp_slash_commands(&serde_json::json!([
                {"name":"fresh","description":"Replacement command"}
            ]))
            .unwrap();
        assert_eq!(control.acp_slash_commands()[0].name, "fresh");
        assert_eq!(control.acp_slash_commands().len(), 1);
    }

    #[test]
    fn acp_slash_catalog_rejects_unsafe_or_ambiguous_names() {
        let control = RunControl::new(false);
        for commands in [
            serde_json::json!([{"name":"/usage","description":"bad"}]),
            serde_json::json!([{"name":"tmp/path","description":"bad"}]),
            serde_json::json!([
                {"name":"Usage","description":"one"},
                {"name":"usage","description":"two"}
            ]),
        ] {
            assert!(control.replace_acp_slash_commands(&commands).is_err());
        }
        assert!(control.acp_slash_commands().is_empty());
    }

    #[test]
    fn acp_slash_catalog_accepts_bounded_hierarchical_names_and_descriptions() {
        let control = RunControl::new(false);
        let long_description = "x".repeat(1436);
        control
            .replace_acp_slash_commands(&serde_json::json!([
                {"name":"memory show","description":long_description}
            ]))
            .unwrap();
        assert_eq!(control.acp_slash_commands()[0].name, "memory show");

        assert!(
            control
                .replace_acp_slash_commands(&serde_json::json!([
                    {"name":"memory show","description":"x".repeat(2049)}
                ]))
                .is_err()
        );
    }

    #[test]
    fn codex_native_slash_frames_use_protocol_operations_not_prompt_text() {
        let compact =
            codex_native_turn_frame("thread-1", 40, NativeTurnCommand::Compact, "").unwrap();
        assert_eq!(compact["method"], "thread/compact/start");
        assert_eq!(
            compact["params"],
            serde_json::json!({"threadId":"thread-1"})
        );
        assert!(
            codex_native_turn_frame("thread-1", 41, NativeTurnCommand::Compact, "extra").is_err()
        );

        let review =
            codex_native_turn_frame("thread-1", 42, NativeTurnCommand::Review, " focus on auth ")
                .unwrap();
        assert_eq!(review["method"], "review/start");
        assert_eq!(review["params"]["delivery"], "inline");
        assert_eq!(
            review["params"]["target"],
            serde_json::json!({
                "type":"custom", "instructions":"focus on auth"
            })
        );
    }

    #[test]
    fn ssh_app_server_bootstrap_has_bounded_full_duplex_cleanup_guards() {
        // Keep the protocol guarantees reviewable without exposing the remote
        // helper as a shell file. End-to-end SSH fixtures exercise the same
        // source through the host-scoped executable override.
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("limited_line(256)"));
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("os.read(sys.stdin.fileno(), 8192)"));
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("stderr=subprocess.PIPE"));
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("__MONITTER_APP_SERVER_CWD__"));
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("signal.SIGHUP"));
        assert!(REMOTE_APP_SERVER_BOOTSTRAP.contains("os.killpg(process.pid"));
        assert!(!REMOTE_APP_SERVER_BOOTSTRAP.contains("REMOTE_SUPERVISOR"));
    }

    #[test]
    fn ssh_bootstrap_forwards_fragmented_jsonl_without_waiting_for_a_full_buffer() {
        let (mut child, _scratch) = bootstrap_fixture(false);
        let diagnostics = bootstrap_ready(&mut child);
        let stdout = child.stdout.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(b"{\"method\":").unwrap();
        stdin.flush().unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(120)).is_err());
        stdin.write_all(b"\"ping\"}\n").unwrap();
        stdin.flush().unwrap();
        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap(),
            "{\"method\":\"ping\"}\n"
        );
        drop(child.stdin.take());
        bootstrap_exited(&mut child, diagnostics, None);
    }

    #[test]
    fn ssh_bootstrap_eof_reaps_descendants_after_the_leader_exits() {
        let (mut child, scratch) = bootstrap_fixture(true);
        let diagnostics = bootstrap_ready(&mut child);
        let pid = fixture_grandchild(&scratch);
        child.stdin.as_mut().unwrap().write_all(b"{}\n").unwrap();
        child.stdin.as_mut().unwrap().flush().unwrap();
        drop(child.stdin.take());
        bootstrap_exited(&mut child, diagnostics, Some(0));
        assert_pid_gone(pid);
    }

    #[test]
    fn ssh_bootstrap_sighup_reaps_resistant_descendants() {
        let (mut child, scratch) = bootstrap_fixture(false);
        let diagnostics = bootstrap_ready(&mut child);
        let pid = fixture_grandchild(&scratch);
        assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGHUP) }, 0);
        bootstrap_exited(&mut child, diagnostics, Some(128 + libc::SIGHUP));
        assert_pid_gone(pid);
    }

    #[test]
    fn ssh_bootstrap_child_exit_with_open_stdin_does_not_abort_python() {
        let (mut child, scratch) = bootstrap_fixture(true);
        let diagnostics = bootstrap_ready(&mut child);
        let pid = fixture_grandchild(&scratch);
        child.stdin.as_mut().unwrap().write_all(b"{}\n").unwrap();
        // Deliberately retain the pipe while the child exits. The reader must
        // stop without waiting for EOF or holding a buffered lock at shutdown.
        bootstrap_exited(&mut child, diagnostics, Some(0));
        assert_pid_gone(pid);
    }

    #[test]
    fn ssh_bootstrap_preserves_protocol_bytes_pipelined_after_bootstrap() {
        let (mut child, scratch) = bootstrap_fixture(true);
        let input = "{\"text\":\"ping 🦘\"}\n";
        let diagnostics = bootstrap_ready_with_input(&mut child, input.as_bytes());
        let pid = fixture_grandchild(&scratch);
        bootstrap_exited(&mut child, diagnostics, Some(0));
        let mut output = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        assert_eq!(output, input);
        assert_pid_gone(pid);
    }

    #[test]
    fn read_provider_line_enforces_limit_drains_oversized_and_preserves_subsequent_lines() {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"12345678\n"); // exact limit with LF
        payload.extend_from_slice(b"abcdefgh\r\n"); // exact limit with CRLF
        payload.extend_from_slice(b"123456789\n"); // limit + 1
        payload.extend_from_slice(&vec![b'x'; 256]); // multi-chunk oversized line
        payload.push(b'\n');
        payload.extend_from_slice(&[0xff, 0xfe, b'\n']); // non-UTF-8 within limit
        payload.extend_from_slice(b"after\n"); // next valid line must survive
        payload.extend_from_slice(b"tail"); // final line without trailing LF

        // Small buffer capacity forces multi-refill draining across oversized data.
        let mut reader = BufReader::with_capacity(8, std::io::Cursor::new(payload));
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Line("12345678".into()))
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Line("abcdefgh".into()))
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Oversized { limit: 8 })
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Oversized { limit: 8 })
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::NonUtf8)
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Line("after".into()))
        );
        assert_eq!(
            read_provider_line(&mut reader, 8).unwrap(),
            Some(ProviderLine::Line("tail".into()))
        );
        assert_eq!(read_provider_line(&mut reader, 8).unwrap(), None);

        // Oversized line at EOF without any trailing newline must still drain cleanly.
        let mut no_newline = BufReader::with_capacity(4, std::io::Cursor::new(vec![b'z'; 64]));
        assert_eq!(
            read_provider_line(&mut no_newline, 8).unwrap(),
            Some(ProviderLine::Oversized { limit: 8 })
        );
        assert_eq!(read_provider_line(&mut no_newline, 8).unwrap(), None);

        // Error previews stay bounded and respect UTF-8 character boundaries.
        assert_eq!(provider_error_preview("short"), "short");
        let giant = "🦀".repeat(PROVIDER_ERROR_PREVIEW_MAX);
        let preview = provider_error_preview(&giant);
        assert!(preview.len() < PROVIDER_ERROR_PREVIEW_MAX + 64);
        assert!(preview.contains(&format!("({} bytes total)", giant.len())));
    }

    #[test]
    fn provider_approval_exit_wakes_waiter_promptly_without_setting_cancelled() {
        let scratch = BootstrapScratch(
            std::env::temp_dir().join(format!("monitter-approval-exit-{}", crate::id())),
        );
        let service = Service::open(None, scratch.0.clone()).unwrap();
        service
            .mutate(None, |snapshot| {
                snapshot.agents[0].provider = "claude".into();
                snapshot.agents[0].sandbox = "harness-configured".into();
                Ok(())
            })
            .unwrap();
        let agent = service.snapshot().unwrap().agents[0].id.clone();
        let task = service
            .create_task(crate::model::CreateTaskInput {
                agent_id: agent,
                title: "Approval exit fixture".into(),
                native_session_id: None,
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap();
        let request = service
            .create_approval_request(CreateApprovalRequest {
                task_id: task.id.clone(),
                provider: "claude".into(),
                run_id: "req-1".into(),
                tool: "Bash".into(),
                summary: "Run command".into(),
                detail: "ls".into(),
                risk: "low".into(),
                raw_input: None,
            })
            .unwrap();

        let control = RunControl::new(false);
        let approval_exit = Arc::new(ProviderApprovalExit::default());
        let (done_tx, done_rx) = mpsc::channel();
        let waiter_thread = {
            let service = service.clone();
            let control = control.clone();
            let approval_exit = approval_exit.clone();
            let request_id = request.id.clone();
            thread::spawn(move || {
                let result = approval_exit.wait(&service, &control, &request_id);
                let _ = done_tx.send(result);
            })
        };

        // Wait until the waiter has subscribed in `service.approval_waiters`.
        let subscribe_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < subscribe_deadline {
            if service
                .approval_waiters
                .lock()
                .unwrap()
                .contains_key(&request.id)
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            service
                .approval_waiters
                .lock()
                .unwrap()
                .contains_key(&request.id),
            "approval waiter did not register in time"
        );

        let wake_start = Instant::now();
        approval_exit.signal_exit(&service);
        let result = done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("approval waiter deadlocked after signal_exit");
        let wake_elapsed = wake_start.elapsed();
        waiter_thread.join().unwrap();

        assert!(result.is_err());
        assert!(
            wake_elapsed < Duration::from_millis(200),
            "approval waiter took {:?}; expected immediate wake via expiration notification",
            wake_elapsed
        );
        assert!(!control.is_cancelled());
        assert!(approval_exit.has_exited());
        let stored = service
            .snapshot()
            .unwrap()
            .approval_requests
            .into_iter()
            .find(|item| item.id == request.id)
            .unwrap();
        assert_eq!(stored.status, "expired");

        // A second approval request arriving after process exit must fail
        // immediately without blocking or flipping `cancelled`.
        let late_request = service
            .create_approval_request(CreateApprovalRequest {
                task_id: task.id.clone(),
                provider: "claude".into(),
                run_id: "req-2".into(),
                tool: "Bash".into(),
                summary: "Late command".into(),
                detail: "pwd".into(),
                risk: "low".into(),
                raw_input: None,
            })
            .unwrap();
        let late_result = approval_exit.wait(&service, &control, &late_request.id);
        assert!(late_result.is_err());
        assert!(!control.is_cancelled());
        let late_stored = service
            .snapshot()
            .unwrap()
            .approval_requests
            .into_iter()
            .find(|item| item.id == late_request.id)
            .unwrap();
        assert_eq!(late_stored.status, "expired");
    }
}
