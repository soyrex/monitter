//! Pane-only decorative activity patterns. The retained SparkleField owns the
//! clock, visibility and cadence; these canvases never schedule a frame.
use crate::{activity_sparkles::PaintBounds, design::Palette};
use gpui_kit::*;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanePattern {
    Liquid,
    Matrix,
    Grid,
}

/// Mount in the same lower-half container as the pane sparkle canvas. Explicit
/// paint bounds describe the whole pane and are reduced to the animation area
/// here. `None` phase is the faint, completely static reduced-motion presentation.
pub(crate) fn build_pattern(
    _id: SharedString,
    pattern: PanePattern,
    palette: Palette,
    motion_allowed: bool,
    phase: Option<f32>,
    paint_bounds: Option<PaintBounds>,
    extent: crate::native_motion::ActivityExtent,
) -> AnyElement {
    let phase = if motion_allowed { phase } else { None };
    let unit = crate::design::interface_scale() as f32 / 100.;
    let extent = extent.fraction();
    canvas(
        move |bounds, _, _| {
            if let Some(pane) = paint_bounds.as_ref().and_then(|bounds| bounds.get()) {
                crate::activity_sparkles::animation_area(pane, extent)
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

/// Baselines of the three contours as a fraction of the animation area, front
/// to back. The crest of the back contour reaches the top of the area, so the
/// wave body fills the area exactly and the owner sees the effect occupy the
/// share of the pane they chose.
const WAVE_BASELINES: [f32; 3] = [0.40, 0.65, 0.90];

/// Peak displacement of a contour as a fraction of the animation area.
const WAVE_AMPLITUDE: f32 = 0.10;

/// Combined amplitude of the two harmonics. Normalising by it keeps the wave
/// inside `[-1, 1]`, so a crest never rises past its baseline plus amplitude.
const WAVE_HARMONICS: f32 = 1.35;

/// Alpha of the crest contour in 0-255. The feather steps fall off from it and
/// the twelve overlapping fills add up to a soft wash. At the old value of 3.5
/// the wave measured a peak contrast of 9/255 over the pane background, which
/// is too little to read as motion. Filled downward, as the painter fills it,
/// the same alpha measures 17.49 over the dark pane and this one 46.57.
const WAVE_ALPHA: f32 = 7.0;

/// Alpha falloff between two feather steps.
const WAVE_FEATHER_FALLOFF: f32 = 1.3;

/// Distance in pixels between two feather steps of a wave contour.
const WAVE_FEATHER_STEP: f32 = 4.;

/// Feather steps painted per wave contour.
const WAVE_FEATHERS: usize = 4;

/// Samples per wave contour. The painted contour is the polyline through them.
const WAVE_SAMPLES: usize = 48;

/// Alpha of a grid line at rest in 0-255, before the pulse, fade and strength.
const GRID_ALPHA: f32 = 18.;

/// Extra grid alpha at the pulse peak, in 0-255.
const GRID_PULSE_ALPHA: f32 = 30.;

/// Alpha of the matrix trail head in 0-255, before the edge fade and strength.
const MATRIX_ALPHA: f32 = 62.;

/// Glyphs in one matrix trail.
const MATRIX_TRAIL: usize = 12;

/// Distance from the bottom of the animation area to the crest of the back
/// contour, which is the visible height of the wave form.
fn wave_form_extent(area_height: f32) -> f32 {
    area_height * (WAVE_BASELINES[WAVE_BASELINES.len() - 1] + WAVE_AMPLITUDE)
}

/// Height of a wave contour above the bottom of the animation area, for the
/// sample at `u` across the pane width.
fn wave_line_offset(area_height: f32, layer: usize, u: f32, phase: f32) -> f32 {
    let wave = ((u * TAU * 1.4 + phase * TAU + layer as f32 * 1.9).sin()
        + 0.35 * (u * TAU * 2.8 - phase * TAU).sin())
        / WAVE_HARMONICS;
    area_height * WAVE_BASELINES[layer] - wave * area_height * WAVE_AMPLITUDE
}

/// Alpha of one wave fill, before the 8-bit quantisation the painter applies.
/// The painter and the contrast measurement share this so a measured contrast
/// always describes the paint that ships.
fn wave_fill_alpha(feather: usize, strength: f32) -> f32 {
    (WAVE_ALPHA - feather as f32 * WAVE_FEATHER_FALLOFF) * strength
}

/// Alpha of one grid line, before the 8-bit quantisation the painter applies.
fn grid_line_alpha(pulse: f32, fade: f32, strength: f32) -> f32 {
    (GRID_ALPHA + pulse * GRID_PULSE_ALPHA) * fade * strength
}

/// Alpha of one matrix trail glyph, before the 8-bit quantisation.
fn matrix_glyph_alpha(trail: usize, edge: f32, strength: f32) -> f32 {
    (1. - trail as f32 / MATRIX_TRAIL as f32) * MATRIX_ALPHA * edge * strength
}

/// Pulse of the grid: 0 at rest, 1 at its peak.
fn grid_pulse(phase: f32) -> f32 {
    0.5 + 0.5 * (phase * TAU).sin()
}

/// Distance between grid lines.
fn grid_spacing(width: f32, height: f32, unit: f32) -> f32 {
    (30. * unit).max(width / 48.).max(height / 32.)
}

/// Side of one matrix glyph pixel.
fn matrix_pixel(unit: f32) -> f32 {
    (1.25 * unit).max(1.)
}

/// Matrix columns across the pane width.
fn matrix_columns(width: f32, unit: f32) -> usize {
    ((width / (12. * unit)).ceil() as usize).clamp(1, 72)
}

/// The wave contour as the painter draws it: one height above the bottom of
/// the animation area per sample, from left to right.
fn wave_line_samples(area_height: f32, layer: usize, phase: f32) -> [f32; WAVE_SAMPLES + 1] {
    let mut samples = [0f32; WAVE_SAMPLES + 1];
    for (index, sample) in samples.iter_mut().enumerate() {
        let u = index as f32 / WAVE_SAMPLES as f32;
        *sample = wave_line_offset(area_height, layer, u, phase);
    }
    samples
}

fn liquid(window: &mut Window, bounds: Bounds<Pixels>, rgb: u32, phase: f32, strength: f32) {
    let x = f32::from(bounds.origin.x);
    let bottom = f32::from(bounds.bottom());
    let width = f32::from(bounds.size.width);
    // The wave body fills the animation area, so the area height is the band.
    let band = f32::from(bounds.size.height);
    // Twelve overlapping low-alpha contours feather the wave edge without an
    // offscreen blur texture, backdrop capture, or pane-sized raster allocation.
    for layer in 0..WAVE_BASELINES.len() {
        let samples = wave_line_samples(band, layer, phase);
        for feather in 0..WAVE_FEATHERS {
            let mut path = PathBuilder::fill();
            path.move_to(point(px(x), px(bottom)));
            for (index, offset) in samples.iter().enumerate() {
                let u = index as f32 / WAVE_SAMPLES as f32;
                let y = bottom - offset - feather as f32 * WAVE_FEATHER_STEP;
                path.line_to(point(px(x + u * width), px(y)));
            }
            path.line_to(point(px(x + width), px(bottom)));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color(rgb, wave_fill_alpha(feather, strength)));
            }
        }
    }
}

// Small vector bitmap letters avoid per-frame font shaping or glyph-cache work.
// Glyphs: M, O, N, I, T, R, A, X, 0, 1. Each row contains five pixels.
const GLYPHS: [[u8; 7]; 10] = [
    [17, 27, 21, 21, 17, 17, 17],
    [14, 17, 17, 17, 17, 17, 14],
    [17, 25, 25, 21, 19, 19, 17],
    [14, 4, 4, 4, 4, 4, 14],
    [31, 4, 4, 4, 4, 4, 4],
    [30, 17, 17, 30, 20, 18, 17],
    [14, 17, 17, 31, 17, 17, 17],
    [17, 17, 10, 4, 10, 17, 17],
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
];

fn matrix(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    rgb: u32,
    phase: f32,
    strength: f32,
    unit: f32,
) {
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let pixel = matrix_pixel(unit);
    let row_height = pixel * 11.;
    let columns = matrix_columns(width, unit);
    for col in 0..columns {
        let seed = ((col * 37 + 11) % 101) as f32 / 101.;
        let head = ((phase + seed).fract() * (height + row_height * MATRIX_TRAIL as f32))
            - row_height;
        for trail in 0..MATRIX_TRAIL {
            let y = head - trail as f32 * row_height;
            if y + pixel * 7. < 0. || y > height {
                continue;
            }
            let edge = (y / height * 3.).clamp(0., 1.);
            let alpha = matrix_glyph_alpha(trail, edge, strength);
            let glyph = GLYPHS[(col * 7 + trail * 3 + (phase * 10.) as usize) % GLYPHS.len()];
            let x = left + (col as f32 + 0.5) * width / columns as f32;
            for (row, bits) in glyph.into_iter().enumerate() {
                for bit in 0..5 {
                    if bits & (1 << (4 - bit)) != 0 {
                        rect(
                            window,
                            x + bit as f32 * pixel,
                            top + y + row as f32 * pixel,
                            pixel * 0.8,
                            pixel * 0.8,
                            rgb,
                            alpha,
                        );
                    }
                }
            }
        }
    }
}

fn grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    rgb: u32,
    phase: f32,
    strength: f32,
    unit: f32,
) {
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let spacing = grid_spacing(width, height, unit);
    let pulse = grid_pulse(phase);
    for row in 0..=((height / spacing) as usize).min(32) {
        let y = row as f32 * spacing;
        let fade = (y / height).powf(1.5);
        rect(
            window,
            left,
            top + y,
            width,
            0.65 * unit,
            rgb,
            grid_line_alpha(pulse, fade, strength),
        );
    }
    for col in 0..=((width / spacing) as usize).min(48) {
        let x = left + col as f32 * spacing;
        // Segment vertical lines so the entire grid fades softly towards text.
        for segment in 0..8 {
            let y = segment as f32 / 8. * height;
            let fade = ((segment as f32 + 0.5) / 8.).powf(1.5);
            rect(
                window,
                x,
                top + y,
                0.65 * unit,
                height / 8.,
                rgb,
                grid_line_alpha(pulse, fade, strength),
            );
        }
    }
}

// --- Contrast measurement -------------------------------------------------

/// Phases sampled across one animation cycle when measuring an animated
/// pattern. The patterns move slowly enough that sixteen phases cover the
/// wave crest, the grid pulse peak and the matrix heads.
const CONTRAST_PHASES: usize = 16;

/// The reduced-motion presentation paints one static frame.
const REDUCED_MOTION_PHASE: f32 = 0.25;

/// Strength of the reduced-motion presentation.
const REDUCED_MOTION_STRENGTH: f32 = 0.35;

/// Peak contrast of a pane activity pattern over a pane background.
///
/// The measurement is pure arithmetic over the same colour and alpha maths the
/// painter uses, so it needs neither a GPU nor a running app. `peak` is the
/// largest absolute difference between one painted channel and the background
/// channel, in 0-255 units.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub(crate) struct PatternContrast {
    /// Largest absolute per-channel difference between paint and background.
    pub peak: f32,
    /// Combined paint alpha at the peak pixel, in 0-1.
    pub peak_alpha: f32,
    /// Channel carrying the peak difference: 0 red, 1 green, 2 blue.
    pub peak_channel: usize,
    /// WCAG-style contrast ratio between the peak pixel and the background.
    pub peak_ratio: f32,
    /// Height of the animation area the pattern was measured in, in pixels.
    pub area_height: f32,
}

