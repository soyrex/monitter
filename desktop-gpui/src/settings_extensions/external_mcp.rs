//! Owner-local external MCP controls. Tokens exist only in transient view state.
use super::*;

#[path = "interaction_review.rs"]
mod review;
use review::InteractionReview;

pub(super) struct ExternalState {
    config: Option<Value>,
    audit: Option<Vec<Value>>,
    review: InteractionReview,
    #[cfg(all(test, feature = "visual-export"))]
    test_review_commands: Option<Vec<(&'static str, Value)>>,
    busy: bool,
    error: Option<String>,
    token: Option<String>,
    token_client_id: Option<String>,
    verification: Entity<InputState>,
    draft: Option<Value>,
    draft_revision: String,
    name: Entity<InputState>,
    projects: Entity<TextareaState>,
    selected_project: Entity<InputState>,
    selected_tasks: Entity<TextareaState>,
    project_search: Entity<InputState>,
    task_search: Entity<InputState>,
    agents: Entity<TextareaState>,
    sandboxes: Entity<TextareaState>,
    max_tasks: Entity<InputState>,
    ssh_hint: Entity<InputState>,
    public_url: Entity<InputState>,
    port: Entity<InputState>,
    direct_port: Entity<InputState>,
    sync_inputs: bool,
    _picker_subscriptions: Vec<Subscription>,
}
impl ExternalState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ExtensionsPane>) -> Self {
        let mut state = Self {
            config: None,
            audit: None,
            review: InteractionReview::default(),
            #[cfg(all(test, feature = "visual-export"))]
            test_review_commands: None,
            busy: false,
            error: None,
            token: None,
            token_client_id: None,
            verification: cx.new(|cx| InputState::new(window, cx).placeholder("Six-digit code")),
            draft: None,
            draft_revision: String::new(),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Client name")),
            projects: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One project ID per line")),
            selected_project: cx.new(|cx| InputState::new(window, cx).placeholder("Project ID")),
            selected_tasks: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One task ID per line")),
            project_search: cx.new(|cx| InputState::new(window, cx).placeholder("Search projects")),
            task_search: cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks")),
            agents: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One agent ID per line")),
            sandboxes: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One sandbox per line")),
            max_tasks: cx.new(|cx| InputState::new(window, cx).placeholder("8")),
            port: cx.new(|cx| InputState::new(window, cx).placeholder("19439")),
            direct_port: cx.new(|cx| InputState::new(window, cx).placeholder("0")),
            ssh_hint: cx.new(|cx| InputState::new(window, cx).placeholder("user@host")),
            public_url: cx
                .new(|cx| InputState::new(window, cx).placeholder("https://mcp.example.com/mcp")),
            sync_inputs: false,
            _picker_subscriptions: Vec::new(),
        };
        for input in [
            &state.project_search,
            &state.task_search,
            &state.selected_project,
        ] {
            state
                ._picker_subscriptions
                .push(cx.observe(input, |_, _, cx| cx.notify()));
        }
        state
            ._picker_subscriptions
            .push(cx.observe(&state.selected_tasks, |_, _, cx| cx.notify()));
        state
    }
}
fn transport_label(value: &Value) -> &str {
    match value.as_str() {
        Some("loopback_http") => "Loopback",
        Some("reverse_proxy_https") => "HTTPS Reverse Proxy",
        Some("direct_lan_ws") => "Direct LAN",
        Some("direct_tailscale_ws") => "Direct Tailscale",
        Some("ssh_tunnel") => "SSH Tunnel (client-reported)",
        Some("cloudflare_e2ee_relay") => "Cloudflare E2EE",
        _ => "",
    }
}

