//! CPU approximation of GPUI's rectangle painting, using production geometry.
//! Run: rustc --edition=2021 -O scripts/pane-pattern-contrast.rs -o /tmp/pane-pattern-contrast
//!      /tmp/pane-pattern-contrast [background-hex accent-hex]
//! The default backgrounds are the focused opaque Monitter light/dark chat pane colors (paper tinted 15%).
//! Pixels use 8x8 subpixel sampling, source-over in sRGB, and final 8-bit
//! rounding. This is not a GPU capture: sampling, color management, pane
//! translucency, custom backgrounds, and display scaling can change results.
#[path = "../desktop-gpui/src/activity_pattern_geometry.rs"]
mod geometry;

const W: usize = 400;
const H: usize = 200; // lower half of a 400 px-high pane
const S: usize = 8;

fn rgb(v: u32) -> [f32; 3] {
    [
        (v >> 16 & 255) as f32,
        (v >> 8 & 255) as f32,
        (v & 255) as f32,
    ]
}
fn measure(matrix: bool, phase: f32, strength: f32, bg: u32, accent: u32) -> [u8; 3] {
    let background = rgb(bg);
    let ink = rgb(accent);
    // Composite individual samples so intersections are represented correctly.
    let mut pixels = vec![background; W * H * S * S];
    let mut rect = |x: f32, y: f32, w: f32, h: f32, alpha: f32| {
        let a = alpha.clamp(0., 255.).round() / 255.;
        let x0 = ((x * S as f32).floor() as isize).clamp(0, (W * S) as isize) as usize;
        let x1 = (((x + w) * S as f32).ceil() as isize).clamp(0, (W * S) as isize) as usize;
        let y0 = ((y * S as f32).floor() as isize).clamp(0, (H * S) as isize) as usize;
        let y1 = (((y + h) * S as f32).ceil() as isize).clamp(0, (H * S) as isize) as usize;
        for sy in y0..y1 {
            for sx in x0..x1 {
                // Samples are at the center of each subpixel.
                let px = (sx as f32 + 0.5) / S as f32;
                let py = (sy as f32 + 0.5) / S as f32;
                if px < x || px >= x + w || py < y || py >= y + h {
                    continue;
                }
                let sample = &mut pixels[sy * W * S + sx];
                for c in 0..3 {
                    sample[c] += (ink[c] - sample[c]) * a;
                }
            }
        }
    };
    if matrix {
        geometry::matrix(&mut rect, 0., 0., W as f32, H as f32, phase, strength, 1.);
    } else {
        geometry::grid(&mut rect, 0., 0., W as f32, H as f32, phase, strength, 1.);
    }
    let mut peak = [0u8; 3];
    for y in 0..H {
        for x in 0..W {
            let mut sum = [0.; 3];
            for sy in 0..S {
                for sx in 0..S {
                    let p = pixels[(y * S + sy) * W * S + x * S + sx];
                    for c in 0..3 {
                        sum[c] += p[c];
                    }
                }
            }
            for c in 0..3 {
                let out = (sum[c] / (S * S) as f32).round() as i16;
                peak[c] = peak[c].max((out - background[c] as i16).unsigned_abs() as u8);
            }
        }
    }
    peak
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let cases = if args.is_empty() {
        vec![
            ("dark pane", 0x121212, 0x00a8f0),
            ("light pane", 0xf8f8f8, 0x00a8f0),
        ]
    } else if args.len() == 2 {
        vec![(
            "custom",
            u32::from_str_radix(args[0].trim_start_matches('#'), 16).expect("background hex"),
            u32::from_str_radix(args[1].trim_start_matches('#'), 16).expect("accent hex"),
        )]
    } else {
        panic!("provide both background and accent as RRGGBB");
    };
    for (name, bg, accent) in cases {
        for (pattern, is_matrix) in [("Grid", false), ("Matrix", true)] {
            for (phase, strength) in [(0., 1.), (0.25, 1.), (0.5, 1.), (0.75, 1.), (0.25, 0.35)] {
                println!("{name} bg={bg:06x} accent={accent:06x} {pattern} phase={phase:.2} strength={strength:.2} peak_abs_rgb_delta={:?}/255", measure(is_matrix, phase, strength, bg, accent));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_color_has_zero_delta() {
        assert_eq!(measure(false, 0.25, 1., 0x202020, 0x202020), [0; 3]);
    }
    #[test]
    fn no_strength_has_zero_delta() {
        assert_eq!(measure(true, 0.25, 0., 0xffffff, 0x00a8f0), [0; 3]);
    }
    #[test]
    fn real_patterns_change_pixels_and_reduced_motion_is_weaker() {
        for matrix in [false, true] {
            let full = measure(matrix, 0.25, 1., 0x202020, 0x00a8f0);
            let reduced = measure(matrix, 0.25, 0.35, 0x202020, 0x00a8f0);
            assert!(full.iter().any(|v| *v > 0));
            for c in 0..3 {
                assert!(reduced[c] <= full[c]);
            }
        }
    }
}
