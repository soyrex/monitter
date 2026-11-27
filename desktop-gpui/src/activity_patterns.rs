//! Pane-only decorative activity patterns. The retained SparkleField owns the
//! clock, visibility and cadence; these canvases never schedule a frame.
use crate::{activity_sparkles::PaintBounds, design::Palette};
use gpui_kit::*;
use std::f32::consts::TAU;

#[path = "activity_pattern_geometry.rs"]
mod geometry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanePattern {
    Liquid,
    Matrix,
    Grid,
}

/// Mount in the same lower-half container as the pane sparkle canvas. Explicit
/// paint bounds describe the whole pane and are reduced to its lower half here.
/// `None` phase is the faint, completely static reduced-motion presentation.
pub(crate) fn build_pattern(
    _id: SharedString,
    pattern: PanePattern,
    palette: Palette,
    motion_allowed: bool,
    phase: Option<f32>,
    paint_bounds: Option<PaintBounds>,
) -> AnyElement {
    let phase = if motion_allowed { phase } else { None };
    let unit = crate::design::interface_scale() as f32 / 100.;
    canvas(
        move |bounds, _, _| {
            if let Some(mut pane) = paint_bounds.as_ref().and_then(|bounds| bounds.get()) {
                pane.origin.y += pane.size.height * 0.5;
                pane.size.height *= 0.5;
                pane
            } else {
                bounds
            }
        },
        move |_, bounds, window, _| {
            if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }
            window.with_content_mask(Some(ContentMask::new(bounds)), |window| {
                let strength = if phase.is_some() { 1. } else { 0.35 };
                let phase = phase.unwrap_or(0.25);
                match pattern {
                    PanePattern::Liquid => liquid(window, bounds, palette.accent, phase, strength),
                    PanePattern::Matrix => {
                        matrix(window, bounds, palette.accent, phase, strength, unit)
                    }
                    PanePattern::Grid => {
                        grid(window, bounds, palette.accent, phase, strength, unit)
                    }
                }
            });
        },
    )
    .size_full()
    .into_any_element()
}

fn color(rgb: u32, alpha: f32) -> Rgba {
    rgba((rgb << 8) | (alpha.clamp(0., 255.).round() as u32))
}

fn rect(window: &mut Window, x: f32, y: f32, w: f32, h: f32, rgb: u32, alpha: f32) {
    window.paint_quad(fill(
        Bounds::new(point(px(x), px(y)), size(px(w), px(h))),
        color(rgb, alpha),
    ));
}

fn liquid(window: &mut Window, bounds: Bounds<Pixels>, rgb: u32, phase: f32, strength: f32) {
    let x = f32::from(bounds.origin.x);
    let bottom = f32::from(bounds.bottom());
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height).min(160.);
    // Twelve overlapping low-alpha contours feather the wave edge without an
    // offscreen blur texture, backdrop capture, or pane-sized raster allocation.
    for layer in 0..3 {
        for feather in 0..4 {
            let mut path = PathBuilder::fill();
            path.move_to(point(px(x), px(bottom)));
            for sample in 0..=48 {
                let u = sample as f32 / 48.;
                let wave = (u * TAU * 1.4 + phase * TAU + layer as f32 * 1.9).sin()
                    + 0.35 * (u * TAU * 2.8 - phase * TAU).sin();
                let y = bottom - height * (0.24 + layer as f32 * 0.13) + wave * height * 0.065
                    - feather as f32 * 4.;
                path.line_to(point(px(x + u * width), px(y)));
            }
            path.line_to(point(px(x + width), px(bottom)));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color(rgb, (3.5 - feather as f32 * 0.65) * strength));
            }
        }
    }
}

fn matrix(window: &mut Window, bounds: Bounds<Pixels>, rgb: u32, phase: f32, strength: f32, unit: f32) {
    geometry::matrix(|x, y, w, h, alpha| rect(window, x, y, w, h, rgb, alpha),
        bounds.origin.x.into(), bounds.origin.y.into(), bounds.size.width.into(), bounds.size.height.into(), phase, strength, unit);
}

fn grid(window: &mut Window, bounds: Bounds<Pixels>, rgb: u32, phase: f32, strength: f32, unit: f32) {
    geometry::grid(|x, y, w, h, alpha| rect(window, x, y, w, h, rgb, alpha),
        bounds.origin.x.into(), bounds.origin.y.into(), bounds.size.width.into(), bounds.size.height.into(), phase, strength, unit);
}
