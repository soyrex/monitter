//! Model discovery through Claude Code's SDK initialization handshake.
//! No user message, model request, or tool permission is ever sent.
use super::send;
use crate::{
    model::{CatalogModel, Host, ModelCatalog, ModelCatalogCurrent, ReasoningEffortOption},
    runner::resolve_local_provider,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const REQUEST_ID: &str = "monitter-models-1";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LINE: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 4 * MAX_LINE;
const MAX_MODELS: usize = 256;
// Keep catalog choices aligned with Claude's CLI help and launch whitelist.
const CLI_EFFORT_LEVELS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const ARGS: &[&str] = &[
    "--print",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--safe-mode",
    "--tools",
    "",
    "--strict-mcp-config",
    "--mcp-config",
    "{\"mcpServers\":{}}",
];

pub(crate) fn read_claude_catalog(host: &Host, cwd: &str) -> Result<ModelCatalog, String> {
    let mut child = command(host, cwd)?.spawn().map_err(|_| {
        "Could not start Claude Code for model lookup. Check the configured Claude executable."
            .to_string()
    })?;
    let result = read_from_child(&mut child, TIMEOUT);
    stop_child(&mut child);
    result
}

fn command(host: &Host, cwd: &str) -> Result<Command, String> {
    let mut command = match host.kind.as_str() {
        "local" => {
            let mut command = Command::new(resolve_local_provider("claude", &host.claude_path)?);
            command.current_dir(cwd).args(ARGS);
            // A model picker may itself be opened by a Claude-launched client.
            command.env_remove("CLAUDECODE");
            command
        }
        _ => return Err("Claude model discovery requires a local desktop host, matching native Claude sessions.".into()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(command)
}

// Keep the child unreaped until the final group kill. Its PID cannot be reused
// during the grace period, even if the direct launcher exits before a helper.
fn stop_child(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        let group = -(child.id() as i32);
        let _ = libc::kill(group, libc::SIGTERM);
        thread::sleep(Duration::from_millis(100));
        let _ = libc::kill(group, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn read_from_child(child: &mut Child, timeout: Duration) -> Result<ModelCatalog, String> {
    let deadline = Instant::now() + timeout;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("Could not open Claude model lookup input.")?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Could not open Claude model lookup output.")?;
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut total = 0;
        loop {
            let mut line = Vec::new();
            let count = match (&mut reader)
                .take((MAX_LINE + 1) as u64)
                .read_until(b'\n', &mut line)
            {
                Ok(0) => break,
                Ok(count) => count,
                Err(_) => {
                    let _ = tx.send(Err("Could not read Claude model lookup output.".to_string()));
                    break;
                }
            };
            total += count;
            if count > MAX_LINE || total > MAX_OUTPUT {
                let _ = tx.send(Err(
                    "Claude model lookup exceeded its output limit.".to_string()
                ));
                break;
            }
            // Suppress raw output: initialization also carries private account metadata.
            let value = serde_json::from_slice::<Value>(&line)
                .map_err(|_| "Claude returned invalid JSON during model lookup.".to_string());
            let failed = value.is_err();
            if tx.send(value).is_err() || failed {
                break;
            }
        }
    });
    send(
        &mut stdin,
        json!({
            "type":"control_request", "request_id":REQUEST_ID,
            "request":{"subtype":"initialize"},
        }),
    )?;
    loop {
        let left = deadline.checked_duration_since(Instant::now()).ok_or(
            "Claude model lookup timed out. Check Claude Code's sign-in and try refreshing.",
        )?;
        let value = rx.recv_timeout(left)
            .map_err(|_| "Claude model lookup ended or timed out before initialization. Update Claude Code and check its sign-in.".to_string())??;
        if value.get("type").and_then(Value::as_str) == Some("control_request") {
            return Err(
                "Claude requested interaction during model lookup; no prompt or tool was run."
                    .into(),
            );
        }
        if let Some(result) = initialization(&value) {
            return result;
        }
    }
}

fn initialization(value: &Value) -> Option<Result<ModelCatalog, String>> {
    if value.get("type")?.as_str()? != "control_response" {
        return None;
    }
    let response = value.get("response")?;
    if response.get("request_id")?.as_str()? != REQUEST_ID {
        return None;
    }
    Some(
        if response.get("subtype").and_then(Value::as_str) != Some("success") {
            // Provider error strings can contain credentials, account names or paths.
            Err("Claude Code could not initialize its model catalog. Check its sign-in and configuration.".into())
        } else {
            parse_catalog(&response["response"])
        },
    )
}

fn parse_catalog(value: &Value) -> Result<ModelCatalog, String> {
    let rows = value.get("models").and_then(Value::as_array).ok_or(
        "Claude initialization did not advertise models. Update Claude Code and try refreshing.",
    )?;
    if rows.len() > MAX_MODELS {
        return Err("Claude advertised too many models.".into());
    }
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for row in rows {
        let id = row
            .get("value")
            .and_then(Value::as_str)
            .filter(|id| {
                !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
            })
            .ok_or("Claude advertised an invalid model identifier.")?;
        if !seen.insert(id) {
            continue;
        }
        let name = row
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let description = row
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if name.len() > 1024 || description.len() > 16 * 1024 {
            return Err("Claude advertised oversized model metadata.".into());
        }
        // Respect an explicit unsupported flag, filter advertised levels through
        // the CLI whitelist, and provide that whitelist when metadata is absent.
        let reasoning_efforts = if row.get("supportsEffort").and_then(Value::as_bool) == Some(false)
        {
            Vec::new()
        } else if let Some(levels) = row.get("supportedEffortLevels").and_then(Value::as_array) {
            let mut seen_levels = HashSet::new();
            levels
                .iter()
                .filter_map(Value::as_str)
                .filter(|level| CLI_EFFORT_LEVELS.contains(level) && seen_levels.insert(*level))
                .map(|level| ReasoningEffortOption {
                    id: level.into(),
                    description: String::new(),
                })
                .collect::<Vec<_>>()
        } else {
            CLI_EFFORT_LEVELS
                .iter()
                .map(|level| ReasoningEffortOption {
                    id: (*level).into(),
                    description: String::new(),
                })
                .collect()
        };
        let default_effort = row
            .get("defaultEffort")
            .and_then(Value::as_str)
            .filter(|default| reasoning_efforts.iter().any(|effort| effort.id == *default))
            .map(str::to_owned);
        models.push(CatalogModel {
            // Preserve aliases and provider ordering; resolvedModel is not the selection value.
            id: id.into(),
            name: name.into(),
            description: description.into(),
            reasoning_efforts,
            default_effort,
            supports_fast: false,
            fast_description: None,
        });
    }
    if models.is_empty() {
        return Err(
            "Claude Code advertised no models. Check its sign-in and model configuration.".into(),
        );
    }
    Ok(ModelCatalog {
        models,
        // The handshake does not report a selected model. The service overlays
        // the agent/task's saved settings; do not invent a default from row order.
        current: ModelCatalogCurrent {
            model: String::new(),
            reasoning_effort: None,
            fast_mode: None,
        },
        source: "claude initialize".into(),
        warning: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(payload: Value) -> Value {
        json!({"type":"control_response","response":{
            "subtype":"success","request_id":REQUEST_ID,"response":payload,
        }})
    }

    #[test]
    fn claude_catalog_preserves_aliases_order_and_only_supported_adapter_controls() {
        let result = initialization(&frame(json!({"models":[
            {"value":"sonnet", "resolvedModel":"claude-sonnet-test", "displayName":"Sonnet", "description":"Balanced", "supportsEffort":true, "supportedEffortLevels":["high", "low", "unrecognized"], "defaultEffort":"high", "supportsFastMode":true},
            {"value":"claude-sonnet-test", "displayName":"Exact"},
            {"value":"sonnet", "displayName":"Duplicate"},
        ],"account":{"email":"private@example.test"}}))).unwrap().unwrap();
        assert_eq!(
            result
                .models
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            vec!["sonnet", "claude-sonnet-test"]
        );
        assert_eq!(result.models[0].name, "Sonnet");
        assert_eq!(result.models[0].description, "Balanced");
        assert!(result.current.model.is_empty());
        assert_eq!(
            result.models[0]
                .reasoning_efforts
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["high", "low"]
        );
        assert_eq!(result.models[0].default_effort.as_deref(), Some("high"));
        assert_eq!(
            result.models[1]
                .reasoning_efforts
                .iter()
                .map(|effort| effort.id.as_str())
                .collect::<Vec<_>>(),
            CLI_EFFORT_LEVELS
        );
        assert!(result.models.iter().all(|model| !model.supports_fast));
        assert!(!serde_json::to_string(&result)
            .unwrap()
            .contains("private@example.test"));
    }

    #[test]
    fn claude_efforts_require_capability_and_default_must_be_advertised() {
        let catalog = parse_catalog(&json!({"models":[
            {"value":"fallback"},
            {"value":"disabled", "supportsEffort":false},
            {"value":"advertised", "supportsEffort":true, "supportedEffortLevels":["low"]},
            {"value":"flagged", "supportsEffort":true,
             "supportedEffortLevels":["low", "low", "", "bad\nlevel", 5, "x".repeat(65)],
             "defaultEffort":"ultra"}
        ]}))
        .unwrap();
        assert_eq!(
            catalog.models[0]
                .reasoning_efforts
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            CLI_EFFORT_LEVELS
        );
        assert!(catalog.models[1].reasoning_efforts.is_empty());
        assert_eq!(
            catalog.models[2]
                .reasoning_efforts
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["low"]
        );
        assert_eq!(
            catalog.models[3]
                .reasoning_efforts
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["low"]
        );
        assert_eq!(catalog.models[3].default_effort, None);
    }

    #[test]
    fn claude_catalog_rejects_missing_empty_malformed_and_excessive_models() {
        for value in [
            json!({}),
            json!({"models":[]}),
            json!({"models":[{}]}),
            json!({"models":[{"value":"bad\nvalue"}]}),
            json!({"models":vec![json!({"value":"x"});MAX_MODELS+1]}),
        ] {
            assert!(parse_catalog(&value).is_err());
        }
    }

    #[test]
    fn claude_catalog_matches_request_and_redacts_provider_errors() {
        assert!(initialization(&json!({"type":"system","subtype":"init"})).is_none());
        assert!(initialization(
            &json!({"type":"control_response","response":{"request_id":"other"}})
        )
        .is_none());
        let error = initialization(&json!({"type":"control_response","response":{"request_id":REQUEST_ID,"subtype":"error","error":"private-token"}})).unwrap().unwrap_err();
        assert!(!error.contains("private-token"));
    }

    #[test]
    fn claude_catalog_rejects_nonlocal_hosts_like_native_execution() {
        let mut host = crate::model::default_snapshot().hosts.remove(0);
        host.kind = "ssh".into();
        assert!(command(&host, "/tmp")
            .unwrap_err()
            .contains("local desktop host"));
    }

    #[cfg(unix)]
    #[test]
    fn claude_catalog_cleanup_kills_helpers_even_after_launcher_exits() {
        use std::os::unix::process::CommandExt;
        let marker =
            std::env::temp_dir().join(format!("monitter-claude-leak-{}", uuid::Uuid::new_v4()));
        let mut child = Command::new("sh")
            .args(["-c", "(trap 'sleep 0.3; printf leaked > \"$MARKER\"; exit' TERM; printf 'ready\\n'; while :; do sleep 0.05; done) & wait"])
            .env("MARKER", &marker)
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn().unwrap();
        let mut ready = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        stop_child(&mut child);
        thread::sleep(Duration::from_millis(350));
        let leaked = marker.exists();
        let _ = std::fs::remove_file(marker);
        assert_eq!(ready, "ready\n");
        assert!(!leaked, "probe helpers must not outlive their launcher");
    }

    #[cfg(unix)]
    fn probe_script(
        script: &str,
        timeout: Duration,
    ) -> (Result<ModelCatalog, String>, Option<Value>) {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("monitter-claude-models-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("claude fixture");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut host = crate::model::default_snapshot().hosts.remove(0);
        host.claude_path = path.to_string_lossy().into_owned();
        let mut command = command(&host, root.to_str().unwrap()).unwrap();
        let args = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(args, ARGS);
        assert!(!args.iter().any(|arg| matches!(
            arg.as_str(),
            "--resume" | "--bare" | "--dangerously-skip-permissions"
        )));
        let mut child = command.spawn().unwrap();
        let result = read_from_child(&mut child, timeout);
        stop_child(&mut child);
        assert!(child.try_wait().unwrap().is_some(), "probe must be reaped");
        let request = std::fs::read(root.join("request.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok());
        std::fs::remove_dir_all(root).unwrap();
        (result, request)
    }

    #[cfg(unix)]
    #[test]
    fn claude_catalog_transport_initializes_without_a_user_prompt() {
        let response =
            frame(json!({"models":[{"value":"opaque-test-alias","displayName":"Test"}]}));
        let script = format!(
            "IFS= read -r request\nprintf '%s\\n' \"$request\" > request.json\nprintf '%s\\n' '{response}'\nIFS= read -r unexpected\n"
        );
        let (catalog, request) = probe_script(&script, Duration::from_secs(2));
        assert_eq!(catalog.unwrap().models[0].id, "opaque-test-alias");
        assert_eq!(
            request.unwrap(),
            json!({"type":"control_request","request_id":REQUEST_ID,"request":{"subtype":"initialize"}})
        );
    }

    #[cfg(unix)]
    #[test]
    fn claude_catalog_transport_bounds_hangs_output_and_malformed_json() {
        for (script, expected) in [
            ("IFS= read -r request\nsleep 5", "timed out"),
            (
                "IFS= read -r request\nprintf '%1048577s\\n' ''",
                "output limit",
            ),
            (
                "IFS= read -r request\nprintf 'private-malformed-output\\n'",
                "invalid JSON",
            ),
        ] {
            let (result, _) = probe_script(script, Duration::from_millis(150));
            let error = result.unwrap_err();
            assert!(error.contains(expected), "{error}");
            assert!(!error.contains("private-malformed-output"));
        }
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "read-only installed Claude initialization; requires local Claude Code sign-in"]
    fn live_claude_catalog_initialization_without_inference() {
        let host = crate::model::default_snapshot().hosts.remove(0);
        let catalog = read_claude_catalog(&host, std::env::temp_dir().to_str().unwrap()).unwrap();
        assert!(!catalog.models.is_empty());
        assert!(catalog.models.iter().all(|model| !model.id.is_empty()));
        eprintln!(
            "Claude advertised {} model choices without a user prompt.",
            catalog.models.len()
        );
    }
}
