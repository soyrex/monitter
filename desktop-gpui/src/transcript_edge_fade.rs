//! Paint-only alpha mask for the virtual transcript. Layout, selection and
//! scrolling keep their native geometry; no capture or extra frame is needed.
use gpui_kit::*;

pub(crate) struct TranscriptEdgeFade {
    child: AnyElement,
    top_height: Pixels,
    bottom_height: Pixels,
    list: Option<ListState>,
    scroll: Option<ScrollHandle>,
}
impl TranscriptEdgeFade {
    pub(crate) fn new(child: impl IntoElement, top_height: Pixels, bottom_height: Pixels) -> Self {
        Self {
            child: child.into_any_element(),
            top_height,
            bottom_height,
            list: None,
            scroll: None,
        }
    }
    /// Virtual lists expose their measured offset after prepaint, so fades
    /// follow scrolling without another parent render or layout pass.
    pub(crate) fn for_list(child: impl IntoElement, list: ListState, distance: Pixels) -> Self {
        Self {
            child: child.into_any_element(),
            top_height: distance,
            bottom_height: distance,
            list: Some(list),
            scroll: None,
        }
    }
    /// Track a standard overflow container while anchoring its alpha ramp to
    /// the currently visible region when an ancestor clips or slides it.
    pub(crate) fn for_scroll(
        child: impl IntoElement,
        scroll: ScrollHandle,
        distance: Pixels,
    ) -> Self {
        Self {
            child: child.into_any_element(),
            top_height: distance,
            bottom_height: distance,
            list: None,
            scroll: Some(scroll),
        }
    }
}
impl IntoElement for TranscriptEdgeFade {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for TranscriptEdgeFade {
    type RequestLayoutState = ();
    type PrepaintState = ();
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
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        ))]
        let mask = ContentMask::vertical_fade_edges(
            bounds.intersect(&window.content_mask().bounds),
            self.top_height,
            self.bottom_height,
        );
        #[cfg(not(any(
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        )))]
        let mask = ContentMask::new(bounds);
        window.with_content_mask(Some(mask), |window| self.child.prepaint(window, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        ))]
        let (top_height, bottom_height) = if let Some(list) = &self.list {
            let maximum = list.max_offset_for_scrollbar().y.max(Pixels::ZERO);
            let traveled = (-list.scroll_px_offset_for_scrollbar().y)
                .max(Pixels::ZERO)
                .min(maximum);
            (
                if traveled > px(0.5) {
                    self.top_height
                } else {
                    Pixels::ZERO
                },
                if maximum - traveled > px(0.5) {
                    self.bottom_height
                } else {
                    Pixels::ZERO
                },
            )
        } else if let Some(scroll) = &self.scroll {
            let maximum = scroll.max_offset().y.max(Pixels::ZERO);
            let traveled = (-scroll.offset().y).max(Pixels::ZERO).min(maximum);
            (
                if traveled > px(0.5) {
                    self.top_height
                } else {
                    Pixels::ZERO
                },
                if maximum - traveled > px(0.5) {
                    self.bottom_height
                } else {
                    Pixels::ZERO
                },
            )
        } else {
            (self.top_height, self.bottom_height)
        };
        // A composer can slide below a small pane while the transcript keeps
        // larger layout bounds. Nested clipping preserves fade endpoints, so
        // anchor this ramp to the visible paint region before nesting masks.
        #[cfg(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        ))]
        let visible_bounds = bounds.intersect(&window.content_mask().bounds);
        #[cfg(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        ))]
        window.with_content_mask(
            Some(ContentMask::vertical_fade_edges(
                visible_bounds,
                top_height,
                bottom_height,
            )),
            |window| self.child.paint(window, cx),
        );
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        )))]
        self.child.paint(window, cx);
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::TranscriptEdgeFade;
    use ::gpui::{
        Bounds, ContentMask, Pixels, ScaledPixels, TestAppContext, Window, canvas, div, point, px,
        size,
    };
    #[::gpui::test]
    fn clipped_transcript_fades_at_visible_pane_edge(cx: &mut TestAppContext) {
        use ::gpui::{
            AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
            Render, Styled as _,
        };
        use std::{cell::RefCell, rc::Rc};
        struct ClippedPane {
            painted: Rc<RefCell<Option<(Bounds<Pixels>, ContentMask<Pixels>)>>>,
        }
        impl Render for ClippedPane {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let painted = self.painted.clone();
                // The lower composer is outside this short pane. The transcript
                // retains its full layout height, but paint must end at the clip.
                div()
                    .w(px(200.))
                    .h(px(100.))
                    .overflow_hidden()
                    .debug_selector(|| "clipped-chat-pane".into())
                    .child(TranscriptEdgeFade::new(
                        div()
                            .relative()
                            .w(px(200.))
                            .h(px(200.))
                            .flex_shrink_0()
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, window, _| {
                                        *painted.borrow_mut() =
                                            Some((bounds, window.content_mask()));
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            ),
                        px(10.),
                        px(24.),
                    ))
            }
        }
        let painted = Rc::new(RefCell::new(None));
        let (_, visual) = cx.add_window_view({
            let painted = painted.clone();
            move |_, _| ClippedPane { painted }
        });
        visual.update(|window, cx| window.draw(cx).clear(cx));
        let pane = visual
            .debug_bounds("clipped-chat-pane")
            .expect("pane rendered");
        let (transcript, mask) = painted.borrow().clone().expect("transcript painted");
        assert!(
            transcript.bottom() > pane.bottom(),
            "composer-side layout extends below pane"
        );
        assert_eq!(mask.bounds.bottom(), pane.bottom());
        assert_eq!(
            mask.fade_bottom,
            pane.bottom(),
            "alpha reaches zero at the visible bottom edge"
        );
        assert_eq!(mask.fade_bottom_height, px(24.));
        assert_eq!(mask.scale(2.).fade_bottom, pane.bottom().scale(2.));
    }

    #[::core::prelude::v1::test]
    fn independent_edge_heights_survive_nested_clips_and_scale() {
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(500.)));
        let mask = ContentMask::vertical_fade_edges(viewport, px(80.), px(24.));
        let row = ContentMask::new(Bounds::new(
            point(px(0.), px(40.)),
            size(px(400.), px(100.)),
        ));
        let scaled = row.intersect(&mask).scale(2.);
        assert_eq!(scaled.fade_height, ScaledPixels(160.));
        assert_eq!(scaled.fade_bottom_height, ScaledPixels(48.));
        assert_eq!(scaled.fade_top, ScaledPixels(0.));
        assert_eq!(scaled.fade_bottom, ScaledPixels(1000.));
        let small = ContentMask::vertical_fade_edges(viewport, px(1000.), px(24.));
        assert_eq!(small.fade_height, px(250.));
        assert_eq!(small.fade_bottom_height, px(24.));
    }

    #[::core::prelude::v1::test]
    fn content_mask_fade_survives_scale_and_nested_clips() {
        let viewport = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(200.)));
        let fade = ContentMask::vertical_fade(viewport, px(24.));
        let row = ContentMask::new(Bounds::new(point(px(12.), px(28.)), size(px(90.), px(40.))));
        let clipped = row.intersect(&fade);
        assert_eq!(clipped.bounds, row.bounds);
        assert_eq!(clipped.fade_top, px(20.));
        assert_eq!(clipped.fade_bottom, px(220.));
        assert_eq!(clipped.fade_height, px(24.));
        let scaled = clipped.scale(2.);
        assert_eq!(scaled.bounds, row.bounds.scale(2.));
        assert_eq!(scaled.fade_top, ScaledPixels(40.));
        assert_eq!(scaled.fade_bottom, ScaledPixels(440.));
        assert_eq!(scaled.fade_height, ScaledPixels(48.));
        // A deeper fade cannot reset the enclosing viewport's ramp.
        assert_eq!(
            ContentMask::vertical_fade(row.bounds, px(8.)).intersect(&fade),
            clipped
        );
    }

    #[::core::prelude::v1::test]
    fn content_mask_fade_disabled_and_height_limits() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(40.), px(100.)));
        let mask = ContentMask::new(bounds);
        assert_eq!(mask.fade_height, Pixels::ZERO);
        assert_eq!(mask.scale(2.).fade_height, ScaledPixels(0.));
        for height in [px(0.), px(-1.), px(f32::NAN), px(f32::INFINITY)] {
            assert_eq!(
                ContentMask::vertical_fade(bounds, height).fade_height,
                Pixels::ZERO
            );
        }
        assert_eq!(
            ContentMask::vertical_fade(bounds, px(1000.)).fade_height,
            px(50.)
        );
        assert_eq!(mask.intersect(&ContentMask::new(bounds)), mask);
    }
}
