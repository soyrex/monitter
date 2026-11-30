//! Owner-local grant management adapter. Call only from authenticated desktop IPC.
use crate::external_mcp_store::{ExternalMcpClientInput, ExternalMcpSettings, ExternalMcpStore};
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
fn valid_ssh_hint(hint: &str) -> bool {
    !hint.is_empty()
        && hint.len() <= 253
        && !hint.starts_with('-')
        && hint
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"@._-".contains(&c))
        && hint.split('@').count() <= 2
        && hint
            .split('@')
            .all(|part| !part.is_empty() && !part.starts_with('-'))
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
                ],
            )?;
            let settings: ExternalMcpSettings =
                serde_json::from_value(settings).map_err(|e| format!("invalid settings: {e}"))?;
            // The listener lifecycle is not integrated yet. Never claim that enabling
            // a persisted switch starts a service or opens a remote transport.
            if settings.enabled || settings.relay_rendezvous_enabled {
                return Err("External MCP transport is not available yet".into());
            }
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
            encode(store.save_settings(revision, settings)?)
        }
        "external_mcp_create_client" => {
            let input: ExternalMcpClientInput = serde_json::from_value(args["input"].clone())
                .map_err(|e| format!("invalid client: {e}"))?;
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
                    "publicKey",
                    "enabled",
                    "projectScope",
                    "preset",
                    "canAnswerQuestions",
                    "canResolveApprovals",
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
}
