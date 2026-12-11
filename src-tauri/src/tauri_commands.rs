#![cfg(feature = "tauri-app")]

use crate::model::*;
use crate::*;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

#[tauri::command]
pub(crate) async fn get_snapshot(state: State<'_, AppState>) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.snapshot().map(ui_snapshot_approvals))
        .await
        .map_err(|error| format!("Snapshot worker failed: {error}"))?
}

#[tauri::command]
pub(crate) fn get_command_capabilities() -> Result<CommandCapabilities, String> {
    command_capabilities("native")
}

/// Negotiated receipt adapter. Legacy mutation commands keep their results.
#[tauri::command]
pub(crate) async fn invoke_ui_mutation(
    state: State<'_, AppState>,
    command: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.invoke_ui_mutation(&command, args))
        .await
        .map_err(|error| format!("UI mutation worker failed: {error}"))?
}

/// Native-owner only: route a fresh prompt through the locally stored Jev
/// credential. The secret, raw prompt, and filesystem authority never cross
/// this command boundary.
#[tauri::command]
pub(crate) async fn plan_jev_route(
    state: State<'_, AppState>,
    agent_id: String,
    prompt: String,
) -> Result<model_router::JevRoutePlan, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.plan_jev_route(&agent_id, &prompt))
        .await
        .map_err(|_| "System One route worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn record_jev_route(
    state: State<'_, AppState>,
    task_id: String,
    trace_id: String,
) -> Result<(), String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.record_jev_route(&task_id, &trace_id))
        .await
        .map_err(|_| "System One route record worker failed.".to_string())?
}

/// Native-owner only: make one bounded, advisory Cmd-P selection with the
/// locally stored Jev credential. This command is intentionally absent from
/// `Service::lan_invoke`; LAN/controller and visitor clients cannot send a
/// command catalogue or receive a proposal.
#[tauri::command]
pub(crate) async fn plan_jev_command(
    state: State<'_, AppState>,
    query: String,
    candidates: Vec<model_router::JevCommandCandidate>,
) -> Result<model_router::JevCommandPlan, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.plan_jev_command(&query, &candidates))
        .await
        .map_err(|_| "Jev command planning worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn get_process_metrics(
    state: State<'_, AppState>,
) -> Result<process_metrics::ProcessMetricsSample, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.process_metrics())
        .await
        .map_err(|error| format!("Process metrics worker failed: {error}"))?
}

/// Native desktop only. Browser engines cannot reliably enumerate installed
/// families; the Rust backend queries the host OS and returns names only.
#[tauri::command]
pub(crate) async fn list_system_fonts() -> Result<Vec<SystemFontFamily>, String> {
    tauri::async_runtime::spawn_blocking(load_system_font_families)
        .await
        .map_err(|error| format!("System font worker failed: {error}"))
}