fn ids(value: &str) -> Vec<String> {
    value
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn scope_label(scope: &Value) -> String {
    if scope["mode"] == "selected_tasks" {
        let tasks = scope["task_ids"].as_array().map(|v| v.len()).unwrap_or(0);
        format!(
            "Selected tasks · project {} · {} task IDs",
            text(scope, "project_id"),
            tasks
        )
    } else {
        text(scope, "mode")
    }
}
impl ExtensionsPane {
    fn ext_call(&mut self, command: &'static str, args: Value, cx: &mut Context<Self>) {
        if self.external.busy {
            return;
        }
        #[cfg(all(test, feature = "visual-export"))]
        if let Some(commands) = self.external.test_review_commands.as_mut() {
            commands.push((command, args));
            cx.notify();
            return;
        }
        self.external.busy = true;
        self.external.error = None;
        let service = self.service.clone();
        let (tx, rx) = oneshot::channel();
        if let Err(e) = thread::Builder::new()
            .name("gpui-external-mcp-settings".into())
            .stack_size(STACK)
            .spawn(move || {
                let _ = tx.send(service.invoke(command, args));
            })
        {
            self.external.busy = false;
            self.external.error = Some(e.to_string());
            cx.notify();
            return;
        }
        cx.spawn(async move |pane, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err("External MCP settings worker stopped.".into()));
            let _ = pane.update(cx, |pane, cx| {
                pane.external.busy = false;
                match result {
                    Ok(value) if command == review::READ => {
                        pane.external.review.data = Some(value);
                    }
                    Ok(value) if command == review::WRITE => {
                        pane.external.review.notice = Some(if value["granted"] == true {
                            "Response staged for this client."
                        } else {
                            "Staged response revoked."
                        });
                        if let Some(client) = pane.external.review.client.clone() {
                            pane.ext_review(client, cx);
                        }
                    }
                    Ok(value) if command == "external_mcp_read_audit" => {
                        pane.external.audit = value.as_array().cloned();
                        if pane.external.audit.is_none() {
                            pane.external.error = Some("Invalid activity response.".into());
                        }
                    }
                    Ok(value)
                        if command == "external_mcp_create_client"
                            || command == "external_mcp_rotate_token" =>
                    {
                        pane.external.token = value
                            .get("token")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        pane.external.token_client_id =
                            value["clientId"].as_str().map(str::to_owned);
                        pane.external.config = value.get("config").cloned();
                        pane.external.sync_inputs = pane.external.config.is_some();
                        pane.external.draft = None;
                    }
                    Ok(value) => {
                        if pane.external.review.data.as_ref().is_some_and(|review| {
                            review["revision"] != value["settings"]["revision"]
                        }) {
                            pane.external.review = InteractionReview::default();
                        }
                        pane.external.config = Some(value);
                        pane.external.sync_inputs = true;
                        if command == "external_mcp_update_client" {
                            pane.external.draft = None;
                        }
                    }
                    Err(error) => pane.external.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn ext_revision(&self) -> String {
        self.external
            .config
            .as_ref()
            .map(|v| text(&v["settings"], "revision"))
            .unwrap_or_default()
    }
    fn ext_patch(&mut self, patch: Value, cx: &mut Context<Self>) {
        self.ext_call(
            "external_mcp_save_settings",
            json!({"expectedRevision":self.ext_revision(),"patch":patch}),
            cx,
        );
    }
    fn ext_edit(&mut self, client: Value, window: &mut Window, cx: &mut Context<Self>) {
        Self::set_field(&self.external.name, text(&client, "name"), window, cx);
        Self::set_area(
            &self.external.projects,
            lines(&client["projectScope"], "project_ids"),
            window,
            cx,
        );
        Self::set_field(
            &self.external.selected_project,
            text(&client["projectScope"], "project_id"),
            window,
            cx,
        );
        Self::set_area(
            &self.external.selected_tasks,
            lines(&client["projectScope"], "task_ids"),
            window,
            cx,
        );
        Self::set_area(
            &self.external.agents,
            lines(&client, "allowedAgentIds"),
            window,
            cx,
        );
        Self::set_area(
            &self.external.sandboxes,
            lines(&client, "allowedSandboxes"),
            window,
            cx,
        );
        Self::set_field(
            &self.external.max_tasks,
            client["maxConcurrentTasks"]
                .as_u64()
                .unwrap_or(8)
                .to_string(),
            window,
            cx,
        );
        self.external.draft_revision = self.ext_revision();
        self.external.draft = Some(client);
        self.external.token = None;
        cx.notify();
    }
    fn ext_save(&mut self, cx: &mut Context<Self>) {
        let Some(mut draft) = self.external.draft.clone() else {
            return;
        };
        let name = self.external.name.read(cx).value().trim().to_owned();
        let max = self.external.max_tasks.read(cx).value().parse::<u32>();
        if name.is_empty() || !matches!(max, Ok(1..=1000)) {
            self.external.error =
                Some("Enter a name and a concurrency limit from 1 to 1000.".into());
            cx.notify();
            return;
        }
        let id = text(&draft, "id");
        draft["name"] = json!(name);
        for key in [
            "id",
            "tokenPrefix",
            "createdAt",
            "updatedAt",
            "lastUsedAt",
            "lastTransport",
            "publicKey",
        ] {
            if let Some(object) = draft.as_object_mut() {
                object.remove(key);
            }
        }
        match draft["projectScope"]["mode"].as_str() {
            Some("all_projects") => {}
            Some("allow_list") => {
                draft["projectScope"] = json!({"mode":"allow_list","project_ids":ids(&self.external.projects.read(cx).value())})
            }
            Some("selected_tasks") => {
                let project = self
                    .external
                    .selected_project
                    .read(cx)
                    .value()
                    .trim()
                    .to_owned();
                let tasks = ids(&self.external.selected_tasks.read(cx).value());
                if project.is_empty()
                    || tasks.is_empty()
                    || !matches!(draft["preset"].as_str(), Some("read_only" | "task_runner"))
                {
                    self.external.error = Some("Selected tasks requires one project ID, at least one existing task ID, and the Read only or Task runner preset.".into());
                    cx.notify();
                    return;
                }
                draft["projectScope"] =
                    json!({"mode":"selected_tasks","project_id":project,"task_ids":tasks});
                for key in [
                    "canAnswerQuestions",
                    "canResolveApprovals",
                    "canDeclineFileChanges",
                    "canDeclineApprovals",
                    "allowPermanentRules",
                ] {
                    draft[key] = json!(false);
                }
            }
            _ => {
                self.external.error =
                    Some("Unknown project scope. Choose a supported scope before saving.".into());
                cx.notify();
                return;
            }
        }
        let agents = ids(&self.external.agents.read(cx).value());
        let sandboxes = ids(&self.external.sandboxes.read(cx).value());
        draft["allowedAgentIds"] = if draft["allowedAgentIds"].is_null() {
            Value::Null
        } else {
            json!(agents)
        };
        draft["allowedSandboxes"] = if draft["allowedSandboxes"].is_null() {
            Value::Null
        } else {
            json!(sandboxes)
        };
        draft["maxConcurrentTasks"] = json!(max.unwrap());
        if id.is_empty() {
            self.ext_call(
                "external_mcp_create_client",
                json!({"expectedRevision":self.external.draft_revision,"input":draft}),
                cx,
            );
        } else {
            self.ext_call(
                "external_mcp_update_client",
                json!({"expectedRevision":self.external.draft_revision,"clientId":id,"patch":draft}),
                cx,
            );
        }
    }
    fn ext_relay(&mut self, mut args: Value, cx: &mut Context<Self>) {
        args["expectedRevision"] = json!(self.ext_revision());
        self.ext_call("external_mcp_relay_command", args, cx);
    }
    fn render_remote_pairing(
        &self,
        config: &Value,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let remote = &config["remote"];
        let active = remote["relayConnected"] == true;
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(super::super::note(
                if active {
                    "Relay connected"
                } else {
                    "Relay disconnected. Refresh to check its connection."
                },
                palette,
            ));
        if let Some(error) = remote["relayError"].as_str() {
            section = section.child(ui::error(error.to_owned(), palette));
        }
        if let Some(error) = remote["directError"].as_str() {
            section = section.child(ui::error(error.to_owned(), palette));
        }
        if let Some(urls) = remote["directUrls"].as_array() {
            for url in urls.iter().filter_map(Value::as_str) {
                section = section.child(super::super::note(url.to_owned(), palette));
            }
        }
        if let Some(pin) = remote["pin"].as_str() {
            section = section.child(div().child(format!("Pairing PIN {pin}")))
                .child(super::super::note("Set MONITTER_MCP_TOKEN on the remote machine before running its pairing command.", palette))
                .child(
                ui::button("external-rotate-pin")
                    .label("Rotate PIN")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(|p, _, _, cx| p.ext_relay(json!({"command":"rotatePin"}), cx))),
            );
        }
        if let Some(online) = remote["connectedClientIds"].as_array() {
            section = section.child(super::super::note(
                format!("Connected clients {}", online.len()),
                palette,
            ));
        }
        if let Some(pending) = remote["pending"]
            .as_array()
            .filter(|pending| !pending.is_empty())
        {
            section = section.child(ui::field(
                "Remote verification code",
                "Enter the code shown in the remote terminal to approve the matching request.",
                ui::input(&self.external.verification, palette)
                    .aria_label("Remote verification code"),
                palette,
            ));
            for pending in pending {
                let id = text(pending, "id");
                let client = list(config, "clients")
                    .into_iter()
                    .find(|client| client["id"] == pending["clientId"]);
                let name = client
                    .as_ref()
                    .map(|client| text(client, "name"))
                    .unwrap_or_default();
                let approve = id.clone();
                let reject = id.clone();
                section = section.child(div().flex().flex_wrap().gap(px(8.))
                    .child(format!("{name} · {}", text(pending, "verification")))
                    .child(ui::button(format!("external-approve-{id}")).label("Approve device")
                        .disabled(self.external.busy)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            let verification = p.external.verification.read(cx).value().trim().to_owned();
                            p.ext_relay(json!({"command":"approvePending","id":approve,"verification":verification}), cx);
                        })))
                    .child(ui::button(format!("external-reject-{id}")).label("Reject")
                        .disabled(self.external.busy)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.ext_relay(json!({"command":"rejectPending","id":reject}), cx);
                        }))));
            }
        }
        section.into_any_element()
    }
    pub(super) fn render_external(
        &mut self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut card = ui::card(
            "External MCP Server",
            "Owner-managed access for external clients.",
            palette,
        )
        .gap(px(ui::FIELD_GAP));
        if let Some(error) = &self.external.error {
            card = card.child(ui::error(error.clone(), palette));
        }
        if self.external.config.is_none() {
            return card
                .child(
                    ui::button("external-load")
                        .label("Load External MCP settings")
                        .disabled(self.external.busy)
                        .on_click(cx.listener(|p, _, _, cx| {
                            p.ext_call("external_mcp_get_config", json!({}), cx)
                        })),
                )
                .into_any_element();
        }
        let config = self.external.config.clone().unwrap();
        if self.external.sync_inputs {
            self.external.sync_inputs = false;
            let settings = &config["settings"];
            Self::set_field(
                &self.external.port,
                settings["port"].as_u64().unwrap_or(19439).to_string(),
                window,
                cx,
            );
            Self::set_field(
                &self.external.direct_port,
                settings["directWsPort"].as_u64().unwrap_or(0).to_string(),
                window,
                cx,
            );
            Self::set_field(
                &self.external.ssh_hint,
                settings["sshHint"].as_str().unwrap_or_default().to_owned(),
                window,
                cx,
            );
            Self::set_field(
                &self.external.public_url,
                settings["publicUrl"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                window,
                cx,
            );
        }
        let settings = &config["settings"];
        for (key, label) in [
            ("enabled", "Enable External MCP"),
            ("pausedAll", "Pause all clients"),
            ("relayRendezvousEnabled", "Remote rendezvous (E2EE)"),
            ("bindTailscaleIp", "Bind Tailscale IP for HTTPS reverse proxy"),
        ] {
            let checked = settings[key] == true;
            card = card.child(
                Checkbox::new(format!("external-{key}"))
                    .label(label)
                    .checked(checked)
                    .disabled(
                        self.external.busy
                            || (matches!(key, "relayRendezvousEnabled" | "bindTailscaleIp")
                                && settings["enabled"] != true),
                    )
                    .on_change(cx.listener(move |p, v, _, cx| {
                        p.ext_patch(json!({(key):*v}), cx);
                    })),
            );
        }
        card = card.child(super::super::note(
            format!(
                "Loopback port: {} · Direct WebSocket port: {}",
                settings["port"], settings["directWsPort"]
            ),
            palette,
        ));
        if let Some(ts_bind) = config["transport"]["tailscaleBind"].as_str() {
            card = card.child(super::super::note(
                format!("Tailscale reverse-proxy listener: http://{ts_bind}/mcp"),
                palette,
            ));
        }
        card = card
            .child(ui::field(
                "Loopback port",
                "Enter a port to change it.",
                ui::input(&self.external.port, palette).aria_label("Loopback port"),
                palette,
            ))
            .child(ui::field(
                "Direct WebSocket port",
                "Enter 0 for relay-only operation: inbound direct connections and SSH hints are disabled.",
                ui::input(&self.external.direct_port, palette).aria_label("Direct WebSocket port"),
                palette,
            ))
            .child(
                ui::button("external-save-ports")
                    .label("Save ports")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(|p, _, _, cx| {
                        let port = p.external.port.read(cx).value().parse::<u16>();
                        let direct = p.external.direct_port.read(cx).value().parse::<u16>();
                        if let (Ok(port @ 1..), Ok(direct)) = (port, direct) {
                            if port != direct {
                                p.ext_patch(json!({"port":port,"directWsPort":direct}), cx);
                                return;
                            }
                        }
                        p.external.error = Some("Enter a loopback port from 1 to 65535 and a distinct direct port from 0 to 65535.".into());
                        cx.notify();
                    })),
            );
        card = card
            .child(ui::field(
                "SSH host hint",
                "Shared only within the encrypted rendezvous; disabled when the direct port is 0.",
                ui::input(&self.external.ssh_hint, palette).aria_label("SSH host hint"),
                palette,
            ))
            .child(
                ui::button("external-save-ssh")
                    .label("Save SSH hint")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(|p, _, _, cx| {
                        let value = p.external.ssh_hint.read(cx).value().trim().to_string();
                        p.ext_patch(
                            json!({"sshHint":if value.is_empty(){None}else{Some(value)}}),
                            cx,
                        );
                    })),
            );
        let caddy_host = settings["publicUrl"]
            .as_str()
            .and_then(|u| u.trim().strip_prefix("https://"))
            .and_then(|rest| rest.split('/').next())
            .and_then(|host_port| host_port.split(':').next())
            .filter(|h| !h.is_empty())
            .unwrap_or("mcp.example.com");
        let caddy_upstream = config["transport"]["tailscaleBind"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("100.64.0.1:{}", settings["port"].as_u64().unwrap_or(19439)));
        let caddyfile = format!("{caddy_host} {{\n    reverse_proxy http://{caddy_upstream}\n}}\n");
        card = card
            .child(ui::field(
                "Public HTTPS URL",
                "Reverse-proxied HTTPS endpoint for cloud agents (e.g. https://mcp.example.com/mcp).",
                ui::input(&self.external.public_url, palette).aria_label("Public HTTPS URL"),
                palette,
            ))
            .child(
                ui::button("external-save-public-url")
                    .label("Save HTTPS URL")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(|p, _, _, cx| {
                        let value = p.external.public_url.read(cx).value().trim().to_string();
                        p.ext_patch(
                            json!({"publicUrl":if value.is_empty(){None}else{Some(value)}}),
                            cx,
                        );
                    })),
            )
            .child(
                ui::button("external-copy-caddyfile")
                    .label("Copy Caddyfile snippet")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(caddyfile.clone()))
                    })),
            );
        card = card.child(
            ui::button("external-refresh")
                .label("Refresh")
                .disabled(self.external.busy)
                .on_click(
                    cx.listener(|p, _, _, cx| p.ext_call("external_mcp_get_config", json!({}), cx)),
                ),
        );
        card = card.child(super::super::note(
            format!(
                "Current SSH hint: {}",
                settings["sshHint"].as_str().unwrap_or("None")
            ),
            palette,
        ));
        if settings["enabled"] == true && settings["relayRendezvousEnabled"] == true {
            card = card.child(self.render_remote_pairing(&config, palette, cx));
        }
        if let Some(error) = config["transport"]["loopbackError"].as_str() {
            card = card.child(ui::error(error.to_owned(), palette));
        }
        card = card.child(
            ui::button("external-audit")
                .label("Load recent external activity")
                .disabled(self.external.busy)
                .on_click(cx.listener(|p, _, _, cx| {
                    p.ext_call("external_mcp_read_audit", json!({"limit":50}), cx)
                })),
        );
        if let Some(entries) = &self.external.audit {
            if entries.is_empty() {
                card = card.child(super::super::note("No recent external activity.", palette));
            }
            for entry in entries {
                card = card.child(super::super::note(
                    format!(
                        "{} · {} · {} · {}",
                        entry["ts"]
                            .as_i64()
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                        text(entry, "clientName"),
                        text(entry, "tool"),
                        text(entry, "outcome")
                    ),
                    palette,
                ));
            }
        }
        if let Some(token) = &self.external.token {
            let http = json!({"url":format!("http://127.0.0.1:{}/mcp", settings["port"].as_u64().unwrap_or(19439)),"headers":{"Authorization":format!("Bearer {token}")}}).to_string();
            let url = format!(
                "http://127.0.0.1:{}/mcp",
                settings["port"].as_u64().unwrap_or(19439)
            );
            let stdio = json!({"command":"monitter-mcp","env":{"MONITTER_MCP_URL":url,"MONITTER_MCP_TOKEN":token}}).to_string();
            let copy_http = http.clone();
            let copy_stdio = stdio.clone();
            card = card
                .child(super::super::note(
                    "Copy this token now. It will be shown only once.",
                    palette,
                ))
                .child(div().child(token.clone()))
                .child(super::super::note("HTTP configuration", palette))
                .child(div().child(http))
                .child(
                    ui::button("external-copy-http")
                        .label("Copy HTTP configuration")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_http.clone()))
                        })),
                )
                .child(super::super::note("Local stdio configuration", palette))
                .child(div().child(stdio))
                .child(
                    ui::button("external-copy-stdio")
                        .label("Copy stdio configuration")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_stdio.clone()))
                        })),
                );
            if let Some(public_url) = settings["publicUrl"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let cloud_http = json!({
                    "url": public_url,
                    "headers": {"Authorization": format!("Bearer {token}")}
                })
                .to_string();
                let copy_cloud_http = cloud_http.clone();
                card = card
                    .child(super::super::note("Cloud HTTPS MCP configuration", palette))
                    .child(div().child(cloud_http))
                    .child(
                        ui::button("external-copy-cloud-http")
                            .label("Copy Cloud HTTPS MCP configuration")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_cloud_http.clone(),
                                ))
                            })),
                    );
            }
            if let Some(id) = &self.external.token_client_id {
                let remote = json!({"command":"monitter-mcp","args":["--remote"],"env":{
                    "MONITTER_MCP_CLIENT_ID":id,"MONITTER_MCP_TOKEN":token
                }})
                .to_string();
                card = card.child(
                    ui::button("external-copy-remote")
                        .label("Copy paired remote stdio configuration")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(remote.clone()))
                        })),
                );
            }
            card = card.child(ui::button("external-dismiss-token").label("Done").on_click(
                cx.listener(|p, _, _, cx| {
                    p.external.token = None;
                    p.external.token_client_id = None;
                    cx.notify();
                }),
            ));
        }
        card=card.child(ui::button("external-add").label("Add client").disabled(self.external.busy).on_click(cx.listener(|p,_,window,cx|p.ext_edit(json!({"name":"","preset":"read_only","projectScope":{"mode":"allow_list","project_ids":[]},"canAnswerQuestions":false,"canResolveApprovals":false,"canDeclineFileChanges":false,"canDeclineApprovals":false,"allowPermanentRules":false,"enabled":true,"maxConcurrentTasks":8,"publicKey":null,"expiresAt":null,"allowedAgentIds":null,"allowedSandboxes":null}),window,cx))));
        for client in list(&config, "clients") {
            let id = text(&client, "id");
            let enabled = client["enabled"] == true;
            let connected = config["remote"]["connectedClientIds"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|online| online.as_str() == Some(&id)));
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(format!(
                    "{} · {}… · {}",
                    text(&client, "name"),
                    text(&client, "tokenPrefix"),
                    text(&client, "preset")
                ))
                .child(super::super::note(
                    format!(
                        "Scope: {} · {}{}{}{}{} · Last used: {} · {}",
                        scope_label(&client["projectScope"]),
                        if client["publicKey"].is_string() {
                            "E2EE paired "
                        } else {
                            ""
                        },
                        if connected { "Connected " } else { "" },
                        if client["canAnswerQuestions"] == true {
                            "Questions "
                        } else {
                            ""
                        },
                        if client["canResolveApprovals"] == true {
                            "Approvals "
                        } else {
                            ""
                        },
                        if client["allowPermanentRules"] == true {
                            "Permanent rules"
                        } else {
                            ""
                        },
                        client["lastUsedAt"]
                            .as_i64()
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "Never".into()),
                        transport_label(&client["lastTransport"])
                    ),
                    palette,
                ));
            if let Some(pin) = config["remote"]["pin"].as_str() {
                let enrollment = format!("MONITTER_MCP_CLIENT_ID={id} monitter-mcp --pin {pin}");
                row = row.child(
                    ui::button(format!("external-enroll-{id}"))
                        .label("Copy pairing command")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(enrollment.clone()))
                        })),
                );
            }
            if enabled && settings["enabled"] == true && settings["pausedAll"] != true
                && (client["canAnswerQuestions"] == true || client["canResolveApprovals"] == true)
            {
                let review_client = id.clone();
                row = row.child(ui::button(format!("external-review-{id}"))
                    .debug_selector({
                        let id = id.clone();
                        move || format!("external-review-{id}")
                    })
                    .label("Review pending prompts")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(move |p, _, _, cx| p.ext_review(review_client.clone(), cx))));
            }
            let edit = client.clone();
            row = row.child(
                ui::button(format!("external-edit-{id}"))
                    .label("Edit")
                    .on_click(
                        cx.listener(move |p, _, window, cx| p.ext_edit(edit.clone(), window, cx)),
                    ),
            );
            let toggle = id.clone();
            row=row.child(ui::button(format!("external-toggle-{id}")).label(if enabled {"Pause"}else{"Resume"}).disabled(self.external.busy).on_click(cx.listener(move |p,_,_,cx|p.ext_call("external_mcp_update_client",json!({"expectedRevision":p.ext_revision(),"clientId":toggle,"patch":{"enabled":!enabled}}),cx))));
            let rotate = id.clone();
            row = row.child(
                ui::button(format!("external-rotate-{id}"))
                    .label("Rotate token")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(move |p, _, _, cx| {
                        p.ext_call(
                            "external_mcp_rotate_token",
                            json!({"expectedRevision":p.ext_revision(),"clientId":rotate}),
                            cx,
                        )
                    })),
            );
            if let Some(key) = client["publicKey"].as_str().map(str::to_owned) {
                let client_id = id.clone();
                row = row.child(
                    ui::button(format!("external-device-revoke-{id}"))
                        .label("Unpair device")
                        .disabled(self.external.busy)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.ext_relay(json!({"command":"revokeDevice","clientId":client_id,"publicKey":key}), cx);
                        })),
                );
            }
            let revoke = id.clone();
            row = row.child(
                ui::button(format!("external-revoke-{id}"))
                    .label("Revoke")
                    .disabled(self.external.busy)
                    .on_click(cx.listener(move |p, _, _, cx| {
                        p.ext_call(
                            "external_mcp_delete_client",
                            json!({"expectedRevision":p.ext_revision(),"clientId":revoke}),
                            cx,
                        )
                    })),
            );
            card = card.child(row);
            if self.external.review.client.as_deref() == Some(&id) {
                card = card.child(self.render_interaction_review(palette, cx));
            }
        }
        if let Some(draft) = self.external.draft.clone() {
            card = card.child(ui::field(
                "Client name",
                "",
                ui::input(&self.external.name, palette).aria_label("Client name"),
                palette,
            ));
            for (preset, label) in [
                ("read_only", "Read only"),
                ("task_runner", "Task runner"),
                ("orchestrator", "Orchestrator"),
            ] {
                card = card.child(
                    Checkbox::new(format!("external-preset-{preset}"))
                        .label(label)
                        .checked(draft["preset"] == preset)
                        .disabled(
                            preset == "orchestrator"
                                && draft["projectScope"]["mode"] == "selected_tasks",
                        )
                        .on_change(cx.listener(move |p, v, _, cx| {
                            if *v {
                                if let Some(d) = &mut p.external.draft {
                                    d["preset"] = json!(preset)
                                }
                            }
                            cx.notify();
                        })),
                );
            }
            for (mode, label) in [
                ("allow_list", "Selected projects"),
                ("selected_tasks", "Selected tasks in one project"),
                ("all_projects", "All projects, including future projects"),
            ] {
                card = card.child(
                    Checkbox::new(format!("external-scope-{mode}"))
                        .label(label)
                        .checked(draft["projectScope"]["mode"] == mode)
                        .on_change(cx.listener(move |p, v, _, cx| {
                            if *v {
                                if let Some(d) = &mut p.external.draft {
                                    d["projectScope"] = json!({"mode":mode});
                                    if mode == "selected_tasks" {
                                        if d["preset"] == "orchestrator" {
                                            d["preset"] = json!("read_only");
                                        }
                                        for key in [
                                            "canAnswerQuestions",
                                            "canResolveApprovals",
                                            "canDeclineFileChanges",
                                            "allowPermanentRules",
                                        ] {
                                            d[key] = json!(false);
                                        }
                                    }
                                }
                            }
                            cx.notify();
                        })),
                );
            }
            if draft["projectScope"]["mode"] == "allow_list" {
                card = card.child(ui::field(
                    "Allowed project IDs",
                    "One ID per line; blank grants access to no projects.",
                    ui::textarea(&self.external.projects, palette)
                        .aria_label("Allowed project IDs")
                        .h(px(72.)),
                    palette,
                ));
            }
            if draft["projectScope"]["mode"] == "selected_tasks" {
                let project_query = self.external.project_search.read(cx).value().to_lowercase();
                let selected_project = self
                    .external
                    .selected_project
                    .read(cx)
                    .value()
                    .trim()
                    .to_owned();
                card = card.child(ui::field(
                    "Find a project",
                    "Showing up to 30 matching projects.",
                    ui::input(&self.external.project_search, palette).aria_label("Search projects"),
                    palette,
                ));
                for project in self.snapshot["projects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|project| {
                        let name = text(project, "name").to_lowercase();
                        let id = text(project, "id").to_lowercase();
                        !id.is_empty()
                            && (name.contains(&project_query) || id.contains(&project_query))
                    })
                    .take(30)
                {
                    let id = text(project, "id");
                    let name = text(project, "name");
                    let label = if name.is_empty() { id.clone() } else { name };
                    card = card.child(
                        Checkbox::new(format!("external-project-{id}"))
                            .label(label)
                            .checked(selected_project == id)
                            .on_change(cx.listener(move |p, checked, window, cx| {
                                if *checked {
                                    let changed =
                                        p.external.selected_project.read(cx).value().trim() != id;
                                    Self::set_field(
                                        &p.external.selected_project,
                                        id.clone(),
                                        window,
                                        cx,
                                    );
                                    if changed {
                                        Self::set_area(
                                            &p.external.selected_tasks,
                                            String::new(),
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
                let task_query = self.external.task_search.read(cx).value().to_lowercase();
                let selected_ids = ids(&self.external.selected_tasks.read(cx).value());
                let agents = self.snapshot["agents"].as_array();
                card = card.child(ui::field(
                    "Find a task",
                    "Showing up to 30 matching tasks in the selected project.",
                    ui::input(&self.external.task_search, palette).aria_label("Search tasks"),
                    palette,
                ));
                for task in self.snapshot["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|task| {
                        let agent = text(task, "agentId");
                        let title = text(task, "title").to_lowercase();
                        let id = text(task, "id").to_lowercase();
                        !selected_project.is_empty()
                            && task["projectId"].as_str() == Some(selected_project.as_str())
                            && !id.is_empty()
                            && (title.contains(&task_query) || id.contains(&task_query))
                            && agents.into_iter().flatten().any(|a| {
                                a["id"].as_str() == Some(agent.as_str()) && a["internal"] != true
                            })
                    })
                    .take(30)
                {
                    let id = text(task, "id");
                    let title = text(task, "title");
                    let label = if title.is_empty() { id.clone() } else { title };
                    card = card.child(
                        Checkbox::new(format!("external-task-{id}"))
                            .label(label)
                            .checked(selected_ids.contains(&id))
                            .on_change(cx.listener(move |p, checked, window, cx| {
                                let mut selected = ids(&p.external.selected_tasks.read(cx).value());
                                selected.retain(|value| value != &id);
                                if *checked {
                                    selected.push(id.clone());
                                }
                                Self::set_area(
                                    &p.external.selected_tasks,
                                    selected.join("\n"),
                                    window,
                                    cx,
                                );
                                cx.notify();
                            })),
                    );
                }
                card = card.child(ui::field(
                    "Project ID",
                    "Manual fallback. Only the listed existing tasks in this project are accessible.",
                    ui::input(&self.external.selected_project, palette).aria_label("Project ID"),
                    palette,
                )).child(ui::field(
                    "Allowed task IDs",
                    "Manual fallback: one existing task ID per line. Task runner can list, read, rename, cancel or archive these tasks, and release an already planned build request from an allowed task to the local build queue. It cannot create tasks or run commands.",
                    ui::textarea(&self.external.selected_tasks, palette).aria_label("Allowed task IDs").h(px(72.)),
                    palette,
                ));
                card = card.child(super::super::note("Selected-task grants do not allow answering questions, resolving approvals, or launching agents.", palette));
            }
            if draft["projectScope"]["mode"] != "selected_tasks" {
                for (key, label) in [
                    ("allowedAgentIds", "Restrict agents to allowlist"),
                    ("allowedSandboxes", "Restrict sandboxes to allowlist"),
                ] {
                    card = card.child(
                        Checkbox::new(format!("external-restrict-{key}"))
                            .label(label)
                            .checked(!draft[key].is_null())
                            .on_change(cx.listener(move |p, v, _, cx| {
                                if let Some(d) = &mut p.external.draft {
                                    d[key] = if *v { json!([]) } else { Value::Null };
                                }
                                cx.notify();
                            })),
                    );
                }
                if !draft["allowedAgentIds"].is_null() {
                    card = card.child(ui::field(
                        "Allowed agent IDs",
                        "One per line. An enabled empty allowlist permits no agents.",
                        ui::textarea(&self.external.agents, palette)
                            .aria_label("Allowed agent IDs")
                            .h(px(72.)),
                        palette,
                    ));
                }
                if !draft["allowedSandboxes"].is_null() {
                    card = card.child(ui::field(
                        "Allowed sandboxes",
                        "One per line. An enabled empty allowlist permits no sandboxes.",
                        ui::textarea(&self.external.sandboxes, palette)
                            .aria_label("Allowed sandboxes")
                            .h(px(72.)),
                        palette,
                    ));
                }
                card = card.child(ui::field(
                    "Maximum concurrent tasks",
                    "",
                    ui::input(&self.external.max_tasks, palette)
                        .aria_label("Maximum concurrent tasks"),
                    palette,
                ));
                for (key, label) in [
                    ("canAnswerQuestions", "May submit owner-staged answers"),
                    ("canResolveApprovals", "May submit owner-staged approvals"),
                    (
                        "canDeclineFileChanges",
                        "May decline Codex file changes without review",
                    ),
                    (
                        "canDeclineApprovals",
                        "May decline any live tool approval without review",
                    ),
                    (
                        "allowPermanentRules",
                        "May create permanent approval rules — use with care",
                    ),
                ] {
                    card = card.child(
                        Checkbox::new(format!("external-grant-{key}"))
                            .label(label)
                            .checked(draft[key] == true)
                            .disabled(
                                draft["projectScope"]["mode"] == "selected_tasks"
                                    || matches!(
                                        key,
                                        "canDeclineFileChanges"
                                            | "canDeclineApprovals"
                                            | "allowPermanentRules"
                                    ) && draft["canResolveApprovals"] != true,
                            )
                            .on_change(cx.listener(move |p, v: &bool, _, cx| {
                                if let Some(d) = &mut p.external.draft {
                                    d[key] = json!(*v);
                                    if key == "canResolveApprovals" && !*v {
                                        d["canDeclineFileChanges"] = json!(false);
                                        d["canDeclineApprovals"] = json!(false);
                                        d["allowPermanentRules"] = json!(false);
                                    }
                                }
                                cx.notify();
                            })),
                    );
                }
            }
            card = card
                .child(
                    ui::button("external-save-client")
                        .label("Save client")
                        .disabled(self.external.busy)
                        .on_click(cx.listener(|p, _, _, cx| p.ext_save(cx))),
                )
                .child(
                    ui::button("external-cancel-client")
                        .label("Cancel")
                        .on_click(cx.listener(|p, _, _, cx| {
                            p.external.draft = None;
                            cx.notify();
                        })),
                );
        }
        card.into_any_element()
    }
}
