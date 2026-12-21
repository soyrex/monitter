//! One decision for this interruption. The service owns the clock and the send.
use super::*;
use gpui_kit::component::checkbox::Checkbox;

pub(super) fn pause<'a>(snapshot: &'a Value, task_id: &str) -> Option<&'a Value> {
    snapshot["tasks"]
        .as_array()?
        .iter()
        .find(|t| t["id"] == task_id)?
        .get("quotaResume")
}

pub(super) fn render(
    task: &Value,
    owner: WeakEntity<ChatPane>,
    palette: design::Palette,
) -> Option<AnyElement> {
    let pause = task.get("quotaResume")?;
    let pause_id = pause["id"].as_str()?.to_owned();
    let task_id = task["id"].as_str()?.to_owned();
    let scheduled = pause["scheduled"] == true;
    let verified = pause["verifyQuota"] == true;
    let reset = pause["resetsAt"]
        .as_i64()
        .and_then(crate::timestamps::local_datetime);
    let decide = move |enabled: bool, cx: &mut App| {
        let _ = owner.update(cx, |pane, cx| {
            if pane.task_id() == task_id {
                let args = json!({"taskId":task_id,"pauseId":pause_id,"enabled":enabled});
                #[cfg(test)]
                if pane.is_performance_fixture() {
                    pane.user_question_commands.push(("set_quota_resume", args));
                    return;
                }
                pane.command("set_quota_resume", args, cx);
            }
        });
    };
    let mut card = div()
        .debug_selector(|| "quota-resume-card".into())
        .w_full()
        .min_w_0()
        .mb(px(space::SECTION))
        .p(px(space::INSET))
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.line))
        .bg(rgb(palette.panel))
        .flex()
        .flex_col()
        .gap_2()
        .text_size(px(13.))
        .text_color(rgb(palette.ink))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(if scheduled && verified {
                    "Waiting for quota recovery"
                } else if scheduled {
                    "Auto-resume scheduled"
                } else {
                    "Quota reached"
                }),
        );
    if let Some(reset) = reset {
        let prefix = if verified {
            "Reported reset"
        } else {
            "Quota reset"
        };
        let time = reset.format("%a, %b %-d at %-I:%M:%S %p");
        card = card.child(
            div()
                .text_color(rgb(palette.muted))
                .child(format!("{prefix}: {time} · local time")),
        );
    }
    if verified || reset.is_some() {
        let toggle = decide.clone();
        card = card
            .child(
                div()
                    .debug_selector(|| "quota-resume-toggle".into())
                    .w_full()
                    .min_w_0()
                    .child(
                        Checkbox::new("quota-resume-enabled")
                            .w_full()
                            .min_w_0()
                            .with_size(Size::Small)
                            .checked(scheduled)
                            .label(if verified { "Resume when quota returns" } else { "Resume after reset" })
                            .on_change(move |value, _, cx| toggle(*value, cx)),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(palette.muted))
                    .child(if verified {
                        "Monitter will check this Codex account and only resume after quota recovery is confirmed."
                    } else {
                        "Monitter will send “Resume where we paused for quota”."
                    }),
            );
    } else {
        card = card.child(div().text_color(rgb(palette.muted)).child(
            "No reliable reset time was reported. Resume this chat manually when quota returns.",
        ));
    }
    let label = if scheduled {
        "Cancel resume"
    } else if verified || reset.is_some() {
        "Not this time"
    } else {
        "Dismiss"
    };
    Some(
        card.child(
            div()
                .debug_selector(|| "quota-resume-dismiss".into())
                .self_start()
                .max_w_full()
                .min_w_0()
                .child(
                    Button::new("dismiss-quota-resume")
                        .ghost()
                        .compact()
                        .label(label)
                        .on_click(move |_, _, cx| decide(false, cx)),
                ),
        )
        .into_any_element(),
    )
}

#[cfg(all(test, feature = "visual-export", feature = "performance-profiling"))]
mod tests {
    use super::ChatPane;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px, size};
    use serde_json::json;
    use std::rc::Rc;
    fn draw(v: &mut VisualTestContext) {
        v.run_until_parked();
        v.update(|w, c| w.draw(c).clear(c));
        v.run_until_parked();
    }
    #[gpui_kit::test]
    fn quota_resume_card_clicks_are_scoped_and_preserve_draft(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::surface_blend::initialize_for_ui_fixture();
            crate::native_motion::initialize_for_ui_fixture(cx);
        });
        let mut state = json!({"settings":{"theme":"dark"},"tasks":[{"id":"t","agentId":"a","status":"completed","title":"Paused","provider":"acp","quotaResume":{"id":"pause","resetsAt":1893456000000i64,"scheduled":false}}],"agents":[{"id":"a","name":"Gemini","provider":"acp"}],"messages":[{"role":"assistant","text":"Individual quota reached.","createdAt":100,"taskId":"t","id":"m","phase":"final_answer"}],"events":[],"approvalRequests":[],"queuedMessages":[],"channels":[],"hosts":[]});
        let mut retained = None;
        let (_, v) = cx.add_window_view(|w, c| {
            let pane = c.new(|cx| {
                let mut p =
                    ChatPane::performance_fixture("t".into(), Rc::new(state.clone()), w, cx);
                p.restore_draft("draft", w, cx);
                p
            });
            retained = Some(pane.clone());
            gpui_kit::component::Root::new(pane, w, c)
        });
        let pane = retained.unwrap();
        v.simulate_resize(size(px(355.), px(840.)));
        draw(v);
        for (verified, scheduled) in [(false, false), (false, true), (true, false), (true, true)] {
            let pause = &mut state["tasks"][0]["quotaResume"];
            pause["scheduled"] = json!(scheduled);
            pause["verifyQuota"] = json!(verified);
            if verified {
                pause["resetsAt"] = json!(null);
            }
            v.update(|_, cx| {
                pane.update(cx, |p, c| {
                    p.sync(
                        Rc::new(state.clone()),
                        Some(format!("{verified}-{scheduled}")),
                        c,
                    )
                })
            });
            draw(v);
            let card = v.debug_bounds("quota-resume-card").unwrap();
            let control = v
                .debug_bounds(if scheduled {
                    "quota-resume-dismiss"
                } else {
                    "quota-resume-toggle"
                })
                .unwrap();
            assert!(
                control.right() <= card.right(),
                "scheduled={scheduled}, control={control:?}, card={card:?}"
            );
            v.simulate_click(control.center(), Default::default());
            draw(v);
            v.update(|_, cx| {
                let p = pane.read(cx);
                assert_eq!(
                    p.user_question_commands.last(),
                    Some(&(
                        "set_quota_resume",
                        json!({"taskId":"t","pauseId":"pause","enabled":!scheduled})
                    ))
                );
                assert_eq!(p.composer.read(cx).value().to_string(), "draft");
            });
        }
        state["tasks"][0]["quotaResume"] = json!(null);
        v.update(|_, cx| pane.update(cx, |p, c| p.sync(Rc::new(state), Some("clear".into()), c)));
        draw(v);
        assert!(v.debug_bounds("quota-resume-card").is_none());
    }
}
