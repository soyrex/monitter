//! Owner-only Sites controls. Staging and publication are deliberately separate:
//! the manifest and revision returned by the service are the publication input.
use crate::design::ui_scaled_px as px;
use gpui_kit::{
    component::{
        Disableable,
        button::*,
        input::{Input, InputState},
    },
    prelude::*,
    *,
};
use monitter_lib::{
    experimental_desktop::DesktopService,
    sites::{SitesAction, SitesState},
};
use serde_json::Value;

const TASK_LIMIT: usize = 40;
const DAY_MS: u64 = 86_400_000;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Expiry {
    Never,
    Days(u64),
    Keep(u64),
}
impl Expiry {
    fn at(self, now: u64) -> u64 {
        match self {
            Self::Never => 0,
            Self::Days(days) => now.saturating_add(days.saturating_mul(DAY_MS)),
            Self::Keep(date) => date,
        }
    }
}
fn local_tasks(snapshot: &Value, active: Option<&str>) -> Vec<Value> {
    let hosts = snapshot["hosts"].as_array().cloned().unwrap_or_default();
    let mut tasks: Vec<Value> = snapshot["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|task| {
            task["id"].as_str().is_some()
                && hosts
                    .iter()
                    .any(|host| host["kind"] == "local" && host["id"] == task["hostId"])
        })
        .map(|task| serde_json::json!({"id": task["id"], "title": task["title"], "updatedAt": task["updatedAt"]}))
        .collect();
    tasks.sort_by_key(|task| {
        (
            std::cmp::Reverse(task["id"].as_str() == active),
            std::cmp::Reverse(task["updatedAt"].as_i64().unwrap_or(0)),
        )
    });
    tasks.truncate(TASK_LIMIT);
    tasks
}
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn format_expiry(date: u64) -> String {
    i64::try_from(date)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M %Z")
                .to_string()
        })
        .unwrap_or_else(|| "date outside display range".into())
}