/// Measure the peak contrast of `pattern` over `background`.
///
/// `pane_width` and `pane_height` describe the pane. The pattern occupies the
/// bottom `extent` share of it, exactly as the painter lays it out, so the
/// measured geometry follows the saved `activityAnimationExtent` setting.
/// `unit` is the interface scale in hundredths and `motion_allowed` selects the
/// animated presentation or the static reduced-motion one.
#[allow(dead_code)]
pub(crate) fn measure_pattern_contrast(
    pattern: PanePattern,
    background: u32,
    accent: u32,
    pane_width: f32,
    pane_height: f32,
    extent: crate::native_motion::ActivityExtent,
    unit: f32,
    motion_allowed: bool,
) -> PatternContrast {
    let area = crate::activity_sparkles::animation_area(
        Bounds::new(point(px(0.), px(0.)), size(px(pane_width), px(pane_height))),
        extent.fraction(),
    );
    let width = f32::from(area.size.width);
    let height = f32::from(area.size.height);
    let (strength, phases): (f32, Vec<f32>) = if motion_allowed {
        (
            1.,
            (0..CONTRAST_PHASES)
                .map(|step| step as f32 / CONTRAST_PHASES as f32)
                .collect(),
        )
    } else {
        (REDUCED_MOTION_STRENGTH, vec![REDUCED_MOTION_PHASE])
    };

    let mut peak_alpha = 0f32;
    for phase in phases {
        let alpha = match pattern {
            PanePattern::Liquid => liquid_peak_alpha(width, height, phase, strength),
            PanePattern::Grid => grid_peak_alpha(width, height, phase, strength, unit),
            PanePattern::Matrix => matrix_peak_alpha(width, height, phase, strength, unit),
        };
        peak_alpha = peak_alpha.max(alpha);
    }

    let background = rgb_channels(background);
    let accent = rgb_channels(accent);
    let distances = [0usize, 1, 2].map(|channel| (accent[channel] - background[channel]).abs());
    let peak_channel = distances
        .iter()
        .enumerate()
        .max_by(|(_, first), (_, second)| {
            first
                .partial_cmp(second)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
        .unwrap_or(0);
    let painted = [0usize, 1, 2].map(|channel| {
        background[channel] + peak_alpha * (accent[channel] - background[channel])
    });
    PatternContrast {
        peak: peak_alpha * distances[peak_channel],
        peak_alpha,
        peak_channel,
        peak_ratio: contrast_ratio(background, painted),
        area_height: height,
    }
}

/// The 8-bit alpha the painter stores, as a 0-1 coverage.
fn quantised_alpha(alpha: f32) -> f32 {
    (alpha.clamp(0., 255.).round() as u32) as f32 / 255.
}

/// Share of a pixel covered by a rect that starts at `start` and is `size`
/// pixels long, for a pixel whose leading edge is `pixel`.
fn rect_coverage(start: f32, size: f32, pixel: f32) -> f32 {
    ((pixel + 1.).min(start + size) - pixel.max(start)).clamp(0., 1.)
}

/// Largest share of a single pixel covered by a square.
fn square_coverage(x: f32, y: f32, size: f32) -> f32 {
    let first_x = x.floor() as i32;
    let last_x = (x + size).ceil() as i32;
    let first_y = y.floor() as i32;
    let last_y = (y + size).ceil() as i32;
    let mut best = 0f32;
    for pixel_y in first_y..last_y {
        for pixel_x in first_x..last_x {
            let horizontal = (pixel_x as f32 + 1.).min(x + size) - (pixel_x as f32).max(x);
            let vertical = (pixel_y as f32 + 1.).min(y + size) - (pixel_y as f32).max(y);
            best = best.max(horizontal.clamp(0., 1.) * vertical.clamp(0., 1.));
        }
    }
    best
}

/// Height of a sampled contour at `u`, matching the polyline the painter draws.
fn interpolate_samples(samples: &[f32; WAVE_SAMPLES + 1], u: f32) -> f32 {
    let scaled = u.clamp(0., 1.) * WAVE_SAMPLES as f32;
    let index = scaled.floor().clamp(0., (WAVE_SAMPLES - 1) as f32) as usize;
    let fraction = scaled - index as f32;
    samples[index] + (samples[index + 1] - samples[index]) * fraction
}

/// Combined alpha of the wave fill at a height above the bottom of the area.
///
/// Every fill shares the accent colour, so the painted result only depends on
/// how many fills cover a pixel.
fn liquid_alpha_at(lines: &[f32; WAVE_BASELINES.len()], height: f32, fills: &[f32]) -> f32 {
    let mut remaining = 1f32;
    for line in lines {
        for (feather, fill) in fills.iter().enumerate() {
            if *line - feather as f32 * WAVE_FEATHER_STEP >= height {
                remaining *= 1. - fill;
            }
        }
    }
    1. - remaining
}

/// Peak combined alpha of the wave across the animation area.
fn liquid_peak_alpha(width: f32, height: f32, phase: f32, strength: f32) -> f32 {
    let fills: [f32; WAVE_FEATHERS] = std::array::from_fn(|feather| {
        quantised_alpha(wave_fill_alpha(feather, strength))
    });
    let samples: [[f32; WAVE_SAMPLES + 1]; WAVE_BASELINES.len()] =
        std::array::from_fn(|layer| wave_line_samples(height, layer, phase));
    let columns = width.ceil().max(1.) as usize;
    let mut peak = 0f32;
    let mut lines = [0f32; WAVE_BASELINES.len()];
    for column in 0..columns {
        let u = (column as f32 + 0.5) / width;
        for (layer, sample) in samples.iter().enumerate() {
            lines[layer] = interpolate_samples(sample, u);
        }
        // A feather covers every pixel below its contour, so the number of
        // covering feathers only changes at a contour height.
        let mut thresholds = [0f32; WAVE_BASELINES.len() * WAVE_FEATHERS];
        for layer in 0..WAVE_BASELINES.len() {
            for feather in 0..WAVE_FEATHERS {
                thresholds[layer * WAVE_FEATHERS + feather] =
                    lines[layer] - feather as f32 * WAVE_FEATHER_STEP;
            }
        }
        thresholds.sort_by(|first, second| {
            first
                .partial_cmp(second)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut previous = 0f32;
        for threshold in thresholds {
            if threshold <= previous {
                continue;
            }
            let end = threshold.min(height);
            if end <= previous {
                continue;
            }
            peak = peak.max(liquid_alpha_at(&lines, end, &fills));
            previous = end;
            if previous >= height {
                break;
            }
        }
        if previous < height {
            peak = peak.max(liquid_alpha_at(&lines, height, &fills));
        }
    }
    peak
}

/// Peak combined alpha of the grid across the animation area.
///
/// The grid is a set of thin quads, so a pixel only sees a share of a line and
/// a crossing sees two of them. Every quad is therefore accumulated with the
/// same source-over rule the painter uses, per pixel row and column.
fn grid_peak_alpha(width: f32, height: f32, phase: f32, strength: f32, unit: f32) -> f32 {
    let spacing = grid_spacing(width, height, unit);
    let pulse = grid_pulse(phase);
    let thickness = 0.65 * unit;
    let segment_height = height / 8.;
    let last_row = ((height / spacing) as usize).min(32);
    let last_column = ((width / spacing) as usize).min(48);
    let rows = height.ceil().max(1.) as usize;
    let columns = width.ceil().max(1.) as usize;

    // The horizontal lines span the full width and fade towards the text.
    let mut horizontal = vec![0f32; rows];
    for line in 0..=last_row {
        let top = line as f32 * spacing;
        let fade = (top / height).powf(1.5);
        let alpha = quantised_alpha(grid_line_alpha(pulse, fade, strength));
        let first = (top - thickness).floor() as i32;
        let last = top.ceil() as i32;
        for row in first.max(0)..=last.min(rows as i32 - 1) {
            let coverage = rect_coverage(top, thickness, row as f32);
            if coverage <= 0. {
                continue;
            }
            let index = row as usize;
            horizontal[index] = 1. - (1. - horizontal[index]) * (1. - alpha * coverage);
        }
    }

    // The vertical lines are split into eight segments that fade towards the
    // text. Every segment covers the same columns, so the widest share of a
    // line bounds what any pixel column can receive.
    let mut widest = 0f32;
    for line in 0..=last_column {
        let left = line as f32 * spacing;
        let first = (left - thickness).floor() as i32;
        let last = left.ceil() as i32;
        for column in first.max(0)..=last.min(columns as i32 - 1) {
            widest = widest.max(rect_coverage(left, thickness, column as f32));
        }
    }

    let mut peak = 0f32;
    for row in 0..rows {
        let y = row as f32;
        let mut vertical = 0f32;
        for segment in 0..8 {
            let top = segment as f32 * segment_height;
            let overlap = rect_coverage(top, segment_height, y);
            if overlap <= 0. {
                continue;
            }
            let fade = ((segment as f32 + 0.5) / 8.).powf(1.5);
            let alpha =
                quantised_alpha(grid_line_alpha(pulse, fade, strength)) * widest * overlap;
            vertical = 1. - (1. - vertical) * (1. - alpha);
        }
        peak = peak.max(1. - (1. - horizontal[row]) * (1. - vertical));
    }
    peak
}

/// Peak combined alpha of the matrix across the animation area.
fn matrix_peak_alpha(width: f32, height: f32, phase: f32, strength: f32, unit: f32) -> f32 {
    let pixel = matrix_pixel(unit);
    let row_height = pixel * 11.;
    let columns = matrix_columns(width, unit);
    let mut peak = 0f32;
    for column in 0..columns {
        let seed = ((column * 37 + 11) % 101) as f32 / 101.;
        let head = ((phase + seed).fract() * (height + row_height * MATRIX_TRAIL as f32))
            - row_height;
        for trail in 0..MATRIX_TRAIL {
            let y = head - trail as f32 * row_height;
            if y + pixel * 7. < 0. || y > height {
                continue;
            }
            let edge = (y / height * 3.).clamp(0., 1.);
            let alpha = quantised_alpha(matrix_glyph_alpha(trail, edge, strength));
            let glyph = GLYPHS[(column * 7 + trail * 3 + (phase * 10.) as usize) % GLYPHS.len()];
            let x = (column as f32 + 0.5) * width / columns as f32;
            for (row, bits) in glyph.into_iter().enumerate() {
                for bit in 0..5 {
                    if bits & (1 << (4 - bit)) != 0 {
                        let coverage = square_coverage(
                            x + bit as f32 * pixel,
                            y + row as f32 * pixel,
                            pixel * 0.8,
                        );
                        peak = peak.max(alpha * coverage);
                    }
                }
            }
        }
    }
    peak
}

/// The red, green and blue channels of a packed colour.
fn rgb_channels(rgb: u32) -> [f32; 3] {
    [
        ((rgb >> 16) & 0xff) as f32,
        ((rgb >> 8) & 0xff) as f32,
        (rgb & 0xff) as f32,
    ]
}

/// Relative luminance of a colour, in 0-1.
fn relative_luminance(rgb: [f32; 3]) -> f32 {
    let channel = |value: f32| {
        let value = (value / 255.).clamp(0., 1.);
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// WCAG-style contrast ratio between two colours.
fn contrast_ratio(background: [f32; 3], painted: [f32; 3]) -> f32 {
    let first = relative_luminance(painted);
    let second = relative_luminance(background);
    let (lighter, darker) = if first > second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dark pane background of the app, as measured on screen.
    const DARK_PANE: u32 = 0x121214;
    /// The paper colour of the monitter light preset: the lightest opaque pane.
    const LIGHT_PANE: u32 = 0xf7f7f7;
    /// The accent both monitter presets use.
    const ACCENT: u32 = 0x00a8f0;

    /// Lowest peak contrast a pattern may reach, in 0-255 channel units.
    ///
    /// `palette.fill(0)`, the faintest activity surface the design system
    /// paints, is a 3.5% tint: 7.6/255 over the dark pane and 7.4/255 over the
    /// light one. A pattern below that is fainter than any surface step the
    /// app treats as visible, so it has stopped reading as an animation.
    const LEGIBLE_MIN: f32 = 7.;

    /// Highest peak contrast a pattern may reach, in 0-255 channel units.
    ///
    /// A pane decoration sits behind the text, so it may tint the pane by at
    /// most a quarter of a channel range before it competes with the content.
    /// Raised from 64 on 2026-11-16 when Alex found the Pulse grid far too
    /// subtle: the grid now pulses about as strongly as the Liquid wave and
    /// Matrix trail at the reference pane, and its thick-line case at 200%
    /// interface scale over the light pane is the loudest measured peak.
    const LEGIBLE_MAX: f32 = 88.;

    /// The reference pane: a 900x600 chat pane with the default 45% extent and
    /// the default 125% interface scale.
    const REFERENCE_PANE: (f32, f32) = (900., 600.);
    const REFERENCE_EXTENT: i64 = 45;
    const REFERENCE_UNIT: f32 = 1.25;

    fn measure(
        pattern: PanePattern,
        background: u32,
        width: f32,
        height: f32,
        percent: i64,
        unit: f32,
        motion: bool,
    ) -> PatternContrast {
        measure_pattern_contrast(
            pattern,
            background,
            ACCENT,
            width,
            height,
            crate::native_motion::ActivityExtent::new(Some(percent)),
            unit,
            motion,
        )
    }

    #[::core::prelude::v1::test]
    fn every_pattern_stays_inside_the_legible_band() {
        for background in [DARK_PANE, LIGHT_PANE] {
            for pattern in [PanePattern::Liquid, PanePattern::Grid, PanePattern::Matrix] {
                for percent in [20i64, 45, 90] {
                    for (width, height) in [(720., 480.), (1200., 800.)] {
                        for unit in [0.8f32, 1.25, 2.0] {
                            let measured =
                                measure(pattern, background, width, height, percent, unit, true);
                            assert!(
                                measured.peak >= LEGIBLE_MIN && measured.peak <= LEGIBLE_MAX,
                                "{pattern:?} measured a peak contrast of {:.2} over {background:#08x} at {percent}% extent on a {width}x{height} pane at interface scale {unit}",
                                measured.peak,
                            );
                        }
                    }
                }
            }
        }
    }

    #[::core::prelude::v1::test]
    fn the_patterns_keep_the_contrast_they_were_tuned_for() {
        // Measured peaks on the reference pane: Liquid 46.57 dark and 52.29
        // light, Grid about 49 and 55 (raised from 19.26 and 21.62 on 2026-11-16 because the
        // pulse was too subtle), Matrix 53.49 and 60.05. The wave used
        // to crest at 3.5 alpha, which measures 17.49 over the dark pane: far
        // under the floor of this window, so a silent return to it fails here.
        let expected = [
            (PanePattern::Liquid, DARK_PANE, 42., 52.),
            (PanePattern::Liquid, LIGHT_PANE, 48., 58.),
            (PanePattern::Grid, DARK_PANE, 44., 54.),
            (PanePattern::Grid, LIGHT_PANE, 49., 60.),
            (PanePattern::Matrix, DARK_PANE, 50., 57.),
            (PanePattern::Matrix, LIGHT_PANE, 56., 63.),
        ];
        for (pattern, background, low, high) in expected {
            let measured = measure(
                pattern,
                background,
                REFERENCE_PANE.0,
                REFERENCE_PANE.1,
                REFERENCE_EXTENT,
                REFERENCE_UNIT,
                true,
            );
            assert!(
                measured.peak >= low && measured.peak <= high,
                "{pattern:?} measured a peak contrast of {:.2} over {background:#08x}, outside the tuned window {low}..={high}",
                measured.peak,
            );
        }
    }

    #[::core::prelude::v1::test]
    fn the_reduced_motion_presentation_stays_visible() {
        for background in [DARK_PANE, LIGHT_PANE] {
            for pattern in [PanePattern::Liquid, PanePattern::Grid, PanePattern::Matrix] {
                let measured = measure(
                    pattern,
                    background,
                    REFERENCE_PANE.0,
                    REFERENCE_PANE.1,
                    REFERENCE_EXTENT,
                    REFERENCE_UNIT,
                    false,
                );
                assert!(
                    measured.peak >= 3.,
                    "the reduced-motion {pattern:?} measured only {:.2} over {background:#08x}",
                    measured.peak,
                );
            }
        }
    }

    #[::core::prelude::v1::test]
    fn the_measurement_follows_the_animation_extent() {
        for percent in [20i64, 45, 90] {
            let measured =
                measure(PanePattern::Grid, DARK_PANE, 1200., 800., percent, REFERENCE_UNIT, true);
            assert!(
                (measured.area_height - 800. * percent as f32 / 100.).abs() < 0.01,
                "the {percent}% extent measured an area of {} instead of {}",
                measured.area_height,
                800. * percent as f32 / 100.,
            );
        }
        // The extent reaches the geometry and not only the area: the grid
        // spacing follows the height of the animation area, so a taller area
        // spaces its lines differently and measures another grid.
        let short = measure(PanePattern::Grid, DARK_PANE, 600., 2000., 20, REFERENCE_UNIT, true);
        let tall = measure(PanePattern::Grid, DARK_PANE, 600., 2000., 90, REFERENCE_UNIT, true);
        assert_ne!(
            grid_spacing(600., short.area_height, REFERENCE_UNIT),
            grid_spacing(600., tall.area_height, REFERENCE_UNIT),
            "the extent did not reach the grid spacing"
        );
        assert!(
            (short.peak - tall.peak).abs() > 0.1,
            "the grid measured the same {:.2} at 20% and 90% extent",
            short.peak,
        );
    }

    #[::core::prelude::v1::test]
    fn the_measurement_models_the_painted_wave() {
        // The painter stores the twelve wave fills as 7, 6, 4 and 3 in 0-255
        // and stacks them from the contour down to the bottom of the area.
        let mut remaining = 1f32;
        for fill in [7., 6., 4., 3.] {
            remaining *= 1. - fill / 255.;
        }
        let expected = 1. - remaining.powi(3);
        let measured = measure(
            PanePattern::Liquid,
            DARK_PANE,
            REFERENCE_PANE.0,
            REFERENCE_PANE.1,
            REFERENCE_EXTENT,
            REFERENCE_UNIT,
            true,
        );
        assert!(
            (measured.peak_alpha - expected).abs() < 0.0001,
            "the wave measured an alpha of {} instead of {expected}",
            measured.peak_alpha,
        );
        // That share of the accent over the dark pane is 46.57 of the blue channel.
        assert!((measured.peak - expected * 220.).abs() < 0.01);
    }

    #[::core::prelude::v1::test]
    fn the_measurement_reports_the_dominant_channel() {
        let dark = measure(
            PanePattern::Matrix,
            DARK_PANE,
            REFERENCE_PANE.0,
            REFERENCE_PANE.1,
            REFERENCE_EXTENT,
            REFERENCE_UNIT,
            true,
        );
        assert_eq!(dark.peak_channel, 2, "the accent lifts blue on a dark pane");
        let light = measure(
            PanePattern::Matrix,
            LIGHT_PANE,
            REFERENCE_PANE.0,
            REFERENCE_PANE.1,
            REFERENCE_EXTENT,
            REFERENCE_UNIT,
            true,
        );
        assert_eq!(light.peak_channel, 0, "the accent darkens red on a light pane");
    }

    #[::core::prelude::v1::test]
    fn sampled_wave_reaches_the_top_of_the_animation_area() {
        for area in [160., 320., 640.] {
            let mut highest = 0f32;
            for phase_step in 0..32 {
                let phase = phase_step as f32 / 32.;
                for layer in 0..WAVE_BASELINES.len() {
                    for sample in 0..=48 {
                        let u = sample as f32 / 48.;
                        highest = highest.max(wave_line_offset(area, layer, u, phase));
                    }
                }
            }
            assert!(
                highest <= wave_form_extent(area) + 0.01,
                "sampled wave rose to {highest}, past the {area}px area extent"
            );
            assert!(
                highest >= area * 0.95,
                "sampled wave only reached {highest} of the {area}px area"
            );
        }
    }

    #[::core::prelude::v1::test]
    fn wave_body_fills_the_animation_area() {
        for area in [80., 200., 480., 900.] {
            assert!(
                (wave_form_extent(area) - area).abs() < 0.01,
                "wave extent {} should fill the {area}px area",
                wave_form_extent(area)
            );
        }
    }

    #[::core::prelude::v1::test]
    fn wave_contours_stay_inside_the_animation_area() {
        for area in [80., 200., 480.] {
            for baseline in WAVE_BASELINES {
                let crest = area * (baseline + WAVE_AMPLITUDE);
                let trough = area * (baseline - WAVE_AMPLITUDE);
                assert!(crest <= area, "crest {crest} exceeds the {area}px area");
                assert!(trough >= 0., "trough {trough} falls below the area");
            }
        }
    }

    #[::core::prelude::v1::test]
    fn normalised_wave_stays_within_the_declared_amplitude() {
        for phase_step in 0..64 {
            let phase = phase_step as f32 / 64.;
            for sample in 0..=48 {
                let u = sample as f32 / 48.;
                for layer in 0..WAVE_BASELINES.len() {
                    let wave = ((u * TAU * 1.4 + phase * TAU + layer as f32 * 1.9).sin()
                        + 0.35 * (u * TAU * 2.8 - phase * TAU).sin())
                        / WAVE_HARMONICS;
                    assert!(
                        wave <= 1. && wave >= -1.,
                        "wave {wave} left the amplitude range"
                    );
                }
            }
        }
    }
}
