//! Owner-local grant management adapter. Call only from authenticated desktop IPC.
use crate::external_mcp_store::{
    ExternalMcpClientInput, ExternalMcpSettings, ExternalMcpStore, ProjectScope,
};
use serde::Serialize;
use serde_json::Value;

pub(crate) const COMMANDS: &[&str] = &[
    "external_mcp_get_config",
    "external_mcp_save_settings",
    "external_mcp_create_client",
    "external_mcp_update_client",
    "external_mcp_rotate_token",
    "external_mcp_delete_client",
];
fn encode<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}
fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}
fn merge(base: &mut Value, patch: &Value, allowed: &[&str]) -> Result<(), String> {
    let patch = patch.as_object().ok_or("patch must be an object")?;
    let object = base.as_object_mut().ok_or("invalid projection")?;
    for (key, value) in patch {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unsupported field: {key}"));
        }
        object.insert(key.clone(), value.clone());
    }
    Ok(())
}
pub(crate) fn valid_ssh_hint(hint: &str) -> bool {
    !hint.is_empty()
        && hint.len() <= 128
        && !hint.starts_with('-')
        && hint
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"@._-".contains(&c))
        && hint.split('@').count() <= 2
        && hint
            .split('@')
            .all(|part| !part.is_empty() && !part.starts_with('-'))
}
fn valid_dns_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
pub(crate) fn valid_public_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let mut url =
        url::Url::parse(trimmed).map_err(|_| "Public URL must be a valid https URL.".to_owned())?;
    if url.scheme() != "https" {
        return Err("Public URL must use https://.".into());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Public URL must not contain credentials, queries, or fragments.".into());
    }
    let Some(url::Host::Domain(domain)) = url.host() else {
        return Err("Public URL must use a valid DNS hostname.".into());
    };
    let domain = domain.to_ascii_lowercase();
    if !valid_dns_host(&domain) {
        return Err("Public URL hostname is invalid.".into());
    }
    match url.path() {
        "" | "/" | "/mcp" => url.set_path("/mcp"),
        _ => return Err("Public URL path must be /mcp (or /).".into()),
    }
    let _ = url.set_host(Some(&domain));
    Ok(url.into())
}
/// Validate newly selected tasks against current committed state. Existing stale
/// entries may remain during a narrowing update so owners can remove or revoke them.
pub(crate) fn validate_selection(
    store: &ExternalMcpStore,
    snapshot: &crate::model::Snapshot,
    command: &str,
    args: &Value,
) -> Result<(), String> {
    let (scope, old_scope) = match command {
        "external_mcp_create_client" => (&args["input"]["projectScope"], None),
        "external_mcp_update_client" => {
            let Some(scope) = args["patch"].get("projectScope") else {
                return Ok(());
            };
            let id = required(args, "clientId")?;
            let current = store
                .projection()?
                .clients
                .into_iter()
                .find(|c| c.id == id)
                .ok_or("client not found")?;
            (scope, Some(current.grant.project_scope))
        }
        _ => return Ok(()),
    };
    let scope: ProjectScope =
        serde_json::from_value(scope.clone()).map_err(|e| format!("invalid project scope: {e}"))?;
    if let ProjectScope::SelectedTasks {
        project_id,
        task_ids,
    } = scope
    {
        let same_project = matches!(&old_scope, Some(ProjectScope::SelectedTasks { project_id: old_project, .. }) if old_project == &project_id);
        if !same_project && !snapshot.projects.iter().any(|p| p.id == project_id) {
            return Err("Selected project was not found.".into());
        }
        let previously_selected = match old_scope {
            Some(ProjectScope::SelectedTasks {
                project_id: old_project,
                task_ids,
            }) if old_project == project_id => task_ids,
            _ => Vec::new(),
        };
        for id in task_ids
            .iter()
            .filter(|id| !previously_selected.contains(id))
        {
            let valid = snapshot.projects.iter().any(|p| p.id == project_id)
                && snapshot.tasks.iter().any(|task| {
                    task.id == *id
                        && task.project_id.as_deref() == Some(project_id.as_str())
                        && snapshot
                            .agents
                            .iter()
                            .any(|agent| agent.id == task.agent_id && !agent.internal)
                });
            if !valid {
                return Err(format!(
                    "Selected task {id} was not found in the project or is internal."
                ));
            }
        }
    }
    Ok(())
}
pub(crate) fn invoke(
    store: &ExternalMcpStore,
    command: &str,
    args: Value,
    now: i64,
) -> Result<Value, String> {
    if command == "external_mcp_get_config" {
        return encode(store.projection()?);
    }
    let revision = required(&args, "expectedRevision")?;
    match command {
        "external_mcp_save_settings" => {
            let mut settings = encode(store.projection()?.settings)?;
            merge(
                &mut settings,
                &args["patch"],
                &[
                    "enabled",
                    "pausedAll",
                    "port",
                    "directWsPort",
                    "relayRendezvousEnabled",
                    "sshHint",
                    "bindTailscaleIp",
                    "publicUrl",
                ],
            )?;
            let mut settings: ExternalMcpSettings =
                serde_json::from_value(settings).map_err(|e| format!("invalid settings: {e}"))?;
            if settings.port == settings.direct_ws_port {
                return Err("Ports must differ".into());
            }
            if settings
                .ssh_hint
                .as_deref()
                .is_some_and(|s| !valid_ssh_hint(s))
            {
                return Err("Invalid SSH host hint".into());
            }
            settings.public_url = match settings.public_url.as_deref().map(str::trim) {
                Some(raw) if !raw.is_empty() => Some(valid_public_url(raw)?),
                _ => None,
            };
            encode(store.save_settings(revision, settings)?)
        }
        "external_mcp_create_client" => {
            let input: ExternalMcpClientInput = serde_json::from_value(args["input"].clone())
                .map_err(|e| format!("invalid client: {e}"))?;
            if input.public_key.is_some() {
                return Err("Use owner-approved pairing to pin a device.".into());
            }
            encode(store.create_client(revision, input, now)?)
        }
        "external_mcp_update_client" => {
            let id = required(&args, "clientId")?;
            let current = store
                .projection()?
                .clients
                .into_iter()
                .find(|c| c.id == id)
                .ok_or("client not found")?;
            let mut input = encode(current.grant)?;
            merge(
                &mut input,
                &args["patch"],
                &[
                    "name",
                    "enabled",
                    "projectScope",
                    "preset",
                    "canAnswerQuestions",
                    "canResolveApprovals",
                    "canDeclineFileChanges",
                    "canDeclineApprovals",
                    "allowPermanentRules",
                    "allowedAgentIds",
                    "allowedSandboxes",
                    "maxConcurrentTasks",
                    "expiresAt",
                ],
            )?;
            let input: ExternalMcpClientInput =
                serde_json::from_value(input).map_err(|e| format!("invalid client: {e}"))?;
            encode(store.update_client(revision, id, input, now)?)
        }
        "external_mcp_rotate_token" => {
            encode(store.rotate_token(revision, required(&args, "clientId")?, now)?)
        }
        "external_mcp_delete_client" => {
            encode(store.delete_client(revision, required(&args, "clientId")?)?)
        }
        _ => Err("Unknown owner management command".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn revision_fences_mutations_and_projections_never_return_tokens() {
        let root =
            std::env::temp_dir().join(format!("external-mcp-owner-{}", uuid::Uuid::new_v4()));
        let store = ExternalMcpStore::open(&root).unwrap();
        let config = invoke(&store, "external_mcp_get_config", json!({}), 1).unwrap();
        let revision = config["settings"]["revision"].as_str().unwrap();
        let input = json!({"name":"test", "publicKey":null, "enabled":true, "projectScope":{"mode":"allow_list","project_ids":[]}, "preset":"read_only", "canAnswerQuestions":false, "canResolveApprovals":false, "allowPermanentRules":false, "allowedAgentIds":null, "allowedSandboxes":null, "maxConcurrentTasks":8, "expiresAt":null});
        let result = invoke(
            &store,
            "external_mcp_create_client",
            json!({"expectedRevision":revision,"input":input}),
            1,
        )
        .unwrap();
        assert!(result["token"].as_str().unwrap().starts_with("mnt_ext_"));
        let id = result["config"]["clients"][0]["id"].as_str().unwrap();
        assert!(invoke(
            &store,
            "external_mcp_delete_client",
            json!({"expectedRevision":revision,"clientId":id}),
            2
        )
        .is_err());
        let projection = invoke(&store, "external_mcp_get_config", json!({}), 2)
            .unwrap()
            .to_string();
        assert!(!projection.contains("tokenHash"));
        assert!(!projection.contains(result["token"].as_str().unwrap()));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn ssh_hints_reject_options_and_shell_syntax() {
        assert!(valid_ssh_hint("alex@desktop.example"));
        for hint in ["-oProxyCommand=x", "x;id", "x y", "x:22", "a@@b"] {
            assert!(!valid_ssh_hint(hint));
        }
    }
    #[test]
    fn public_urls_require_https_dns_and_mcp_path() {
        assert_eq!(
            valid_public_url("https://MCP.Example.Com/").unwrap(),
            "https://mcp.example.com/mcp"
        );
        assert_eq!(
            valid_public_url("https://mcp.example.com/mcp").unwrap(),
            "https://mcp.example.com/mcp"
        );
        for bad in [
            "http://mcp.example.com/mcp",
            "https://localhost/mcp",
            "https://100.64.0.1/mcp",
            "https://user:pass@mcp.example.com/mcp",
            "https://mcp.example.com/other",
            "https://mcp.example.com/mcp?a=1",
        ] {
            assert!(valid_public_url(bad).is_err(), "expected err for {bad}");
        }
    }
}