pub struct SitesPane {
    service: DesktopService,
    tasks: Vec<Value>,
    state: Option<SitesState>,
    selected: Option<String>,
    task_id: Option<String>,
    path: Entity<InputState>,
    title: Entity<InputState>,
    slug: Entity<InputState>,
    hostname: Entity<InputState>,
    password: Entity<InputState>,
    expiry: Expiry,
    active_task: Option<String>,
    busy: bool,
    error: Option<String>,
    show_tasks: bool,
    show_domain: bool,
    reset_fields: bool,
    confirm: Option<&'static str>,
}
impl SitesPane {
    pub fn new(
        service: DesktopService,
        snapshot: &Value,
        active_task: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tasks = local_tasks(snapshot, active_task.as_deref());
        let task_id = tasks
            .first()
            .and_then(|task| task["id"].as_str())
            .map(str::to_owned);
        let mut pane = Self {
            service,
            tasks,
            state: None,
            selected: None,
            task_id,
            active_task,
            path: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. site or report.html")),
            title: cx.new(|cx| InputState::new(window, cx).placeholder("Site title")),
            slug: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Blank for random unlisted address")
            }),
            hostname: cx
                .new(|cx| InputState::new(window, cx).placeholder("Blank for default host")),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder("Optional password")
            }),
            expiry: Expiry::Never,
            busy: false,
            error: None,
            show_tasks: false,
            show_domain: false,
            reset_fields: false,
            confirm: None,
        };
        pane.startup_service_ready(cx);
        pane
    }
    // A cached workspace can restore this pane before the owner session unlocks.
    // Wait for authorization and only load the list. Never replay a mutation.
    pub fn startup_service_ready(&mut self, cx: &mut Context<Self>) {
        if self.service.workspace_commands_ready() && self.state.is_none() && !self.busy {
            self.request(SitesAction::List, false, cx);
        }
    }
    pub fn set_snapshot(
        &mut self,
        snapshot: &Value,
        active_task: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.active_task = active_task;
        let tasks = local_tasks(snapshot, self.active_task.as_deref());
        if self.tasks != tasks {
            self.tasks = tasks;
            cx.notify();
        }
    }
    fn request(&mut self, action: SitesAction, open_preview: bool, cx: &mut Context<Self>) {
        let creating = matches!(&action, SitesAction::Stage { site_id: None, .. });
        let publishing = matches!(&action, SitesAction::Publish { .. });
        let removing = matches!(&action, SitesAction::Remove { .. });
        let known_ids: Vec<String> = self
            .state
            .as_ref()
            .map(|state| state.sites.iter().map(|site| site.id.clone()).collect())
            .unwrap_or_default();
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;

        self.confirm = None;
        let service = self.service.clone();
        let task = cx
            .background_executor()
            .spawn(async move { service.sites(action) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(state) => {
                        if open_preview {
                            if let Some(url) = &state.preview_url {
                                cx.open_url(url);
                            } else {
                                view.error =
                                    Some("Preview URL was not returned by the service.".into());
                            }
                        }
                        if creating {
                            let added: Vec<_> = state
                                .sites
                                .iter()
                                .filter(|site| !known_ids.contains(&site.id))
                                .collect();
                            if added.len() == 1 {
                                view.selected = Some(added[0].id.clone());
                            }
                        }
                        if removing {
                            view.selected = None;
                            view.reset_fields = true;
                        }
                        if publishing {
                            if let Some(site) = state
                                .sites
                                .iter()
                                .find(|site| Some(&site.id) == view.selected.as_ref())
                            {
                                view.expiry = if site.expires_at == 0 {
                                    Expiry::Never
                                } else {
                                    Expiry::Keep(site.expires_at)
                                };
                            }
                        }
                        view.state = Some(state);
                        if publishing {
                            cx.spawn(async move |view, cx| {
                                for delay in [2, 3, 5] {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_secs(delay))
                                        .await;
                                    let _ = view.update(cx, |view, cx| {
                                        if !view.busy
                                            && view.state.as_ref().is_some_and(|state| {
                                                state
                                                    .sites
                                                    .iter()
                                                    .any(|site| site.status == "Connecting")
                                            })
                                        {
                                            view.request(SitesAction::List, false, cx);
                                        }
                                    });
                                }
                            })
                            .detach();
                        }
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn select(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = id.clone();
        self.show_tasks = false;
        self.confirm = None;
        self.error = None;

        let site = self.state.as_ref().and_then(|state| {
            state
                .sites
                .iter()
                .find(|site| Some(&site.id) == id.as_ref())
        });
        self.task_id = site.map(|site| site.task_id.clone()).or_else(|| {
            self.tasks
                .first()
                .and_then(|t| t["id"].as_str())
                .map(str::to_owned)
        });
        let path = site.map(|site| site.path.clone()).unwrap_or_default();
        let title = site.map(|site| site.title.clone()).unwrap_or_default();
        let slug = site.map(|site| site.slug.clone()).unwrap_or_default();
        let host = site.map(|site| site.hostname.clone()).unwrap_or_default();
        self.expiry = site
            .filter(|site| site.expires_at != 0)
            .map(|site| Expiry::Keep(site.expires_at))
            .unwrap_or(Expiry::Never);
        self.path.update(cx, |v, cx| v.set_value(path, window, cx));
        self.title
            .update(cx, |v, cx| v.set_value(title, window, cx));
        self.slug.update(cx, |v, cx| v.set_value(slug, window, cx));
        self.hostname
            .update(cx, |v, cx| v.set_value(host, window, cx));
        self.password
            .update(cx, |v, cx| v.set_value("", window, cx));
        cx.notify();
    }
    fn stage(&mut self, cx: &mut Context<Self>) {
        let Some(task_id) = self.task_id.clone() else {
            self.error = Some("Choose a task first.".into());
            cx.notify();
            return;
        };
        let path = self.path.read(cx).value().to_string();
        let title = self.title.read(cx).value().to_string();
        if path.trim().is_empty() || title.trim().is_empty() {
            self.error = Some("Enter a title and a task-relative path.".into());
            cx.notify();
            return;
        }
        self.request(
            SitesAction::Stage {
                task_id,
                path,
                title,
                site_id: self.selected.clone(),
            },
            false,
            cx,
        );
    }
    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(site) = self.state.as_ref().and_then(|state| {
            state
                .sites
                .iter()
                .find(|s| Some(&s.id) == self.selected.as_ref())
        }) else {
            return;
        };
        let expires_at = self.expiry.at(now_ms());
        let action = SitesAction::Publish {
            site_id: site.id.clone(),
            revision: site.revision.clone(),
            slug: self.slug.read(cx).value().to_string(),
            hostname: self.hostname.read(cx).value().to_string(),
            password: self.password.read(cx).value().to_string(),
            expires_at,
        };
        self.password
            .update(cx, |v, cx| v.set_value("", window, cx));
        self.request(action, false, cx);
    }
}
impl Render for SitesPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.reset_fields) {
            self.select(None, window, cx);
        }
        let mut list = div()
            .id("sites-list")
            .w(px(220.))
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(
                Button::new("sites-new")
                    .primary()
                    .label("New site")
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, w, cx| v.select(None, w, cx))),
            )
            .child(
                Button::new("sites-refresh")
                    .label("Refresh status")
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, _, cx| v.request(SitesAction::List, false, cx))),
            );
        if let Some(state) = &self.state {
            for site in &state.sites {
                let id = site.id.clone();
                let label = format!(
                    "{}{} · {}",
                    if self.selected.as_ref() == Some(&id) {
                        "• "
                    } else {
                        ""
                    },
                    site.title,
                    site.status
                );
                list = list.child(
                    Button::new(SharedString::from(format!("site-{id}")))
                        .label(label)
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(move |v, _, w, cx| v.select(Some(id.clone()), w, cx)),
                        ),
                );
            }
        }
        let mut body = div().flex().flex_col().w_full().gap_2().p_4()
            .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Sites"))
            .child("Stage a file or dedicated site folder from a local task. Review the exact draft before publishing.");
        if let Some(state) = &self.state {
            body = body.child(div().text_size(px(13.)).child(
                if let Some(error) = &state.configuration_error {
                    error.clone()
                } else if state.paused {
                    "All sites paused".to_owned()
                } else if state.configured {
                    format!("Publishing through {}", state.default_host)
                } else {
                    "Drafts and previews are available. Configure sites/relay.json to publish."
                        .to_owned()
                },
            ));
            let paused = state.paused;
            list = list.child(
                Button::new("sites-pause")
                    .label(if paused {
                        "Resume all sites"
                    } else {
                        "Pause all sites"
                    })
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.request(SitesAction::Pause { paused: !paused }, false, cx)
                    })),
            );
            list = list.child(
                div().debug_selector(|| "sites-domain-help".into()).child(
                    Button::new("sites-domain-help")
                        .w_full()
                        .label("Custom domains")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.show_domain = !v.show_domain;
                            cx.notify();
                        })),
                ),
            );
            if self.show_domain && !state.default_host.is_empty() {
                body = body.child(format!("Register your hostname with the relay operator for HTTPS. If they use CNAME routing, point it to their target (normally {}).", state.default_host));
            }
            if self.show_domain && !state.publisher_id.is_empty() {
                let publisher = state.publisher_id.clone();
                let host = self.hostname.read(cx).value().trim().to_ascii_lowercase();
                let target = if host.is_empty() || host == state.default_host {
                    "<your-subdomain>"
                } else {
                    host.as_str()
                };
                body = body
                    .child(format!(
                        "Set the TXT record at _monitter.{target} to your publisher ID. The ID begins with {}…",
                        &publisher[..12.min(publisher.len())]
                    ))
                    .child(
                        Button::new("sites-copy-publisher")
                            .label("Copy verification ID")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(publisher.clone()))
                            }),
                    );
            }
        }
        let task_title = self
            .tasks
            .iter()
            .find(|t| t["id"].as_str() == self.task_id.as_deref())
            .and_then(|t| t["title"].as_str())
            .unwrap_or("Choose a local task")
            .to_owned();
        if self.selected.is_none() {
            body = body.child(
                Button::new("sites-task-menu")
                    .label(format!("Task   ·   {task_title}   ▾"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.show_tasks = !v.show_tasks;
                        cx.notify();
                    })),
            );
        }
        if self.selected.is_none() && self.show_tasks {
            let mut menu = div().flex().flex_col().gap_1();
            for task in &self.tasks {
                let Some(id) = task["id"].as_str() else {
                    continue;
                };
                let id = id.to_owned();
                let title = task["title"].as_str().unwrap_or(&id).to_owned();
                let label = format!(
                    "{}{}",
                    if self.task_id.as_ref() == Some(&id) {
                        "• "
                    } else {
                        ""
                    },
                    title
                );
                menu = menu.child(
                    Button::new(SharedString::from(format!("sites-task-{id}")))
                        .label(label)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.task_id = Some(id.clone());
                            v.show_tasks = false;
                            cx.notify();
                        })),
                );
            }
            body = body.child(
                div()
                    .id("sites-task-picker")
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .child(menu),
            );
        }
        body = body
            .child("Title")
            .child(Input::new(&self.title).disabled(self.busy))
            .child("Task-relative file or dedicated folder")
            .child(Input::new(&self.path).disabled(self.busy))
            .child(
                Button::new("sites-stage")
                    .label(if self.selected.is_some() {
                        "Restage draft"
                    } else {
                        "Stage draft"
                    })
                    .disabled(self.busy)
                    .on_click(cx.listener(|v, _, _, cx| v.stage(cx))),
            );
        if let Some(site) = self.state.as_ref().and_then(|state| {
            state
                .sites
                .iter()
                .find(|s| Some(&s.id) == self.selected.as_ref())
        }) {
            let id = site.id.clone();
            let revision = site.revision.clone();
            let bytes: u64 = site.files.iter().map(|file| file.bytes).sum();
            body = body.child(
                div()
                    .mt_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{}   ·   {} files   ·   {:.1} KB",
                        site.status,
                        site.files.len(),
                        bytes as f64 / 1024.
                    )),
            );
            if let Some(live) = &site.published {
                if live != &site.revision {
                    body = body.child("This draft differs from the published version.");
                }
            }
            let mut files = div().flex().flex_col().gap_1().text_size(px(13.));
            for file in &site.files {
                files = files.child(
                    div()
                        .flex()
                        .justify_between()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(file.path.clone()))
                        .child(format!("{} bytes", file.bytes)),
                );
            }
            body = body.child(
                div()
                    .id("sites-manifest")
                    .debug_selector(|| "sites-manifest".into())
                    .max_h(px(156.))
                    .overflow_y_scroll()
                    .child(files),
            );
            let preview_id = id.clone();
            let preview_rev = revision.clone();
            body = body.child(
                Button::new("sites-preview")
                    .label("Preview draft")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.request(
                            SitesAction::Preview {
                                site_id: preview_id.clone(),
                                revision: preview_rev.clone(),
                            },
                            true,
                            cx,
                        )
                    })),
            );
            body = body
                .child("Address slug (blank keeps your address or creates a random one)")
                .child(Input::new(&self.slug).disabled(self.busy))
                .child("Custom hostname (optional)")
                .child(Input::new(&self.hostname).disabled(self.busy))
                .child(if site.protected {
                    "Password protected (leave blank to keep current password)"
                } else {
                    "Password (optional)"
                })
                .child(Input::new(&self.password).disabled(self.busy))
                .child("Expiry");
            let mut choices = div().flex().flex_wrap().gap_1();
            for (expiry, label) in [
                (Expiry::Never, "Never"),
                (Expiry::Days(1), "1 day"),
                (Expiry::Days(7), "7 days"),
                (Expiry::Days(30), "30 days"),
            ] {
                let selected = self.expiry == expiry;
                choices = choices.child(
                    Button::new(SharedString::from(format!("sites-expiry-{label}")))
                        .when(selected, |b| b.primary())
                        .label(format!("{}{}", if selected { "• " } else { "" }, label))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.expiry = expiry;
                            cx.notify();
                        })),
                );
            }
            body = body.child(choices);
            if let Expiry::Keep(date) = self.expiry {
                body = body.child(format!("Keeping existing expiry: {}", format_expiry(date)));
            } else if site.expires_at != 0 {
                let date = site.expires_at;
                body = body.child(
                    Button::new("sites-expiry-keep")
                        .label("Keep existing date")
                        .disabled(self.busy)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.expiry = Expiry::Keep(date);
                            cx.notify();
                        })),
                );
            }
            if let Some(url) = &site.url {
                let copy = url.clone();
                body = body.child(format!("Site address · {url}")).child(
                    Button::new("sites-copy-url")
                        .disabled(site.status != "Published")
                        .label("Copy link")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                        }),
                );
            }
            if self.confirm == Some("publish") {
                body = body
                    .child(format!(
                        "Publish the reviewed files from draft {:.8}? Anyone with the link and any required password can view them.", revision
                    ))
                    .child(
                        Button::new("sites-confirm-publish").primary()
                            .label("Confirm publish")
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, w, cx| v.publish(w, cx))),
                    )
                    .child(
                        Button::new("sites-cancel-publish")
                            .label("Cancel")
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.confirm = None;
                                cx.notify();
                            })),
                    );
            } else {
                body = body.child(
                    Button::new("sites-publish")
                        .primary()
                        .label(if site.published.is_some() {
                            "Review and republish"
                        } else {
                            "Review and publish"
                        })
                        .disabled(self.busy)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.confirm = Some("publish");
                            cx.notify();
                        })),
                );
            }
            if site.published.is_none() {
                if self.confirm == Some("remove") {
                    let remove_id = id.clone();
                    body = body
                        .child("Remove this draft and its saved revisions?")
                        .child(
                            Button::new("sites-confirm-remove")
                                .label("Confirm remove draft")
                                .disabled(self.busy)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.request(
                                        SitesAction::Remove {
                                            site_id: remove_id.clone(),
                                        },
                                        false,
                                        cx,
                                    )
                                })),
                        )
                        .child(Button::new("sites-cancel-remove").label("Cancel").on_click(
                            cx.listener(|v, _, _, cx| {
                                v.confirm = None;
                                cx.notify();
                            }),
                        ));
                } else {
                    body = body.child(
                        Button::new("sites-remove")
                            .label("Remove draft")
                            .disabled(self.busy)
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.confirm = Some("remove");
                                cx.notify();
                            })),
                    );
                }
            }
            if let Some(previous) = &site.previous {
                let rollback_id = id.clone();
                let previous = previous.clone();
                body = body.child(
                    Button::new("sites-rollback")
                        .label("Rollback to previous revision")
                        .disabled(self.busy)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.request(
                                SitesAction::Rollback {
                                    site_id: rollback_id.clone(),
                                    revision: previous.clone(),
                                },
                                false,
                                cx,
                            )
                        })),
                );
            }
            if site.published.is_some() {
                let unpublish_id = id.clone();
                body = body.child(
                    Button::new("sites-unpublish")
                        .label("Unpublish")
                        .disabled(self.busy)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.request(
                                SitesAction::Unpublish {
                                    site_id: unpublish_id.clone(),
                                },
                                false,
                                cx,
                            )
                        })),
                );
            }
        } else if self.selected.is_none() {
            body = body
                .child("After staging, select the draft in the Sites list to review its manifest.");
        }
        if self.busy {
            body = body.child("Working…");
        }
        if let Some(error) = &self.error {
            body = body.child(div().text_color(rgb(0xd65b5b)).child(error.clone()));
        }

        div()
            .size_full()
            .flex()
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && view.confirm.is_some() {
                    view.confirm = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(list)
            .child(
                div()
                    .id("sites-editor")
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, Expiry, TASK_LIMIT, local_tasks};
    use serde_json::json;
    #[test]
    fn expiry_presets_preserve_existing_date_and_use_publish_time() {
        assert_eq!(Expiry::Keep(123).at(999), 123);
        assert_eq!(Expiry::Never.at(999), 0);
        assert_eq!(Expiry::Days(7).at(100), 100 + 7 * DAY_MS);
        assert_eq!(Expiry::Days(30).at(u64::MAX), u64::MAX);
    }
    #[test]
    fn task_choices_are_local_bounded_and_prefer_active() {
        let tasks: Vec<_> = (0..50)
            .map(|n| json!({"id":n.to_string(), "hostId":"local", "updatedAt":n}))
            .chain(std::iter::once(
                json!({"id":"remote", "hostId":"ssh", "updatedAt":100}),
            ))
            .collect();
        let snapshot = json!({"hosts":[{"id":"local","kind":"local"},{"id":"ssh","kind":"ssh"}],"tasks":tasks});
        let result = local_tasks(&snapshot, Some("0"));
        assert_eq!(result.len(), TASK_LIMIT);
        assert_eq!(result[0]["id"], "0");
        assert!(result.iter().all(|task| task["id"] != "remote"));
    }

    #[gpui_kit::test]
    fn mounted_review_and_domain_help(cx: &mut gpui_kit::TestAppContext) {
        use super::{DesktopService, SitesPane};
        use gpui_kit::{AppContext as _, component::Root, px, size};
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let mut saved = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| SitesPane::new(
                DesktopService::pending(),
                &json!({"hosts":[{"id":"local","kind":"local"}],"tasks":[{"id":"a","hostId":"local","title":"Notes"}]}),
                Some("a".into()), window, cx,
            ));
            saved = Some(pane.clone());
            Root::new(pane,window,cx)
        });
        let pane = saved.unwrap();
        visual.run_until_parked();
        visual.update(|window,cx| pane.update(cx, |pane,cx| {
            assert!(pane.error.is_none(), "must defer listing until the service is ready");
            assert!(!pane.busy);
            pane.state = Some(serde_json::from_value(json!({
                "paused":false, "configured":true, "publisherId":"a".repeat(64), "defaultHost":"s.monitter.com",
                "sites":[{"id":"demo","taskId":"a","title":"Demo","path":"dist","revision":"12345678",
                  "files":[{"path":"index.html","bytes":123,"mime":"text/html","sha256":"a".repeat(64)}],
                  "slug":"demo","hostname":"share.example.com","expiresAt":0,"protected":false,"status":"Draft"}]
            })).unwrap());
            pane.select(Some("demo".into()), window, cx);
        }));
        for width in [640., 1120.] {
            visual.simulate_resize(size(px(width), px(920.)));
            visual.update(|window, cx| window.draw(cx).clear(cx));
            let manifest = visual.debug_bounds("sites-manifest").unwrap();
            assert!(manifest.size.width > px(200.) && manifest.size.height > px(5.));
            assert!(manifest.left() >= px(180.) && manifest.right() <= px(width));
        }
        let help = visual.debug_bounds("sites-domain-help").unwrap();
        visual.simulate_click(help.center(), Default::default());
        visual.run_until_parked();
        visual.update(|_, cx| {
            pane.update(cx, |pane, cx| {
                assert!(pane.show_domain);
                assert_eq!(pane.hostname.read(cx).value().to_string(), "share.example.com");
                assert!(pane.confirm.is_none());
                assert!(!pane.busy);
            })
        });
    }
}
