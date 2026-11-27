//! Pane reading shortcuts. Editors and transient controls retain their keys.
use super::*;

fn keyboard_scroll_distance(key: &str, scrolled: bool, viewport: f32) -> Option<f32> {
    let page = (viewport * 0.9).max(1.);
    match key {
        "up" => Some(-40.),
        "down" => Some(40.),
        "pageup" => Some(-page),
        "pagedown" => Some(page),
        "space" if scrolled => Some(page),
        _ => None,
    }
}

impl ChatPane {
    pub(super) fn handle_picker_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let m = &event.keystroke.modifiers;
        if !matches!(key, "m" | "p")
            || !m.alt
            || m.control
            || m.platform
            || m.shift
            || window.has_active_dialog(cx)
            || crate::preferences_modal::workspace_blocked(cx)
            || self.approval_popup_open
            || self.has_pending_user_question()
            || self.watcher.enabled
            || self.watcher.modal_open
            || self.watcher.transitioning
            || self.conversation.read(cx).presented()
            || self.slash.read(cx).is_open()
            || self.composer_footer.read(cx).disabled()
        {
            return false;
        }
        if !self.focus.is_focused(window) && !self.composer_keyboard_available(window, cx) {
            return false;
        }
        if self.composer_scroll_distance > gpui_kit::px(0.) {
            self.finish_bottom_jump(cx);
        }
        self.composer_footer.update(cx, |footer, cx| match key {
            "m" => footer.open_model_picker(window, cx, None),
            _ => footer.open_permissions_picker(cx),
        });
        true
    }

    pub(super) fn handle_keyboard_scroll(
        &mut self,
        key: &str,
        m: &gpui_kit::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            key,
            "up" | "down" | "pageup" | "pagedown" | "space" | "enter"
        ) || m.control
            || m.platform
            || m.alt
            || m.shift
        {
            return false;
        }
        let composer_focused = self.composer.read(cx).focus_handle(cx).is_focused(window);
        if !self.focus.is_focused(window) && !composer_focused {
            return false;
        }
        if composer_focused
            && (!self.composer.read(cx).value().is_empty()
                || self.composer.update(cx, |input, cx| {
                    EntityInputHandler::marked_text_range(input, window, cx).is_some()
                }))
        {
            return false;
        }
        if window.has_active_dialog(cx)
            || crate::preferences_modal::workspace_blocked(cx)
            || self.approval_popup_open
            || self.has_pending_user_question()
            || self.watcher.enabled
            || self.watcher.modal_open
            || self.watcher.transitioning
            || self.conversation.read(cx).presented()
            || self.slash.read(cx).is_open()
        {
            return false;
        }
        let Some(state) = self.transcripts.get(&self.task_id()) else {
            return false;
        };
        // Virtual lists may not know the full content height. Follow state and
        // reading distance remain authoritative even while older rows are unmeasured.
        let scrolled =
            !state.list.is_following_tail() || self.composer_scroll_distance > gpui_kit::px(0.);
        if key == "enter" {
            if !self.focus.is_focused(window) || !scrolled || self.busy {
                return false;
            }
            self.scroll_event_generation
                .set(self.scroll_event_generation.get().wrapping_add(1));
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
            self.back_to_bottom(cx);
            return true;
        }
        let Some(distance) = keyboard_scroll_distance(
            key,
            scrolled,
            state.list.viewport_bounds().size.height.as_f32(),
        ) else {
            return false;
        };
        if state.rows.is_empty() {
            return false;
        }

        self.bottom_jump = None;
        // Fence an older deferred wheel callback before moving the reading position.
        self.scroll_event_generation
            .set(self.scroll_event_generation.get().wrapping_add(1));
        let task_id = self.task_id();
        let state = self.transcripts.get_mut(&task_id).unwrap();
        let list = state.list.clone();
        let height = self
            .decoration_bounds
            .working_anchor
            .get()
            .map(|bounds| bounds.size.height)
            .unwrap_or(px(180.));
        let reduced = !crate::native_motion::motion_allowed();
        let hidden =
            crate::composer_scroll::composer_slide(self.composer_scroll_distance, height, reduced);
        let remaining = crate::composer_scroll::remaining_tail_distance(
            list.max_offset_for_scrollbar().y,
            list.scroll_px_offset_for_scrollbar().y,
            hidden,
        );
        let target_distance = (remaining - gpui_kit::px(distance)).max(gpui_kit::px(0.));
        if distance > 0. && target_distance == gpui_kit::px(0.) {
            self.finish_bottom_jump(cx);
        } else {
            list.set_follow_mode(FollowMode::Normal);
            // Tail-follow stores a sentinel past the last row. Normalize it
            // to the visible top, then compensate for the viewport growing as
            // the composer slides out. Even a single Up must leave the tail.
            let overshoot = if list.logical_scroll_top().item_ix >= list.item_count() {
                list.viewport_bounds().size.height
            } else {
                (-list.scroll_px_offset_for_scrollbar().y - list.max_offset_for_scrollbar().y)
                    .max(gpui_kit::px(0.))
            };
            let next_hidden =
                crate::composer_scroll::composer_slide(target_distance, height, reduced);
            list.scroll_by(gpui_kit::px(distance) - overshoot + hidden - next_hidden);
            self.composer_scroll_distance = target_distance;
            window.focus(&self.focus, cx);
            let at_start = list.logical_scroll_top().item_ix == 0;
            if state.history_top_reached != at_start {
                state.history_top_reached = at_start;
                list.remeasure_items(0..1);
            }
            if list.logical_scroll_top().item_ix <= 2
                && !state.loading
                && !state.complete()
                && state.error.is_none()
            {
                self.load_earlier(cx);
            }
            self.invalidate_transcript_list(cx);
            if let Some(viewport) = &self.transcript_viewport {
                viewport.update(cx, |view, cx| {
                    view.cancel_minimap_jump();
                    view.repaint_scroll(cx);
                });
            }
            cx.notify();
        }
        true
    }
}
