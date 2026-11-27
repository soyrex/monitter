//! Rectangle geometry shared by the GPUI painter and CPU measurement.
use std::f32::consts::TAU;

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
    ((width / (12. * unit)).ceil() as usize).clamp(1, 72)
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
        let seed = ((col * 37 + 11) % 101) as f32 / 101.;
        let head = ((phase + seed).fract() * (height + row_height * MATRIX_TRAIL as f32)) - row_height;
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
