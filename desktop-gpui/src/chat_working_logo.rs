//! Keep decorative provider motion independent of chat and composer rendering.
use crate::activity_sparkles::PaintBounds;
#[cfg(feature = "performance-profiling")]
use gpui_kit::EntityId;
use gpui_kit::{
    AnyElement, App, Bounds, ContentMask, Context, Element, ElementId, GlobalElementId, Image,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels,
    Position, Render, Style, Styled as _, Transformation, Window, div, ease_in_out, img,
    percentage, point, px,
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Instant};

/// Content written by `ChatPane::render` without leasing `Entity<WorkingLogo>`,
/// so updating the logo never records `WorkingLogo` in `ChatPane`'s retained
/// entity dependencies.
#[derive(Default)]
pub(crate) struct WorkingLogoContent {
    image: Option<Arc<Image>>,
    size: Pixels,
    animate: bool,
    visible: bool,
    anchored: bool,
    #[cfg(feature = "performance-profiling")]
    owner_pane: Option<EntityId>,
}

impl WorkingLogoContent {
    /// Returns `true` when any display or animation input changed.
    pub(crate) fn set(
        &mut self,
        image: Option<Arc<Image>>,
        size: Pixels,
        animate: bool,
        visible: bool,
        anchored: bool,
        #[cfg(feature = "performance-profiling")] owner_pane: EntityId,
    ) -> bool {
        #[cfg(feature = "performance-profiling")]
        {
            self.owner_pane = Some(owner_pane);
        }
        let same_image = match (&self.image, &image) {
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if same_image
            && self.size == size
            && self.animate == animate
            && self.visible == visible
            && self.anchored == anchored
        {
            return false;
        }
        self.image = image;
        self.size = size;
        self.animate = animate;
        self.visible = visible;
        self.anchored = anchored;
        true
    }

    pub(crate) fn set_visible(&mut self, visible: bool) -> bool {
        if self.visible == visible && (visible || !self.animate) {
            return false;
        }
        self.visible = visible;
        if !visible {
            self.animate = false;
        }
        true
    }
}

pub(crate) struct WorkingLogo {
    content: Rc<RefCell<WorkingLogoContent>>,
    logo_bounds: PaintBounds,
    header_bounds: PaintBounds,
    spin_started: Option<Instant>,
    last_animate: bool,
    #[cfg(test)]
    pub(crate) render_count: usize,
}

impl WorkingLogo {
    pub(crate) fn new(
        content: Rc<RefCell<WorkingLogoContent>>,
        logo_bounds: PaintBounds,
        header_bounds: PaintBounds,
    ) -> Self {
        Self {
            content,
            logo_bounds,
            header_bounds,
            spin_started: None,
            last_animate: false,
            #[cfg(test)]
            render_count: 0,
        }
    }

    fn has_visible_anchor_bounds(&self) -> bool {
        let Some(target) = self.logo_bounds.get() else {
            return false;
        };
        if target.size.width <= px(0.) || target.size.height <= px(0.) {
            return false;
        }
        let clip = self.header_bounds.get().unwrap_or(target);
        !clip.intersect(&target).is_empty()
    }
}

impl Render for WorkingLogo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let (image, logo_size, animate, visible, anchored) = {
            let content = self.content.borrow();
            (
                content.image.clone(),
                content.size,
                content.animate,
                content.visible,
                content.anchored,
            )
        };
        #[cfg(feature = "performance-profiling")]
        let (window_id, logo_id, owner_pane) = (
            window.window_handle().window_id(),
            cx.entity_id(),
            self.content.borrow().owner_pane,
        );
        #[cfg(feature = "performance-profiling")]
        let static_override = crate::performance_chat::static_working_logo_override();
        #[cfg(not(feature = "performance-profiling"))]
        let static_override = false;
        let bounds_visible = !anchored || self.has_visible_anchor_bounds();
        let image_present = visible && bounds_visible && image.is_some();
        let animation_requested = visible && bounds_visible && animate;
        if self.last_animate != animation_requested {
            self.spin_started = None;
            self.last_animate = animation_requested;
        }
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
        let Some(image) = image.filter(|_| visible && bounds_visible) else {
            self.spin_started = None;
            return div().into_any_element();
        };
        let image = img(image).w(logo_size).h(logo_size).flex_shrink_0();
        let rendered = if animation_enabled {
            // Only wakeups are shared: every logo keeps its own start phase.
            let start = self.spin_started.get_or_insert_with(Instant::now);
            let progress = ease_in_out((start.elapsed().as_secs_f64() % 1.5 / 1.5) as f32);
            let id = cx.entity_id();
            crate::pane_animation_clock::request(window, cx, id);
            #[cfg(feature = "performance-profiling")]
            if let Some(owner) = owner_pane {
                crate::performance_chat::animation_evaluation(window_id, owner, logo_id);
            }
            image
                .with_transformation(Transformation::rotate(percentage(progress)))
                .into_any_element()
        } else {
            self.spin_started = None;
            image.into_any_element()
        };
        let mark = div()
            .size(logo_size)
            .flex_shrink_0()
            .debug_selector(|| "chat-header-provider-logo".into())
            .child(rendered)
            .into_any_element();
        if anchored {
            HeaderLogoAnchor {
                logo_bounds: self.logo_bounds.clone(),
                header_bounds: self.header_bounds.clone(),
                child: mark,
            }
            .into_any_element()
        } else {
            mark
        }
    }
}

/// Paint the header logo at the measured placeholder slot as a non-interactive
/// sibling of cached `ChatPane`, clipped to the chat header bounds.
struct HeaderLogoAnchor {
    logo_bounds: PaintBounds,
    header_bounds: PaintBounds,
    child: AnyElement,
}

impl IntoElement for HeaderLogoAnchor {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for HeaderLogoAnchor {
    type RequestLayoutState = LayoutId;
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let child = self.child.request_layout(window, cx);
        let mut style = Style::default();
        style.position = Position::Absolute;
        (window.request_layout(style, [child], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(target) = self.logo_bounds.get() else {
            return false;
        };
        if target.size.width <= px(0.) || target.size.height <= px(0.) {
            return false;
        }
        let clip = self.header_bounds.get().unwrap_or(target);
        if window
            .content_mask()
            .bounds
            .intersect(&clip)
            .intersect(&target)
            .is_empty()
        {
            return false;
        }
        let child_bounds = window.layout_bounds(*child);
        let origin = target.origin
            + point(
                (target.size.width - child_bounds.size.width) * 0.5,
                (target.size.height - child_bounds.size.height) * 0.5,
            );
        window.with_content_mask(Some(ContentMask::new(clip)), |window| {
            window.with_element_offset(origin - child_bounds.origin, |window| {
                self.child.prepaint(window, cx);
            });
        });
        true
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        painted: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *painted {
            if let Some(target) = self.logo_bounds.get() {
                let clip = self.header_bounds.get().unwrap_or(target);
                window.with_content_mask(Some(ContentMask::new(clip)), |window| {
                    self.child.paint(window, cx);
                });
            }
        }
    }
}
