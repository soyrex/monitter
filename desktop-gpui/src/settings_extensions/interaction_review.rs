//! Retained owner-only review controls for the selected external MCP client.
use super::*;
use std::collections::{HashMap, HashSet};

pub(super) const READ: &str = "external_mcp_review_interactions";
pub(super) const WRITE: &str = "external_mcp_set_interaction_grant";

#[derive(Default)]
pub(super) struct InteractionReview {
    pub(super) client: Option<String>,
    pub(super) data: Option<Value>,
    pub(super) notice: Option<&'static str>,
    selected: Option<Value>,
    answers: HashMap<String, Entity<InputState>>,
    choices: HashMap<String, HashSet<usize>>,
}

fn stage_args(review: &Value, request: &Value, resolution: Value) -> Value {
    json!({
        "clientId":review["clientId"], "expectedRevision":review["revision"],
        "taskId":request["taskId"], "interactionId":request["id"], "resolution":resolution
    })
}

fn decision_label(decision: &str) -> Option<&'static str> {
    match decision {
        "approve_once" => Some("Stage one-time approval"),
        "approve_session" => Some("Stage session approval"),
        "approve_always" => Some("Stage saved approval rule"),
        "deny" => Some("Stage denial"),
        _ => None,
    }
}

impl ExtensionsPane {
    pub(super) fn ext_review(&mut self, client: String, cx: &mut Context<Self>) {
        if self.external.busy {
            return;
        }
        let notice = self.external.review.notice.take();
        self.external.review = InteractionReview {
            client: Some(client.clone()),
            notice,
            ..Default::default()
        };
        self.ext_call(READ, json!({"clientId":client}), cx);
    }

    fn review_prompt(&mut self, request: Value, window: &mut Window, cx: &mut Context<Self>) {
        let review = &mut self.external.review;
        review.answers = list(&request, "questions")
            .into_iter()
            .map(|question| {
                let key = text(&question, "id");
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Enter an answer"));
                (key, input)
            })
            .collect();
        review.choices.clear();
        review.selected = Some(request);
        review.notice = None;
        cx.notify();
    }

    fn stage_interaction(&mut self, resolution: Value, cx: &mut Context<Self>) {
        let review = &self.external.review;
        if let (Some(data), Some(request)) = (&review.data, &review.selected) {
            self.ext_call(WRITE, stage_args(data, request, resolution), cx);
        }
    }

