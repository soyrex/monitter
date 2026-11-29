//! Pattern geometry shared by the GPUI painter and CPU measurement.
use std::f32::consts::TAU;

/// Baselines of the three contours as a fraction of the animation area, front
/// to back. The crest of the back contour reaches the top of the area, so the
/// wave body fills the area exactly and the owner sees the effect occupy the
/// share of the pane they chose.
pub(crate) const WAVE_BASELINES: [f32; 3] = [0.40, 0.65, 0.90];

/// Peak displacement of a contour as a fraction of the animation area.
pub(crate) const WAVE_AMPLITUDE: f32 = 0.10;

/// Combined amplitude of the two harmonics. Normalising by it keeps the wave
/// inside `[-1, 1]`, so a crest never rises past its baseline plus amplitude.
pub(crate) const WAVE_HARMONICS: f32 = 1.35;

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
pub(crate) const WAVE_SAMPLES: usize = 48;

/// Height of a wave contour above the bottom of the animation area, for the
/// sample at `u` across the pane width.
pub(crate) fn wave_line_offset(area_height: f32, layer: usize, u: f32, phase: f32) -> f32 {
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

/// Each contour is a polyline closed down to the pane bottom, in paint order.
pub(crate) fn liquid(
    mut contour: impl FnMut(&[(f32, f32); WAVE_SAMPLES + 1], f32),
    x: f32,
    bottom: f32,
    width: f32,
    height: f32,
    phase: f32,
    strength: f32,
) {
    for layer in 0..WAVE_BASELINES.len() {
        let samples = wave_line_samples(height, layer, phase);
        for feather in 0..WAVE_FEATHERS {
            let points = std::array::from_fn(|i| {
                let u = i as f32 / WAVE_SAMPLES as f32;
                (x + u * width, bottom - samples[i] - feather as f32 * WAVE_FEATHER_STEP)
            });
            contour(&points, wave_fill_alpha(feather, strength));
        }
    }
}

// Small vector bitmap letters avoid per-frame font shaping or glyph-cache work.
// Glyphs: M, O, N, I, T, R, A, X, 0, 1. Each row contains five pixels.
pub(crate) const GLYPHS: [[u8; 7]; 10] = [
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

/// Alpha of a grid line at rest in 0-255, before the pulse, fade and strength.
const GRID_ALPHA: f32 = 18.;

/// Extra grid alpha at the pulse peak, in 0-255.
const GRID_PULSE_ALPHA: f32 = 30.;

/// Alpha of the matrix trail head in 0-255, before the edge fade and strength.
const MATRIX_ALPHA: f32 = 62.;

/// Glyphs in one matrix trail.
pub(crate) const MATRIX_TRAIL: usize = 12;

/// Alpha of one grid line, before the 8-bit quantisation the painter applies.
pub(crate) fn grid_line_alpha(pulse: f32, fade: f32, strength: f32) -> f32 {
    (GRID_ALPHA + pulse * GRID_PULSE_ALPHA) * fade * strength
}

/// Alpha of one matrix trail glyph, before the 8-bit quantisation.
pub(crate) fn matrix_glyph_alpha(trail: usize, edge: f32, strength: f32) -> f32 {
    (1. - trail as f32 / MATRIX_TRAIL as f32) * MATRIX_ALPHA * edge * strength
}

/// Pulse of the grid: 0 at rest, 1 at its peak.
pub(crate) fn grid_pulse(phase: f32) -> f32 {
    0.5 + 0.5 * (phase * TAU).sin()
}

/// Distance between grid lines.
pub(crate) fn grid_spacing(width: f32, height: f32, unit: f32) -> f32 {
    (30. * unit).max(width / 48.).max(height / 32.)
}

/// Side of one matrix glyph pixel.
pub(crate) fn matrix_pixel(unit: f32) -> f32 {
    (1.25 * unit).max(1.)
}

/// Matrix columns across the pane width.
pub(crate) fn matrix_columns(width: f32, unit: f32) -> usize {
    ((width / (8. * unit)).ceil() as usize).clamp(1, 160)
}

/// Whole-cycle rates preserve continuity at the animation reset.
pub(crate) fn matrix_head(column: usize, phase: f32, height: f32, row_height: f32) -> f32 {
    let seed = ((column * 37 + 11) % 101) as f32 / 101.;
    let speed = 1 + (column * 7 % 3);
    ((phase * speed as f32 + seed).fract() * (height + row_height * MATRIX_TRAIL as f32)) - row_height
}

pub(crate) fn matrix(
    mut rect: impl FnMut(f32, f32, f32, f32, f32),
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    phase: f32,
    strength: f32,
    unit: f32,
) {
    let pixel = matrix_pixel(unit);
    let row_height = pixel * 11.;
    let columns = matrix_columns(width, unit);
    for col in 0..columns {
        let head = matrix_head(col, phase, height, row_height);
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
                            x + bit as f32 * pixel,
                            top + y + row as f32 * pixel,
                            pixel * 0.8,
                            pixel * 0.8,
                            alpha,
                        );
                    }
                }
            }
        }
    }
}

pub(crate) fn grid(
    mut rect: impl FnMut(f32, f32, f32, f32, f32),
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    phase: f32,
    strength: f32,
    unit: f32,
) {
    let spacing = grid_spacing(width, height, unit);
    let pulse = grid_pulse(phase);
    for row in 0..=((height / spacing) as usize).min(32) {
        let y = row as f32 * spacing;
        let fade = (y / height).powf(1.5);
        rect(
            left,
            top + y,
            width,
            0.65 * unit,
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
                x,
                top + y,
                0.65 * unit,
                height / 8.,
                grid_line_alpha(pulse, fade, strength),
            );
        }
    }
}
