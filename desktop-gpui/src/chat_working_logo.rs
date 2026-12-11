//! Keep decorative provider motion independent of chat and composer rendering.
#[cfg(feature = "performance-profiling")]
use gpui_kit::EntityId;
use gpui_kit::{
    Context, Image, IntoElement, Pixels, Render, Styled as _,
    Transformation, Window, div, ease_in_out, img, percentage,
};
use std::{sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct WorkingLogo {
    image: Option<Arc<Image>>,
    size: Pixels,
    animate: bool,
    spin_started: Option<Instant>,
    #[cfg(feature = "performance-profiling")]
    owner_pane: Option<EntityId>,
}

impl WorkingLogo {
    pub(super) fn set_content(
        &mut self,
        image: Option<Arc<Image>>,
        size: Pixels,
        animate: bool,
        cx: &mut Context<Self>,
        #[cfg(feature = "performance-profiling")] owner_pane: EntityId,
    ) {
        #[cfg(feature = "performance-profiling")]
        {
            self.owner_pane = Some(owner_pane);
        }
        let same_image = match (&self.image, &image) {
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if same_image && self.size == size && self.animate == animate {
            return;
        }
        self.image = image;
        self.size = size;
        if self.animate != animate || self.image.is_none() {
            self.spin_started = None;
        }
        self.animate = animate;
        cx.notify();
    }
}

impl Render for WorkingLogo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "performance-profiling")]
        let (window_id, logo_id, owner_pane) = (
            window.window_handle().window_id(),
            cx.entity_id(),
            self.owner_pane,
        );
        #[cfg(feature = "performance-profiling")]
        let static_override = crate::performance_chat::static_working_logo_override();
        #[cfg(not(feature = "performance-profiling"))]
        let static_override = false;
        let image_present = self.image.is_some();
        let animation_requested = self.animate;
        let animation_enabled = image_present
            && animation_requested
            && !static_override
            && window.is_visible()
            && !cx.reduce_motion()
            && crate::native_motion::motion_allowed();
        #[cfg(feature = "performance-profiling")]
        if let Some(owner) = owner_pane {
            crate::performance_chat::working_logo_render(
                window_id,
                owner,
                logo_id,
                animation_requested,
                animation_enabled,
                image_present,
            );
        }
        let Some(image) = self.image.clone() else {
            return div().into_any_element();
        };
        let image = img(image).w(self.size).h(self.size).flex_shrink_0();
        if animation_enabled {
            // Only wakeups are shared: every logo keeps its own start phase.
            let start = self.spin_started.get_or_insert_with(Instant::now);
            let progress = ease_in_out((start.elapsed().as_secs_f64() % 1.5 / 1.5) as f32);
            let id = cx.entity_id();
            crate::pane_animation_clock::request(window, cx, id);
            #[cfg(feature = "performance-profiling")]
            if let Some(owner) = owner_pane {
                crate::performance_chat::animation_evaluation(window_id, owner, logo_id);
            }
            image.with_transformation(Transformation::rotate(percentage(progress))).into_any_element()
        } else {
            self.spin_started = None;
            image.into_any_element()
        }
    }
}
