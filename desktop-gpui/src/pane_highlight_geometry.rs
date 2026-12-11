//! An inset outline of the pane body joined to its selected tab.
use gpui_kit::{Bounds, Pixels, Point, point, px};

pub(crate) fn contour(
    pane: Bounds<Pixels>,
    tab: Option<Bounds<Pixels>>,
    stroke_width: Pixels,
) -> Vec<Point<Pixels>> {
    if pane.size.width < px(1.) || pane.size.height < px(1.) {
        return Vec::new();
    }
    let inset = (stroke_width / 2.)
        .min(pane.size.width / 2.)
        .min(pane.size.height / 2.);
    let left = pane.origin.x + inset;
    let right = pane.right() - inset;
    let top = pane.origin.y + inset;
    let bottom = pane.bottom() - inset;
    let Some(tab) = tab.filter(|tab| tab.size.height > px(0.)) else {
        return vec![
            point(left, top),
            point(right, top),
            point(right, bottom),
            point(left, bottom),
        ];
    };
    let body_top = (tab.bottom() - inset).max(top).min(bottom);
    let tab_left = (tab.origin.x + inset).max(left).min(right);
    let tab_right = (tab.right() - inset).max(left).min(right);
    if tab_right <= tab_left {
        return vec![
            point(left, body_top),
            point(right, body_top),
            point(right, bottom),
            point(left, bottom),
        ];
    }
    let mut points = Vec::new();
    for p in [
        point(left, bottom),
        point(left, body_top),
        point(tab_left, body_top),
        point(tab_left, top),
        point(tab_right, top),
        point(tab_right, body_top),
        point(right, body_top),
        point(right, bottom),
    ] {
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
    points
}

/// Keep the exact tessellated one-pixel bands per pane. GPUI still submits the
/// paths each paint with the current clipping, scale, opacity and theme color.
#[derive(Default)]
pub(crate) struct GlowCache {
    contour: Vec<Point<Pixels>>,
    bands: Vec<(gpui_kit::Path<Pixels>, f32)>,
}
impl GlowCache {
    fn paths(&mut self, contour: &[Point<Pixels>]) -> &[(gpui_kit::Path<Pixels>, f32)] {
        // Effective geometry includes bounds, tab cutout, radius and stroke.
        // Paths are in logical pixels; paint_path applies current display scale.
        if self.contour != contour {
            self.contour.clear();
            self.contour.extend_from_slice(contour);
            self.bands = build_glow_paths(contour);
        }
        &self.bands
    }

    pub(crate) fn paint(&mut self, contour: &[Point<Pixels>], mut color: gpui_kit::Rgba, window: &mut gpui_kit::Window) {
        for (path, alpha) in self.paths(contour) {
            color.a = *alpha;
            window.paint_path(path.clone(), color);
        }
    }
}

fn build_glow_paths(contour: &[Point<Pixels>]) -> Vec<(gpui_kit::Path<Pixels>, f32)> {
    if contour.len() < 3 {
        return Vec::new();
    }
    let mut bands = Vec::with_capacity(20);
    let points: Vec<(f32, f32)> = contour.iter().map(|p| (p.x.into(), p.y.into())).collect();
    let area: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(points.len())
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    let direction = if area >= 0. { -1. } else { 1. };
    for band in 0..20 {
        let distance = band as f32 + 0.5;
        let alpha = 0.18 * (1. - distance / 20.).powi(2);
        let mut path = gpui_kit::PathBuilder::stroke(gpui_kit::px(1.));
        for i in 0..points.len() {
            let previous = points[(i + points.len() - 1) % points.len()];
            let current = points[i];
            let next = points[(i + 1) % points.len()];
            let normal = |a: (f32, f32), b: (f32, f32)| {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let length = dx.hypot(dy).max(0.001);
                (-dy / length * direction, dx / length * direction)
            };
            let a = normal(previous, current);
            let b = normal(current, next);
            let divisor = (1. + a.0 * b.0 + a.1 * b.1).max(0.1);
            let p = gpui_kit::point(
                gpui_kit::px(current.0 + (a.0 + b.0) * distance / divisor),
                gpui_kit::px(current.1 + (a.1 + b.1) * distance / divisor),
            );
            if i == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
        path.close();
        if let Ok(path) = path.build() {
            bands.push((path, alpha));
        }
    }
    bands
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;
    fn pane() -> Bounds<Pixels> {
        Bounds::new(point(px(20.), px(10.)), size(px(500.), px(400.)))
    }
    #[test]
    fn glow_reuses_paths_until_effective_geometry_changes() {
        let tab = Bounds::new(point(px(20.), px(10.)), size(px(180.), px(34.)));
        let mut cache = GlowCache::default();
        let original = contour(pane(), Some(tab), px(1.));
        let first = cache.paths(&original);
        assert_eq!(first.len(), 20);
        let same_buffer = first.as_ptr();
        let expected = build_glow_paths(&original);
        for ((path, alpha), (reference, reference_alpha)) in first.iter().zip(&expected) {
            assert_eq!(path.vertices.len(), reference.vertices.len());
            assert_eq!(path.bounds, reference.bounds);
            assert_eq!(alpha, reference_alpha);
        }
        assert_eq!(cache.paths(&original).as_ptr(), same_buffer);
        let moved_tab = contour(pane(), Some(Bounds::new(point(px(90.), px(10.)), tab.size)), px(1.));
        let next_buffer = cache.paths(&moved_tab).as_ptr();
        assert_ne!(same_buffer, next_buffer);
        assert_eq!(cache.contour, moved_tab);
        let bigger = Bounds::new(pane().origin, size(px(700.), px(450.)));
        let resized = contour(bigger, Some(tab), px(2.));
        assert_ne!(cache.paths(&resized).as_ptr(), next_buffer);
        assert_eq!(cache.contour, resized);
        assert!(cache.paths(&[]).is_empty());
    }

    #[test]
    #[ignore = "manual glow geometry CPU benchmark"]
    fn glow_geometry_benchmark() {
        use std::{hint::black_box, time::Instant};
        let contours: Vec<_> = (0..4).map(|i| {
            let pane = Bounds::new(point(px(i as f32 * 350.), px(20.)), size(px(350.), px(400.)));
            contour(pane, Some(Bounds::new(pane.origin, size(px(145.), px(34.)))), px(1.))
        }).collect();
        let mut caches: Vec<_> = (0..4).map(|_| GlowCache::default()).collect();
        for (cache, shape) in caches.iter_mut().zip(&contours) { cache.paths(shape); }
        let mut old = Vec::new();
        let mut new = Vec::new();
        for _ in 0..1_000 {
            // Include the path clone used for submission on cache hits, but
            // not scene submission, GPU work, or the shared contour creation.
            let start = Instant::now();
            for shape in &contours { black_box(build_glow_paths(black_box(shape))); }
            old.push(start.elapsed().as_nanos());
            let start = Instant::now();
            for (cache, shape) in caches.iter_mut().zip(&contours) {
                for (path, alpha) in black_box(cache.paths(black_box(shape))) {
                    black_box((path.clone(), *alpha));
                }
            }
            new.push(start.elapsed().as_nanos());
        }
        old.sort_unstable();
        new.sort_unstable();
        println!("four-pane glow geometry p95: uncached {:.2} us, cached {:.2} us", old[949] as f64 / 1000., new[949] as f64 / 1000.);
    }

    #[test]
    fn pane_highlight_contour_follows_first_tab_cutout() {
        let tab = Bounds::new(point(px(20.), px(10.)), size(px(180.), px(34.)));
        let points = contour(pane(), Some(tab), px(1.));
        assert!(points.contains(&point(px(199.5), px(10.5))));
        assert!(points.contains(&point(px(199.5), px(43.5))));
        assert!(points.contains(&point(px(519.5), px(43.5))));
        assert!(!points.contains(&point(px(519.5), px(10.5))));
    }
    #[test]
    fn pane_highlight_contour_tracks_middle_and_clipped_tabs() {
        let tab = Bounds::new(point(px(180.), px(10.)), size(px(180.), px(34.)));
        let points = contour(pane(), Some(tab), px(1.));
        assert!(points.contains(&point(px(180.5), px(43.5))));
        assert!(points.contains(&point(px(180.5), px(10.5))));
        let clipped = Bounds::new(point(px(-40.), px(10.)), size(px(180.), px(34.)));
        assert!(
            contour(pane(), Some(clipped), px(1.))
                .iter()
                .all(|p| p.x >= px(20.5) && p.x <= px(519.5))
        );
    }
    #[test]
    fn pane_highlight_contour_without_tabs_is_inset_rectangle() {
        assert_eq!(
            contour(pane(), None, px(1.)),
            vec![
                point(px(20.5), px(10.5)),
                point(px(519.5), px(10.5)),
                point(px(519.5), px(409.5)),
                point(px(20.5), px(409.5))
            ]
        );
    }

    #[test]
    fn thick_pane_highlight_stays_inside_the_pane() {
        assert_eq!(
            contour(pane(), None, px(8.)),
            vec![
                point(px(24.), px(14.)),
                point(px(516.), px(14.)),
                point(px(516.), px(406.)),
                point(px(24.), px(406.))
            ]
        );
    }
}