#[tauri::command]
pub(crate) async fn mail_get_config(state: State<'_, AppState>) -> Result<mail::MailConfig, String> {
    let mail = state.0.mail.clone();
    tauri::async_runtime::spawn_blocking(move || mail.config()).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_configure_gmail(state: State<'_, AppState>, revision: String, client_id: String, client_secret: Option<String>) -> Result<mail::MailConfig, String> {
    let mail = state.0.mail.clone();
    tauri::async_runtime::spawn_blocking(move || mail.configure_gmail(revision, client_id, client_secret)).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_start_connect(state: State<'_, AppState>) -> Result<mail::MailConnectStart, String> {
    use tauri_plugin_opener::OpenerExt;
    let mail = state.0.mail.clone();
    let app = state.0.app.clone().ok_or("Gmail connection requires the native desktop.")?;
    tauri::async_runtime::spawn_blocking(move || {
        let start = mail.start_connect()?;
        if app.opener().open_url(start.authorization_url.clone(), None::<&str>).is_err() {
            let _ = mail.cancel_connect(&start.attempt_id);
            return Err("Could not open the system browser for Gmail sign-in. Try again.".into());
        }
        Ok(start)
    }).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_connect_status(state: State<'_, AppState>, attempt_id: String) -> Result<mail::MailConnectStatus, String> {
    let mail = state.0.mail.clone();
    tauri::async_runtime::spawn_blocking(move || mail.connect_status(&attempt_id)).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_cancel_connect(state: State<'_, AppState>, attempt_id: String) -> Result<(), String> {
    let mail = state.0.mail.clone();
    tauri::async_runtime::spawn_blocking(move || mail.cancel_connect(&attempt_id)).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_set_account_agents(state: State<'_, AppState>, revision: String, account_id: String, agent_ids: Vec<String>) -> Result<mail::MailConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_mail_account_agents(revision, account_id, agent_ids)).await.map_err(|_| "Mail worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn mail_disconnect(state: State<'_, AppState>, revision: String, account_id: String) -> Result<mail::MailConfig, String> {
    let mail = state.0.mail.clone();
    tauri::async_runtime::spawn_blocking(move || mail.disconnect(revision, account_id)).await.map_err(|_| "Mail worker failed.".to_string())?
}

/// Native desktop only. This command is deliberately absent from the LAN
/// dispatcher and Snapshot because MCP environment/header values are private.
#[tauri::command]
pub(crate) async fn get_extension_config(
    state: State<'_, AppState>,
) -> Result<extensions::ExtensionConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.extension_config())
        .await
        .map_err(|_| "Extension configuration worker failed.".to_string())?
}

/// Native desktop only. Saving configuration does not start, stop, or replay
/// a run; adapters take the persisted configuration on their next launch.
#[tauri::command]
pub(crate) async fn save_extension_config(
    state: State<'_, AppState>,
    config: extensions::ExtensionConfig,
) -> Result<extensions::ExtensionConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.save_extension_config(config))
        .await
        .map_err(|_| "Extension configuration worker failed.".to_string())?
}

/// Native desktop only. This returns redacted metadata from macOS Keychain;
/// neither a Snapshot nor LAN/controller/visitor surface can invoke it.
#[tauri::command]
pub(crate) async fn list_environment_secrets(
    state: State<'_, AppState>,
) -> Result<environment_secrets::EnvironmentSecretsConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.environment_secrets())
        .await
        .map_err(|_| "Environment & Secrets worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn set_environment_secret(
    state: State<'_, AppState>,
    revision: String,
    name: String,
    value: String,
    description: String,
) -> Result<environment_secrets::EnvironmentSecretsConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.set_environment_secret(revision, name, value, description)
    })
    .await
    .map_err(|_| "Environment & Secrets worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn delete_environment_secret(
    state: State<'_, AppState>,
    revision: String,
    name: String,
) -> Result<environment_secrets::EnvironmentSecretsConfig, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.delete_environment_secret(revision, name))
        .await
        .map_err(|_| "Environment & Secrets worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn get_ui_snapshot(
    state: State<'_, AppState>,
    revision: Option<String>,
) -> Result<lan_sync::UiSnapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.ui_snapshot(revision.as_deref()))
        .await
        .map_err(|error| format!("Snapshot worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_ui_delta(state: State<'_, AppState>, revision: Option<String>, metadata_patch: Option<bool>) -> Result<ui_sync::UiDeltaResponse, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.ui_delta_with_metadata_patch(revision.as_deref(), metadata_patch.unwrap_or(false)))
        .await.map_err(|error| format!("Snapshot delta worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_channel_messages(state: State<'_, AppState>, channel_id: String, before_id: Option<String>, limit: Option<u32>) -> Result<ui_sync::ChannelMessagesPage, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.channel_messages(&channel_id, before_id.as_deref(), limit))
        .await.map_err(|error| format!("Channel page worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_messages(state: State<'_, AppState>, task_id: String, before_id: Option<String>, limit: Option<u32>) -> Result<ui_sync::TaskMessagesPage, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.task_messages(&task_id, before_id.as_deref(), limit))
        .await.map_err(|error| format!("Transcript page worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_events(
    state: State<'_, AppState>,
    task_id: String,
    before: Option<i64>,
    limit: Option<u32>,
) -> Result<lan_sync::TaskEventsPage, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.task_events(&task_id, before, limit))
        .await
        .map_err(|error| format!("Task event worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_usage_overview(
    state: State<'_, AppState>,
    policy: Option<String>,
    footer_task_id: Option<String>,
) -> Result<UsageOverview, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.owner_usage_overview(policy.as_deref(), footer_task_id.as_deref())
    })
        .await
        .map_err(|error| format!("Usage overview worker failed: {error}"))?
}

/// Native desktop and owner-LAN discovery of local account directories. It
/// neither reads credentials nor starts a Codex session.
#[tauri::command]
pub(crate) async fn list_codex_accounts(
    state: State<'_, AppState>,
) -> Result<Vec<codex_accounts::CodexAccount>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.list_codex_accounts())
        .await
        .map_err(|error| format!("Codex account discovery worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_event_detail(
    state: State<'_, AppState>,
    task_id: String,
    event_id: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<lan_sync::EventDetailChunk, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.task_event_detail(&task_id, &event_id, offset, limit)
    })
    .await
    .map_err(|error| format!("Task event detail worker failed: {error}"))?
}

/// Owner desktop and approved owner LAN/relay only (`command-contract.json`
/// `["native", "lan"]`, absent from visitor surfaces). Retains task-folder containment.
#[tauri::command]
pub(crate) async fn read_markdown_file(
    state: State<'_, AppState>,
    task_id: String,
    href: String,
    base_path: Option<String>,
) -> Result<markdown::MarkdownDocument, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.read_markdown_file(&task_id, &href, base_path.as_deref())
    })
    .await
    .map_err(|_| "Markdown reader worker failed.".to_string())?
}