    fn stage_answers(&mut self, cx: &mut Context<Self>) {
        let review = &self.external.review;
        let Some(request) = &review.selected else {
            return;
        };
        let mut answers: HashMap<_, _> = review
            .answers
            .iter()
            .map(|(id, input)| (id.clone(), input.read(cx).value().to_string()))
            .collect();
        let mut selections = HashMap::new();
        for question in list(request, "questions") {
            let key = text(&question, "id");
            let selected: Vec<_> = list(&question, "options")
                .into_iter()
                .enumerate()
                .filter(|(index, _)| {
                    review
                        .choices
                        .get(&key)
                        .is_some_and(|choices| choices.contains(index))
                })
                .map(|(_, option)| text(&option, "label"))
                .collect();
            if question["selectionMode"] == "multiple" {
                selections.insert(key, selected);
            } else if let Some(label) = selected.into_iter().next() {
                let entry = answers.entry(key).or_default();
                if entry.trim().is_empty() {
                    *entry = label;
                }
            }
        }
        match crate::interactions::input::questions_response(
            &json!({"questions":request["questions"]}),
            &answers,
            &selections,
        ) {
            Ok(response) => self.stage_interaction(response, cx),
            Err(error) => {
                self.external.error = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn render_interaction_review(
        &self,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let review = &self.external.review;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.line));
        if let Some(notice) = review.notice {
            panel = panel.child(super::super::super::note(notice, palette));
        }
        let Some(data) = &review.data else {
            if self.external.busy {
                panel = panel.child(super::super::super::note(
                    "Loading pending prompts…",
                    palette,
                ));
            }
            return panel.into_any_element();
        };
        let mut heading = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(format!("Pending prompts for {}", text(data, "clientName")));
        if let Some(client) = &review.client {
            let client = client.clone();
            heading = heading.child(
                ui::button("external-refresh-prompts")
                    .label("Refresh prompts")
                    .disabled(self.external.busy)
                    .on_click(
                        cx.listener(move |pane, _, _, cx| pane.ext_review(client.clone(), cx)),
                    ),
            );
        }
        heading = heading.child(
            ui::button("external-close-review")
                .label("Close review")
                .disabled(self.external.busy)
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.external.review = InteractionReview::default();
                    cx.notify();
                })),
        );
        panel = panel.child(heading).child(super::super::super::note(
            "A staged response is available to this client for up to five minutes. Handle purchase approval and sensitive requests directly in the chat.",
            palette,
        ));
        let prompts = list(data, "interactions");
        if prompts.is_empty() {
            return panel
                .child(super::super::super::note(
                    "No prompts available for delegation.",
                    palette,
                ))
                .into_any_element();
        }
        for prompt in prompts {
            let id = text(&prompt, "id");
            let label = if prompt["grantExpiresAt"].is_i64() {
                "Manage staged response"
            } else {
                "Review prompt"
            };
            panel = panel.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(text(&prompt, "taskTitle"))
                    .child(
                        ui::button(format!("external-prompt-{id}"))
                            .label(label)
                            .debug_selector({
                                let id = id.clone();
                                move || format!("external-prompt-{id}")
                            })
                            .disabled(self.external.busy)
                            .on_click(cx.listener(move |pane, _, window, cx| {
                                pane.review_prompt(prompt.clone(), window, cx)
                            })),
                    ),
            );
        }
        let Some(request) = &review.selected else {
            return panel.into_any_element();
        };
        panel = panel.child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(text(request, "summary")),
        );
        if let Some(detail) = request["detail"].as_str().filter(|value| !value.is_empty()) {
            panel = panel.child(div().text_size(ui::body()).child(detail.to_owned()));
        }
        if request["grantExpiresAt"].is_i64() {
            return panel
                .child(
                    ui::button("external-revoke-response")
                        .label("Revoke staged response")
                        .disabled(self.external.busy)
                        .on_click(
                            cx.listener(|pane, _, _, cx| pane.stage_interaction(Value::Null, cx)),
                        ),
                )
                .into_any_element();
        }
        if let Some(questions) = request["questions"].as_array() {
            for question in questions {
                let key = text(question, "id");
                let prompt = text(question, "question");
                let multiple = question["selectionMode"] == "multiple";
                panel = panel.child(div().text_size(ui::body()).child(prompt.clone()));
                for (index, option) in list(question, "options").into_iter().enumerate() {
                    let choice_key = key.clone();
                    let checked = review
                        .choices
                        .get(&key)
                        .is_some_and(|choices| choices.contains(&index));
                    panel = panel.child(
                        Checkbox::new(format!("external-question-{key}-{index}"))
                            .label(text(&option, "label"))
                            .checked(checked)
                            .disabled(self.external.busy)
                            .on_change(cx.listener(move |pane, checked: &bool, _, cx| {
                                let choices = pane
                                    .external
                                    .review
                                    .choices
                                    .entry(choice_key.clone())
                                    .or_default();
                                if *checked {
                                    if !multiple {
                                        choices.clear();
                                    }
                                    choices.insert(index);
                                } else {
                                    choices.remove(&index);
                                }
                                cx.notify();
                            })),
                    );
                    if let Some(description) = option["description"]
                        .as_str()
                        .filter(|text| !text.is_empty())
                    {
                        panel =
                            panel.child(super::super::super::note(description.to_owned(), palette));
                    }
                }
                if let Some(field) = review.answers.get(&key) {
                    panel =
                        panel.child(ui::input(field, palette).aria_label(if prompt.is_empty() {
                            "Answer".to_owned()
                        } else {
                            prompt
                        }));
                }
            }
            panel = panel.child(
                ui::button("external-stage-answer")
                    .label("Stage answer")
                    .debug_selector(|| "external-stage-answer".into())
                    .disabled(self.external.busy)
                    .on_click(cx.listener(|pane, _, _, cx| pane.stage_answers(cx))),
            );
        } else {
            let actions = list(request, "decisions")
                .into_iter()
                .filter_map(|decision| {
                    let label = decision_label(decision.as_str()?)?;
                    let id = format!("external-stage-{}", decision.as_str()?);
                    Some(
                        ui::button(id.clone())
                            .debug_selector(move || id)
                            .label(label)
                            .disabled(self.external.busy)
                            .on_click(cx.listener(move |pane, _, _, cx| {
                                pane.stage_interaction(decision.clone(), cx)
                            })),
                    )
                });
            panel = panel.child(div().flex().flex_wrap().gap(px(8.)).children(actions));
        }
        panel.into_any_element()
    }
}

#[cfg(all(test, feature = "visual-export"))]
mod tests {
    use ::core::prelude::v1::test;
    use super::*;
    use gpui_kit::{TestAppContext, VisualTestContext, size};

    struct ReviewView(Entity<ExtensionsPane>);

    impl Render for ReviewView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = crate::design::palette(&json!({"theme":"dark"}), window.appearance());
            self.0
                .update(cx, |pane, cx| pane.render_interaction_review(palette, cx))
        }
    }

    fn draw(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        visual.run_until_parked();
    }

    #[gpui_kit::test]
    fn external_owner_review_stages_the_selected_native_request(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let mut retained = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            let pane = cx.new(|cx| {
                let mut pane =
                    ExtensionsPane::new(DesktopService::pending(), &json!({}), window, cx);
                pane.external.test_review_commands = Some(Vec::new());
                pane.external.review.client = Some("client".into());
                pane.external.review.data = Some(json!({
                    "clientId":"client","clientName":"Fixture operator","revision":"revision",
                    "interactions":[{
                        "id":"prompt","taskId":"task","taskTitle":"Fixture",
                        "summary":"Review exact request","detail":"Synthetic detail",
                        "decisions":["approve_once","deny"],"questions":null
                    }]
                }));
                pane
            });
            retained = Some(pane.clone());
            gpui_kit::component::Root::new(cx.new(|_| ReviewView(pane)), window, cx)
        });
        visual.simulate_resize(size(gpui_kit::px(720.), gpui_kit::px(600.)));
        draw(visual);
        for selector in ["external-prompt-prompt", "external-stage-approve_once"] {
            let bounds = visual
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}"));
            visual.simulate_click(bounds.center(), Default::default());
            draw(visual);
        }
        let pane = retained.unwrap();
        visual.read(|cx| {
            let calls = pane
                .read(cx)
                .external
                .test_review_commands
                .as_ref()
                .unwrap();
            assert_eq!(
                calls.as_slice(),
                &[(
                    WRITE,
                    json!({
                        "clientId":"client","expectedRevision":"revision","taskId":"task",
                        "interactionId":"prompt","resolution":"approve_once"
                    })
                )]
            );
        });
    }
}
