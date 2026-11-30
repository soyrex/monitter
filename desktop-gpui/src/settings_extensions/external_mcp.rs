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
    agents: Entity<TextareaState>,
    sandboxes: Entity<TextareaState>,
    max_tasks: Entity<InputState>,
    ssh_hint: Entity<InputState>,
    port: Entity<InputState>,
    direct_port: Entity<InputState>,
}
impl ExternalState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ExtensionsPane>) -> Self {
        Self {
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
            agents: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One agent ID per line")),
            sandboxes: cx
                .new(|cx| TextareaState::new(window, cx).placeholder("One sandbox per line")),
            max_tasks: cx.new(|cx| InputState::new(window, cx).placeholder("8")),
            port: cx.new(|cx| InputState::new(window, cx).placeholder("19439")),
            direct_port: cx.new(|cx| InputState::new(window, cx).placeholder("19440")),
            ssh_hint: cx.new(|cx| InputState::new(window, cx).placeholder("user@host")),
        }
    }
}
fn transport_label(value: &Value) -> &str {
    match value.as_str() {
        Some("loopback_http") => "Loopback",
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
                        pane.external.draft = None;
                    }
                    Ok(value) => {
                        if pane.external.review.data.as_ref().is_some_and(|review| {
                            review["revision"] != value["settings"]["revision"]
                        }) {
                            pane.external.review = InteractionReview::default();
                        }
                        pane.external.config = Some(value);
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
        if draft["projectScope"]["mode"] != "all_projects" {
            draft["projectScope"] = json!({"mode":"allow_list","project_ids":ids(&self.external.projects.read(cx).value())});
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
        let settings = &config["settings"];
        for (key, label) in [
            ("enabled", "Enable External MCP"),
            ("pausedAll", "Pause all clients"),
            ("relayRendezvousEnabled", "Remote rendezvous (E2EE)"),
        ] {
            let checked = settings[key] == true;
            card = card.child(
                Checkbox::new(format!("external-{key}"))
                    .label(label)
                    .checked(checked)
                    .disabled(
                        self.external.busy
                            || (key == "relayRendezvousEnabled" && settings["enabled"] != true),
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
        card = card
            .child(ui::field(
                "Loopback port",
                "Enter a port to change it.",
                ui::input(&self.external.port, palette).aria_label("Loopback port"),
                palette,
            ))
            .child(ui::field(
                "Direct WebSocket port",
                "Enter a port to change it.",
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
                        if let (Ok(port @ 1..), Ok(direct @ 1..)) = (port, direct) {
                            if port != direct {
                                p.ext_patch(json!({"port":port,"directWsPort":direct}), cx);
                                return;
                            }
                        }
                        p.external.error = Some("Enter two distinct ports from 1 to 65535.".into());
                        cx.notify();
                    })),
            );
        card = card
            .child(ui::field(
                "SSH host hint",
                "Shared only within the encrypted rendezvous.",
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
                        text(&client["projectScope"], "mode"),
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
            card = card.child(
                Checkbox::new("external-all-projects")
                    .label("All projects, including future projects")
                    .checked(draft["projectScope"]["mode"] == "all_projects")
                    .on_change(cx.listener(|p, v, _, cx| {
                        if let Some(d) = &mut p.external.draft {
                            d["projectScope"] = if *v {
                                json!({"mode":"all_projects"})
                            } else {
                                json!({"mode":"allow_list","project_ids":[]})
                            };
                        }
                        cx.notify();
                    })),
            );
            if draft["projectScope"]["mode"] != "all_projects" {
                card = card.child(ui::field(
                    "Allowed project IDs",
                    "One ID per line; blank grants access to no projects.",
                    ui::textarea(&self.external.projects, palette)
                        .aria_label("Allowed project IDs")
                        .h(px(72.)),
                    palette,
                ));
            }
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
            card = card
                .child(ui::field(
                    "Allowed agent IDs",
                    "One per line. An enabled empty allowlist permits no agents.",
                    ui::textarea(&self.external.agents, palette)
                        .aria_label("Allowed agent IDs")
                        .h(px(72.)),
                    palette,
                ))
                .child(ui::field(
                    "Allowed sandboxes",
                    "One per line. An enabled empty allowlist permits no sandboxes.",
                    ui::textarea(&self.external.sandboxes, palette)
                        .aria_label("Allowed sandboxes")
                        .h(px(72.)),
                    palette,
                ))
                .child(ui::field(
                    "Maximum concurrent tasks",
                    "",
                    ui::input(&self.external.max_tasks, palette)
                        .aria_label("Maximum concurrent tasks"),
                    palette,
                ));
            for (key, label) in [
                ("canAnswerQuestions", "May submit owner-staged answers"),
                ("canResolveApprovals", "May submit owner-staged approvals"),
                ("canDeclineFileChanges", "May decline Codex file changes without review"),
                ("canDeclineApprovals", "May decline any live tool approval without review"),
                (
                    "allowPermanentRules",
                    "May create permanent approval rules — use with care",
                ),
            ] {
                card = card.child(
                    Checkbox::new(format!("external-grant-{key}"))
                        .label(label)
                        .checked(draft[key] == true)
                        .disabled(matches!(key, "canDeclineFileChanges" | "canDeclineApprovals" | "allowPermanentRules") && draft["canResolveApprovals"] != true)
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