/// Owner desktop and approved owner LAN/relay only (`command-contract.json`
/// `["native", "lan"]`, absent from visitor surfaces). Retains task-folder containment.
#[tauri::command]
pub(crate) async fn read_image_file(
    state: State<'_, AppState>,
    task_id: String,
    href: String,
    base_path: Option<String>,
) -> Result<image_file::ImageDocument, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.read_image_file(&task_id, &href, base_path.as_deref())
    })
    .await
    .map_err(|_| "Image reader worker failed.".to_string())?
}

/// Owner desktop and approved owner LAN/relay only (`command-contract.json`
/// `["native", "lan"]`, absent from visitor surfaces). Retains task-folder
/// containment; remote dispatch also enforces a 30 MiB encoded response ceiling.
#[tauri::command]
pub(crate) async fn read_report_file(
    state: State<'_, AppState>,
    task_id: String,
    href: String,
    base_path: Option<String>,
) -> Result<report_file::ReportDocument, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.read_report_file(&task_id, &href, base_path.as_deref())
    })
    .await
    .map_err(|_| "Report reader worker failed.".to_string())?
}

/// Native desktop only. This is intentionally absent from the LAN dispatcher.
#[tauri::command]
pub(crate) async fn open_task_file(
    state: State<'_, AppState>,
    task_id: String,
    href: String,
    base_path: Option<String>,
) -> Result<(), String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.open_task_file(&task_id, &href, base_path.as_deref()))
        .await
        .map_err(|_| "File opener worker failed.".to_string())?
}

/// The token is generated in memory on each app launch and is never written to
/// the workspace. It is intentionally returned only to the native renderer.
#[tauri::command]
pub(crate) fn get_lan_server_info(state: State<'_, AppState>) -> lan::Info {
    state.0.lan_info()
}

