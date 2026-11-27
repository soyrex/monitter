//! Rectangle geometry shared by the GPUI painter and CPU measurement.
use std::f32::consts::TAU;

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
    let pixel = (1.25 * unit).max(1.);
    let row_height = pixel * 11.;
    let columns = ((width / (34. * unit)).ceil() as usize).clamp(1, 32);
    for col in 0..columns {
        let seed = ((col * 37 + 11) % 101) as f32 / 101.;
        let head = ((phase + seed).fract() * (height + row_height * 7.)) - row_height;
        for trail in 0..7 {
            let y = head - trail as f32 * row_height;
            if y + pixel * 7. < 0. || y > height {
                continue;
            }
            let edge = (y / height * 3.).clamp(0., 1.);
            let alpha = (1. - trail as f32 / 7.) * 62. * edge * strength;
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
    let spacing = (30. * unit).max(width / 48.).max(height / 32.);
    let pulse = 0.5 + 0.5 * (phase * TAU).sin();
    for row in 0..=((height / spacing) as usize).min(32) {
        let y = row as f32 * spacing;
        let fade = (y / height).powf(1.5);
        rect(
            left,
            top + y,
            width,
            0.65 * unit,
            (7. + pulse * 12.) * fade * strength,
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
                (7. + pulse * 12.) * fade * strength,
            );
        }
    }
}
