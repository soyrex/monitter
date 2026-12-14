//! Downstream Monitter clip compatibility for retained paint and scroll layers.
use crate::{ContentMask, Pixels, Point, ScaledPixels};

/// Inert content must not register focus stops, including on its first paint.
/// Replay suppresses these operations too, so both paths must agree on their
/// length for retained paint ranges to remain shiftable.
pub(crate) fn insert_tab_stop(window: &mut crate::Window, handle: &crate::FocusHandle) {
    if !window.content_inert {
        window.next_frame.tab_stops.insert(handle);
    }
}

pub(crate) fn with_tab_group<R>(
    window: &mut crate::Window,
    index: Option<isize>,
    f: impl FnOnce(&mut crate::Window) -> R,
) -> R {
    if let Some(index) = index.filter(|_| !window.content_inert) {
        window.next_frame.tab_stops.begin_group(index);
        let result = f(window);
        window.next_frame.tab_stops.end_group();
        result
    } else {
        f(window)
    }
}

/// Extended viewport effects stay on the direct scene path. Their anchors
/// belong to the viewport, while scroll tiles belong to moving content.
pub(crate) fn rectangular(mask: ContentMask<Pixels>) -> bool {
    mask == ContentMask::new(mask.bounds)
}

pub(crate) fn translate_mask(mask: &mut ContentMask<ScaledPixels>, delta: Point<ScaledPixels>) {
    mask.bounds.origin += delta;
    #[cfg(target_os = "macos")]
    {
        mask.rounded_bounds.origin += delta;
    }
    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        target_arch = "wasm32"
    ))]
    {
        mask.fade_top += delta.y;
        mask.fade_bottom += delta.y;
        mask.fade_left += delta.x;
        mask.fade_right += delta.x;
    }
}

impl crate::Window {
    /// Observe an element's paint on this frame and whenever that paint is
    /// replayed from a retained subtree. Call this during the paint phase.
    ///
    /// The observer is owned by the painted frame range: it is discarded when
    /// that range is no longer drawn, including hidden or removed elements.
    /// Use this for paint-presence bookkeeping, not drawing or invalidation.
    pub fn observe_paint(&mut self, observer: impl Fn() + 'static) {
        self.invalidator.debug_assert_paint();
        observer();
        self.next_frame
            .fast_paint_observers
            .push(std::rc::Rc::new(observer));
    }
}

pub(crate) fn reuse_paint_observers(
    window: &mut crate::Window,
    range: &std::ops::Range<crate::window::PaintIndex>,
) {
    let observers = &window.rendered_frame.fast_paint_observers
        [range.start.fast.paint_observers..range.end.fast.paint_observers];
    for observer in observers {
        observer();
    }
    window
        .next_frame
        .fast_paint_observers
        .extend(observers.iter().cloned());
}

/// Preserve the enclosing fade's viewport while intersecting hard clips.
pub(crate) fn intersect_mask(
    mask: &ContentMask<Pixels>,
    other: &ContentMask<Pixels>,
) -> ContentMask<Pixels> {
    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        target_arch = "wasm32"
    ))]
    let fade = if other.fade_height > Pixels::ZERO
        || other.fade_bottom_height > Pixels::ZERO
        || other.fade_left_height > Pixels::ZERO
        || other.fade_right_height > Pixels::ZERO
    {
        other
    } else {
        mask
    };
    #[cfg(target_os = "macos")]
    let rounded = if other.rounded_radius > Pixels::ZERO {
        other
    } else {
        mask
    };
    #[cfg(not(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        target_arch = "wasm32"
    )))]
    return ContentMask::new(mask.bounds.intersect(&other.bounds));
    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        target_arch = "wasm32"
    ))]
    ContentMask {
        bounds: mask.bounds.intersect(&other.bounds),
        #[cfg(target_os = "macos")]
        rounded_bounds: rounded.rounded_bounds,
        #[cfg(target_os = "macos")]
        rounded_radius: rounded.rounded_radius,
        ..*fade
    }
}

#[cfg(test)]
mod tests {
    use super::{rectangular, translate_mask};
    use crate::{point, px, size, Bounds, ContentMask, ScaledPixels};

    #[test]
    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "freebsd",
        target_arch = "wasm32"
    ))]
    fn fade_mask_keeps_viewport_across_clipping_scaling_and_translation() {
        let viewport = Bounds::new(point(px(10.), px(20.)), size(px(100.), px(200.)));
        let fade = ContentMask::vertical_fade_edges(viewport, px(12.), px(24.));
        let row = ContentMask::new(Bounds::new(point(px(15.), px(30.)), size(px(80.), px(40.))));
        assert!(!rectangular(fade));
        assert!(rectangular(row));
        let mut mask = row.intersect(&fade).scale(2.);
        translate_mask(&mut mask, point(ScaledPixels(3.), ScaledPixels(5.)));
        assert_eq!(mask.fade_top, ScaledPixels(45.));
        assert_eq!(mask.fade_bottom, ScaledPixels(445.));
        assert_eq!(mask.fade_height, ScaledPixels(24.));
        assert_eq!(mask.fade_bottom_height, ScaledPixels(48.));
        assert_eq!(
            mask.bounds.origin,
            point(ScaledPixels(33.), ScaledPixels(65.))
        );
    }

    #[test]
    fn content_mask_gpu_layout() {
        #[cfg(all(
            not(target_os = "macos"),
            any(
                target_os = "macos",
                target_os = "linux",
                target_os = "freebsd",
                target_arch = "wasm32"
            )
        ))]
        assert_eq!(std::mem::size_of::<ContentMask<ScaledPixels>>(), 48);
        #[cfg(not(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "freebsd",
            target_arch = "wasm32"
        )))]
        assert_eq!(std::mem::size_of::<ContentMask<ScaledPixels>>(), 16);
        #[cfg(target_os = "macos")]
        assert_eq!(std::mem::size_of::<ContentMask<ScaledPixels>>(), 68);
    }
}