/// Desktop-side endpoint for an explicitly approved owner relay session.
/// It deliberately reuses the owner LAN command allow-list instead of exposing
/// the broader native Tauri surface to a paired phone.
#[tauri::command]
pub(crate) async fn owner_relay_invoke(
    state: State<'_, AppState>,
    command: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.lan_invoke(&command, args))
        .await
        .map_err(|error| format!("Owner relay worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn resolve_approval(
    state: State<'_, AppState>,
    approval_id: String,
    decision: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    let decision = ApprovalDecision::from_stored(&decision)?;
    tauri::async_runtime::spawn_blocking(move || {
        service.resolve_approval_request(&approval_id, decision)
    })
    .await
    .map_err(|error| format!("Approval worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn revoke_approval_rule(
    state: State<'_, AppState>,
    rule_id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.revoke_approval_rule(&rule_id))
        .await
        .map_err(|error| format!("Approval worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn resolve_input(
    state: State<'_, AppState>,
    approval_id: String,
    response: serde_json::Value,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.resolve_input_request(&approval_id, response)
    })
    .await
    .map_err(|error| format!("Input worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn read_attachment_file(
    source_path: String,
) -> Result<attachments::ReadAttachmentFile, String> {
    tauri::async_runtime::spawn_blocking(move || attachments::read_attachment_file(&source_path))
        .await
        .map_err(|error| format!("Attachment file worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn transcribe_voice_message(audio_base64: String) -> Result<voice::VoiceTranscript, String> {
    tauri::async_runtime::spawn_blocking(move || voice::transcribe(audio_base64))
        .await
        .map_err(|_| "Voice transcription worker failed.".to_string())?
}

/// Native desktop only. Owner LAN and paired mobile keep the existing Whisper
/// command; the Apple engine is an explicit local macOS preference.
#[tauri::command]
pub(crate) async fn transcribe_voice_message_apple(audio_base64: String) -> Result<voice::VoiceTranscript, String> {
    tauri::async_runtime::spawn_blocking(move || voice::transcribe_apple(audio_base64))
        .await
        .map_err(|_| "Apple speech transcription worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn read_attachment_image(
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<attachments::ReadAttachmentFile, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.read_attachment_image(&attachment_id))
        .await
        .map_err(|error| format!("Attachment image worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn read_attachment_audio(
    state: State<'_, AppState>,
    attachment_id: String,
) -> Result<attachments::ReadAttachmentFile, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.read_attachment_audio(&attachment_id))
        .await
        .map_err(|_| "Attachment audio worker failed.".to_string())?
}

#[tauri::command]
pub(crate) async fn store_attachment(
    state: State<'_, AppState>,
    target: attachments::AttachmentTarget,
    filename: String,
    mime_type: String,
    data_base64: String,
    preview_data_url: Option<String>,
    source_id: Option<String>,
) -> Result<attachments::Attachment, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.store_attachment(
            target,
            filename,
            mime_type,
            data_base64,
            preview_data_url,
            source_id,
        )
    })
    .await
    .map_err(|error| format!("Attachment storage worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn save_host(state: State<'_, AppState>, mut host: Host) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.mutate(None, |snapshot| {
        if host.id.trim().is_empty() {
            host.id = id();
        }
        if host.name.trim().is_empty() {
            return Err("Host name is required.".into());
        }
        if !matches!(host.kind.as_str(), "local" | "ssh") {
            return Err("Host kind must be local or ssh.".into());
        }
        if host.kind == "ssh" && host.address.trim().is_empty() {
            return Err("SSH host needs an address or configured alias.".into());
        }
        if let Some(current) = snapshot
            .hosts
            .iter_mut()
            .find(|current| current.id == host.id)
        {
            *current = host;
        } else {
            snapshot.hosts.push(host);
        }
        Ok(snapshot.clone())
    }))
    .await
    .map_err(|error| format!("Host save worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn delete_host(state: State<'_, AppState>, id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.mutate(None, |snapshot| {
        let host = snapshot
            .hosts
            .iter()
            .find(|host| host.id == id)
            .ok_or_else(|| "Host was not found.".to_string())?;
        let default_local = snapshot
            .hosts
            .iter()
            .find(|host| host.kind == "local")
            .map(|host| host.id.as_str());
        if host.kind == "local" && default_local == Some(id.as_str()) {
            return Err("The default local host cannot be deleted.".into());
        }
        if snapshot.agents.iter().any(|agent| agent.host_id == id)
            || snapshot.tasks.iter().any(|task| task.host_id == id)
        {
            return Err("Host is referenced by an agent or task.".into());
        }
        if snapshot.projects.iter().any(|project| {
            project
                .workspaces
                .iter()
                .any(|workspace| workspace.host_id == id)
        }) {
            return Err("Host is referenced by a project workspace.".into());
        }
        snapshot.hosts.retain(|host| host.id != id);
        Ok(snapshot.clone())
    }))
    .await
    .map_err(|error| format!("Host deletion worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn probe_host(host: Host) -> Result<ProbeResult, String> {
    tauri::async_runtime::spawn_blocking(move || probe_host_blocking(host))
        .await
        .map_err(|error| format!("CLI probe worker failed: {error}"))?
}

/// Discovery is deliberately desktop-owner only: it uses an already-saved
/// host and never accepts arbitrary visitor-supplied connection settings.
#[tauri::command]
pub(crate) async fn discover_acp_agents(
    state: State<'_, AppState>,
    host_id: String,
) -> Result<Vec<acp_discovery::AcpCandidate>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let host = service
            .snapshot()?
            .hosts
            .into_iter()
            .find(|host| host.id == host_id)
            .ok_or("Host was not found.")?;
        acp_discovery::discover(&host)
    })
        .await
        .map_err(|error| format!("ACP discovery worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn verify_acp_agent(
    state: State<'_, AppState>,
    host_id: String,
    launch: AcpLaunch,
) -> Result<acp_probe::ProbeResult, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let host = service
            .snapshot()?
            .hosts
            .into_iter()
            .find(|host| host.id == host_id)
            .ok_or("Host was not found.")?;
        acp_probe::verify(&host, &launch)
    })
        .await
        .map_err(|error| format!("ACP verification worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn save_agent(state: State<'_, AppState>, agent: Agent) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.save_agent(agent))
        .await
        .map_err(|error| format!("Agent save worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn delete_agent(
    state: State<'_, AppState>,
    id: String,
    chat_handling: Option<String>,
) -> Result<Snapshot, String> {
    let handling = match chat_handling.as_deref() {
        Some(value) => DeleteAgentChatHandling::parse(value)?,
        None => DeleteAgentChatHandling::Archive,
    };
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.delete_agent(&id, handling))
        .await
        .map_err(|error| format!("Agent deletion worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn choose_local_folder(initial: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || choose_local_folder_blocking(initial))
        .await
        .map_err(|error| format!("Folder chooser worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn create_task(state: State<'_, AppState>, input: CreateTaskInput) -> Result<Task, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.create_task(input))
        .await
        .map_err(|error| format!("Task creation worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn handoff_task(state: State<'_, AppState>, input: HandoffTaskInput) -> Result<Task, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.handoff_task(input))
        .await
        .map_err(|error| format!("Task handoff worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn fork_task(state: State<'_, AppState>, input: ForkTaskInput) -> Result<Task, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.fork_task(input))
        .await
        .map_err(|error| format!("Task fork worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn merge_task_worktree(state: State<'_, AppState>, task_id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.merge_task_worktree(&task_id))
        .await.map_err(|error| format!("Worktree merge worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn save_project(state: State<'_, AppState>, project: Project) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.save_project(project))
        .await
        .map_err(|error| format!("Project save worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn save_project_ideas(
    state: State<'_, AppState>,
    project_id: String,
    ideas: Vec<ProjectIdea>,
    expected_revision: u64,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.save_project_ideas(&project_id, ideas, expected_revision)
    })
    .await
    .map_err(|error| format!("Idea List save worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn delete_project(state: State<'_, AppState>, id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.delete_project(&id))
        .await
        .map_err(|error| format!("Project deletion worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn read_project_build_queue(state: State<'_, AppState>, project_id: String) -> Result<serde_json::Value, String> {
    state.0.read_project_build_queue(&project_id)
}

#[tauri::command]
pub(crate) async fn recover_project_build(state: State<'_, AppState>, build_run_id: String, process_stopped: bool, summary: String) -> Result<serde_json::Value, String> {
    state.0.recover_project_build(&build_run_id, process_stopped, &summary)
}

#[tauri::command]
pub(crate) async fn post_project_board_note(state: State<'_, AppState>, project_id: String, text: String, request_id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.post_project_board_note(&project_id, &text, &request_id))
        .await.map_err(|error| format!("Project board worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_task_project(
    state: State<'_, AppState>,
    task_id: String,
    project_id: Option<String>,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_task_project(&task_id, project_id))
        .await
        .map_err(|error| format!("Task project worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn rename_task(state: State<'_, AppState>, id: String, title: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.mutate(Some(id.clone()), |snapshot| {
        if title.trim().is_empty() {
            return Err("Task title is required.".into());
        }
        let task = snapshot
            .tasks
            .iter_mut()
            .find(|task| task.id == id)
            .ok_or_else(|| "Task was not found.".to_string())?;
        task.title = title.trim().into();
        task.updated_at = now();
        Ok(snapshot.clone())
    }))
    .await
    .map_err(|error| format!("Task rename worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn autoname(state: State<'_, AppState>, target: AutonameTarget) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.autoname(target))
        .await
        .map_err(|error| format!("Auto-name worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn delete_task(state: State<'_, AppState>, id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || delete_task_blocking(&service, id))
        .await
        .map_err(|error| format!("Task deletion worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn preview_task_deletion(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<deletion::DeletionPreview, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        Ok(deletion::preview(&service.snapshot()?, &task, &host))
    })
    .await
    .map_err(|error| format!("Task deletion preview worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn delete_archived_task(
    state: State<'_, AppState>,
    task_id: String,
    remove_native_files: bool,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        delete_archived_task_blocking(&service, task_id, remove_native_files)
    })
    .await
    .map_err(|error| format!("Archived task deletion worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_task_archived(
    state: State<'_, AppState>,
    task_id: String,
    archived: bool,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_task_archived(&task_id, archived))
        .await
        .map_err(|error| format!("Task archive worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_task_pinned(
    state: State<'_, AppState>,
    task_id: String,
    pinned: bool,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_task_pinned(&task_id, pinned))
        .await
        .map_err(|error| format!("Task pin worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn clear_task_context(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.clear_task_context(&task_id))
        .await
        .map_err(|error| format!("Task context worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn send_message(
    state: State<'_, AppState>,
    task_id: String,
    text: String,
    attachment_ids: Option<Vec<String>>,
    delivery_mode: Option<String>,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.send_with_delivery_mode(
            task_id,
            text,
            attachment_ids.unwrap_or_default(),
            delivery_mode,
        )
    })
    .await
    .map_err(|error| format!("Send worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn send_message_fast(
    state: State<'_, AppState>,
    task_id: String,
    text: String,
    attachment_ids: Option<Vec<String>>,
    delivery_mode: Option<String>,
) -> Result<lan_sync::Accepted, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.send_fast_with_delivery_mode(
            task_id,
            text,
            attachment_ids.unwrap_or_default(),
            delivery_mode,
        )
    })
    .await
    .map_err(|error| format!("Send worker failed: {error}"))??;
    Ok(lan_sync::Accepted { accepted: true })
}

#[tauri::command]
pub(crate) async fn refresh_mail_inbox(
    state: State<'_, AppState>, task_id: String, account_id: String, query: String,
) -> Result<serde_json::Value, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.refresh_mail_inbox(task_id, account_id, query))
        .await.map_err(|error| format!("Mail inbox worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn request_mail_detail(
    state: State<'_, AppState>,
    task_id: String,
    mail_id: String,
) -> Result<mail_triage::MailDetailRequestResult, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.request_mail_detail(task_id, mail_id))
        .await
        .map_err(|error| format!("Mail detail request worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_mail_detail(
    state: State<'_, AppState>,
    task_id: String,
    mail_id: String,
) -> Result<Option<mail_triage::MailDetail>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.get_mail_detail(&task_id, &mail_id))
        .await
        .map_err(|error| format!("Mail detail read worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn summarize_mail_thread(
    state: State<'_, AppState>, task_id: String, mail_id: String,
) -> Result<mail_triage::MailThreadSummary, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.summarize_mail_thread(&task_id, &mail_id))
        .await.map_err(|error| format!("Mail thread summary worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn resume_task(state: State<'_, AppState>, task_id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.resume(task_id))
        .await
        .map_err(|error| format!("Task resume worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn cancel_task(state: State<'_, AppState>, task_id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.cancel(&task_id))
        .await
        .map_err(|error| format!("Task cancellation worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn cancel_queued_message(state: State<'_, AppState>, id: String) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.cancel_queued_message(&id))
        .await
        .map_err(|error| format!("Queued message cancellation worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_channel_agent_conversation(
    state: State<'_, AppState>,
    channel_id: String,
    enabled: bool,
    turn_limit: u32,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.set_channel_agent_conversation(&channel_id, enabled, turn_limit)
    })
    .await
    .map_err(|error| format!("Channel conversation worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn stop_channel_agent_conversation(
    state: State<'_, AppState>,
    channel_id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.stop_channel_agent_conversation(&channel_id)
    })
    .await
    .map_err(|error| format!("Channel conversation stop worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn edit_queued_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.edit_queued_message(&id, text))
        .await
        .map_err(|error| format!("Queued message edit worker failed: {error}"))?
}

/// Native desktop and LAN desktop surface. Returns the full
/// snapshot; the frontend reads the `schedules` and `schedule_runs`
/// fields. The chat-MCP surface calls the equivalent
/// `mcp__monitter__list_schedules` tool.
#[tauri::command]
pub(crate) async fn list_schedules(state: State<'_, AppState>) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.list_schedules())
        .await
        .map_err(|error| format!("Schedule list worker failed: {error}"))?
}

/// Creates or updates a schedule. `id` empty creates; non-empty
/// upserts. `preset` and `frequency` are mutually exclusive at the
/// input layer; `preset` wins when both are present. Validation
/// rejects unknown presets, invalid cron, missing or internal agents,
/// and unknown timezones before any persistence happens.
#[tauri::command]
pub(crate) async fn save_schedule(
    state: State<'_, AppState>,
    input: scheduler::ScheduleInput,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.save_schedule(input))
        .await
        .map_err(|error| format!("Schedule save worker failed: {error}"))?
}

/// Removes the schedule row and any historical runs. Tasks created
/// by past fires are not touched; they remain in the user's chat
/// history under their original titles.
#[tauri::command]
pub(crate) async fn delete_schedule(
    state: State<'_, AppState>,
    id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.delete_schedule(id))
        .await
        .map_err(|error| format!("Schedule delete worker failed: {error}"))?
}

/// Dispatches the schedule immediately, records a run, and returns
/// the snapshot. The dispatch goes through the same overlap and
/// mode-aware path as a normal timer fire, so user-driven runs and
/// timer-driven runs share the activity log shape.
#[tauri::command]
pub(crate) async fn run_schedule_now(
    state: State<'_, AppState>,
    id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.run_schedule_now(id))
        .await
        .map_err(|error| format!("Schedule run-now worker failed: {error}"))?
}

/// Flips `enabled: false`. A disabled schedule stays in the list and
/// can be re-enabled; its run log and last-fire timestamp are
/// preserved.
#[tauri::command]
pub(crate) async fn pause_schedule(
    state: State<'_, AppState>,
    id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_schedule_enabled(id, false))
        .await
        .map_err(|error| format!("Schedule pause worker failed: {error}"))?
}

/// Flips `enabled: true` and resets the consecutive-failure counter.
#[tauri::command]
pub(crate) async fn resume_schedule(
    state: State<'_, AppState>,
    id: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_schedule_enabled(id, true))
        .await
        .map_err(|error| format!("Schedule resume worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || save_settings_blocking(&service, settings))
        .await
        .map_err(|error| format!("Settings save worker failed: {error}"))?
}

/// The renderer enables this only for Vim command handling outside a terminal.
/// On macOS it prevents Escape from being claimed by native fullscreen before
/// the renderer can cancel or arm its Vim command state.
#[tauri::command]
pub(crate) fn set_native_escape_shield(state: State<'_, AppState>, enabled: bool) {
    state.0.set_native_escape_shield(enabled);
}

#[tauri::command]
pub(crate) fn load_dev_ui(app: AppHandle) -> Result<(), String> {
    dev_ui::enter(&app)
}

#[tauri::command]
pub(crate) fn use_packaged_ui(app: AppHandle, state: State<'_, dev_ui::DevUiState>) -> Result<(), String> {
    dev_ui::leave(&app, &state)
}

#[tauri::command]
pub(crate) async fn save_channel(state: State<'_, AppState>, channel: Channel) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.save_channel(channel))
        .await
        .map_err(|error| format!("Channel save worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_channel_membership(
    state: State<'_, AppState>,
    channel_id: String,
    agent_id: String,
    member: bool,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.set_channel_membership(&channel_id, &agent_id, member)
    })
    .await
    .map_err(|error| format!("Channel membership worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn send_channel_message(
    state: State<'_, AppState>,
    channel_id: String,
    text: String,
    agent_ids: Vec<String>,
    attachment_ids: Option<Vec<String>>,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        send_channel_message_blocking(service, channel_id, text, agent_ids, attachment_ids)
    })
    .await
    .map_err(|error| format!("Channel send worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn send_channel_message_fast(
    state: State<'_, AppState>,
    channel_id: String,
    text: String,
    agent_ids: Vec<String>,
    attachment_ids: Option<Vec<String>>,
) -> Result<lan_sync::Accepted, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        send_channel_message_accepted(service, channel_id, text, agent_ids, attachment_ids)
    })
    .await
    .map_err(|error| format!("Channel send worker failed: {error}"))??;
    Ok(lan_sync::Accepted { accepted: true })
}

#[tauri::command]
pub(crate) async fn get_resume_command(state: State<'_, AppState>, task_id: String) -> Result<String, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        if task.status == "running" {
            return Err("A running task cannot be resumed from another terminal.".into());
        }
        let native = task
            .native_session_id
            .as_ref()
            .ok_or_else(|| "Task has no native session ID yet.".to_string())?;
        runner::resume_command(&host, &task, native)
    })
    .await
    .map_err(|error| format!("Resume command worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_goal(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<Option<serde_json::Value>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        if task.provider != "codex" {
            return Ok(None);
        }
        goals::read_goal(&host, &task)
    })
        .await
        .map_err(|error| format!("Goal lookup worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_slash_commands(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<Vec<SlashCommand>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.task_slash_commands(&task_id))
        .await
        .map_err(|error| format!("Slash command lookup worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn execute_task_slash_command(
    state: State<'_, AppState>,
    task_id: String,
    command: String,
) -> Result<SlashCommandExecution, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.execute_task_slash_command(task_id, command)
    })
    .await
    .map_err(|error| format!("Slash command worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_subagent_transcript(
    state: State<'_, AppState>,
    task_id: String,
    subagent_id: String,
) -> Result<Vec<SubagentTranscriptEntry>, String> {
    match subagent_transcript_target(&state.0, &task_id, &subagent_id)? {
        SubagentTranscriptTarget::CodexThread(host, codex_home, thread_id) => {
            tauri::async_runtime::spawn_blocking(move || {
                goals::read_subagent_transcript(&host, codex_home.as_deref(), &thread_id)
            })
            .await
            .map_err(|error| format!("Subagent transcript worker failed: {error}"))?
        }
        SubagentTranscriptTarget::Inline(entries) => Ok(entries),
    }
}

#[tauri::command]
pub(crate) async fn clear_task_goal(state: State<'_, AppState>, task_id: String) -> Result<(), String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        if task.provider != "codex" {
            return Err("Only Codex tasks have a native goal to clear.".into());
        }
        goals::clear_goal(&host, &task)
    })
        .await
        .map_err(|error| format!("Goal clear worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_model_catalog(
    state: State<'_, AppState>,
    target: ModelCatalogTarget,
) -> Result<model::CuratedModelCatalog, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || get_model_catalog_blocking(&service, target))
    .await
    .map_err(|error| format!("Model catalog worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn clear_model_catalog_cache(state: State<'_, AppState>) -> Result<(), String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.clear_model_catalog_cache())
        .await
        .map_err(|error| format!("Model catalog clear worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_task_model_settings(
    state: State<'_, AppState>,
    task_id: String,
    settings: ModelSettings,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.set_task_model_settings(&task_id, settings)
    })
    .await
    .map_err(|error| format!("Model settings worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn set_task_sandbox(
    state: State<'_, AppState>,
    task_id: String,
    sandbox: String,
) -> Result<Snapshot, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.set_task_sandbox(&task_id, sandbox))
        .await
        .map_err(|error| format!("Task permissions worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_git_status(
    state: State<'_, AppState>,
    task_id: String,
    detector_session: String,
    include_stats: Option<bool>,
) -> Result<git::GitStatus, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        if include_stats.unwrap_or(false) { git::status_with_stats(&host, &task.cwd) }
        else { Ok::<_, String>(git::detect_status(&host, &task.cwd, &detector_session)) }
    })
    .await
    .map_err(|error| format!("Git status worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn wait_for_task_git_marker(
    state: State<'_, AppState>,
    task_id: String,
    detector_session: String,
) -> Result<String, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        git::wait_for_marker(&host, &task.cwd, &detector_session)
    })
    .await
    .map_err(|error| format!("Git marker watcher failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn get_task_git_diff(
    state: State<'_, AppState>,
    task_id: String,
    path: String,
    scope: String,
    context_lines: Option<u32>,
) -> Result<git::GitDiff, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (task, host) = service.task_and_host(&task_id)?;
        git::diff_with_context(&host, &task.cwd, &path, &scope, context_lines.unwrap_or(3))
    })
        .await
        .map_err(|error| format!("Git diff worker failed: {error}"))?
}

#[tauri::command]
pub(crate) fn finish_quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub(crate) async fn list_terminals(state: State<'_, AppState>) -> Result<Vec<terminal::TerminalSession>, String> {
    let service = state.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.list_terminals())
        .await
        .map_err(|error| format!("Terminal list worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn open_terminal(
    state: State<'_, AppState>,
    target: terminal::TerminalTarget,
    cols: u16,
    rows: u16,
) -> Result<terminal::TerminalSession, String> {
    let service = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || service.open_terminal(target, cols, rows))
        .await
        .map_err(|error| format!("Terminal worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn write_terminal(
    state: State<'_, AppState>,
    id: String,
    data: String,
) -> Result<(), String> {
    let service = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || service.write_terminal(&id, data))
        .await
        .map_err(|error| format!("Terminal worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn resize_terminal(
    state: State<'_, AppState>,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let service = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || service.resize_terminal(&id, cols, rows))
        .await
        .map_err(|error| format!("Terminal worker failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn close_terminal(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let service = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || service.close_terminal(&id))
        .await
        .map_err(|error| format!("Terminal worker failed: {error}"))?
}

/// AppKit processes Escape before WKWebView's DOM key handlers while a native
/// fullscreen window is active. A local monitor is the supported interception
/// point: it consumes only an explicitly renderer-armed Escape and reports it
/// back to the renderer. Terminal focus never arms this shield.
#[cfg(target_os = "macos")]
pub(crate) fn install_macos_escape_shield(app: AppHandle, service: Arc<Service>) {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSWindow};
    use std::ptr::NonNull;

    let handler = RcBlock::new(move |event: NonNull<NSEvent>| {
        const ESCAPE_KEY_CODE: u16 = 53;
        const W_KEY_CODE: u16 = 13;
        let event = unsafe { event.as_ref() };
        if !matches!(event.keyCode(), ESCAPE_KEY_CODE | W_KEY_CODE) {
            return event as *const NSEvent as *mut NSEvent;
        }
        let main_window = app
            .get_webview_window("main")
            .and_then(|window| window.ns_window().ok())
            .and_then(|window| unsafe { window.cast::<NSWindow>().as_ref() });
        let is_main_window = main_window
            .map(|window| {
                window.windowNumber() == event.windowNumber() && window.attachedSheet().is_none()
            })
            .unwrap_or(false);
        let app_modifier = NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Command;
        let modifiers = event.modifierFlags();
        let standard_shortcuts = service.native_shortcut_mode
            .load(std::sync::atomic::Ordering::Acquire) == 1;
        if is_main_window
            && standard_shortcuts
            && modifiers.contains(NSEventModifierFlags::Command)
            && !modifiers.intersects(
                NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Shift,
            )
            && event.keyCode() == W_KEY_CODE
        {
            if let Err(error) = app.emit("monitter-close-tab", ()) {
                eprintln!("Could not dispatch native close-tab action: {error}");
            }
            std::ptr::null_mut()
        } else if is_main_window
            && !modifiers.intersects(app_modifier)
            && service
                .native_escape_shield
                .load(std::sync::atomic::Ordering::Acquire)
            && event.keyCode() == ESCAPE_KEY_CODE
        {
            if let Err(error) = app.emit("monitter-native-escape", ()) {
                eprintln!("Could not dispatch native Escape action: {error}");
            }
            std::ptr::null_mut()
        } else {
            event as *const NSEvent as *mut NSEvent
        }
    });

    // AppKit retains the registered monitor until application termination.
    // The callback only has effect while the renderer has armed the shield.
    let _ = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler)
    };
}
