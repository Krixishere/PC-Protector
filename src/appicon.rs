//! Render a gradient shield with a pulse line.
//! Shared by the window, tray and executable resource tool.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    None,
    Warn,
    Crash,
}

const TOP: [f32; 3] = [56.0, 231.0, 184.0];
const BOTTOM: [f32; 3] = [12.0, 127.0, 142.0];
const RIM: [f32; 3] = [127.0, 251.0, 218.0];
const PULSE: [(f32, f32); 6] = [
    (0.22, 0.53),
    (0.37, 0.53),
    (0.445, 0.34),
    (0.545, 0.71),
    (0.615, 0.53),
    (0.78, 0.53),
];

fn half_width(y: f32) -> Option<f32> {
    if !(0.05..=0.95).contains(&y) {
        return None;
    }
    if y <= 0.5 {
        Some(0.36)
    } else {
        let t = ((y - 0.5) / 0.45).clamp(0.0, 1.0);
        Some(0.36 * (t * std::f32::consts::FRAC_PI_2).cos().powf(0.75))
    }
}

/// Test whether a normalized point is inside the inset shield.
fn in_shield(x: f32, y: f32, inset: f32) -> bool {
    let dx = (x - 0.5).abs();
    let Some(w) = half_width(y) else { return false };
    if dx > w - inset {
        return false;
    }
    // A shallow peak centers the top edge.
    let top = 0.17 - 0.11 * (1.0 - dx / 0.36).max(0.0) + inset;
    y >= top && y <= 0.95 - inset * 1.4
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let (wx, wy) = (p.0 - a.0, p.1 - a.1);
    let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    let (cx, cy) = (a.0 + vx * t, a.1 + vy * t);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

fn on_pulse(x: f32, y: f32, width: f32) -> bool {
    PULSE
        .windows(2)
        .any(|s| dist_to_segment((x, y), s[0], s[1]) <= width / 2.0)
}

/// Return straight-alpha RGBA pixels in top-down order.
pub fn render(size: u32, badge: Badge) -> Vec<u8> {
    let n = size as usize;
    let mut out = vec![0u8; n * n * 4];
    const SS: usize = 4;
    let rim = (1.4 / size as f32).max(0.03);
    let pulse_w = (1.6 / size as f32).max(0.075);
    let badge_color = match badge {
        Badge::None => None,
        Badge::Warn => Some([245.0, 158.0, 11.0]),
        Badge::Crash => Some([239.0, 68.0, 68.0]),
    };
    let (bx, by, br) = (0.79, 0.79, 0.2);
    for py in 0..n {
        for px in 0..n {
            let mut acc = [0.0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    let mut color: Option<[f32; 3]> = None;
                    if in_shield(x, y, 0.0) {
                        let t = ((x * 0.35 + y) / 1.2).clamp(0.0, 1.0);
                        let mut c = [0.0; 3];
                        for i in 0..3 {
                            c[i] = TOP[i] + (BOTTOM[i] - TOP[i]) * t;
                        }
                        if !in_shield(x, y, rim) {
                            for i in 0..3 {
                                c[i] = c[i] * 0.45 + RIM[i] * 0.55;
                            }
                        } else if y < 0.42 && x < 0.5 {
                            // Soft highlight near the top left.
                            let g = (1.0 - ((x - 0.33).powi(2) + (y - 0.27).powi(2)).sqrt() / 0.25)
                                .max(0.0)
                                * 0.18;
                            for v in c.iter_mut() {
                                *v += (255.0 - *v) * g;
                            }
                        }
                        if on_pulse(x, y, pulse_w) {
                            c = [255.0, 255.0, 255.0];
                        }
                        color = Some(c);
                    }
                    if let Some(bc) = badge_color {
                        let d = ((x - bx).powi(2) + (y - by).powi(2)).sqrt();
                        if d <= br + 0.05 {
                            color = Some(if d <= br { bc } else { [255.0, 255.0, 255.0] });
                        }
                    }
                    if let Some(c) = color {
                        acc[0] += c[0];
                        acc[1] += c[1];
                        acc[2] += c[2];
                        acc[3] += 1.0;
                    }
                }
            }
            if acc[3] > 0.0 {
                let i = (py * n + px) * 4;
                out[i] = (acc[0] / acc[3]).round() as u8;
                out[i + 1] = (acc[1] / acc[3]).round() as u8;
                out[i + 2] = (acc[2] / acc[3]).round() as u8;
                out[i + 3] = (acc[3] * 255.0 / (SS * SS) as f32).round() as u8;
            }
        }
    }
    out
}

/// RT_ICON data with a DIB header, bottom-up BGRA pixels and AND mask.
/// Used by embed_icon.
#[allow(dead_code)]
pub fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let n = size as usize;
    let mask_row = ((n + 31) / 32) * 4;
    let mut v = Vec::with_capacity(40 + n * n * 4 + mask_row * n);
    let header: [u32; 10] = [
        40,
        size,
        size * 2,
        0x0020_0001,
        0,
        (n * n * 4) as u32,
        0,
        0,
        0,
        0,
    ];
    // The fourth word packs biPlanes (1) and biBitCount (32).
    for h in header {
        v.extend_from_slice(&h.to_le_bytes());
    }
    for y in (0..n).rev() {
        for x in 0..n {
            let i = (y * n + x) * 4;
            v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    for y in (0..n).rev() {
        let mut row = vec![0u8; mask_row];
        for x in 0..n {
            if rgba[(y * n + x) * 4 + 3] == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        v.extend_from_slice(&row);
    }
    v
}

#[allow(dead_code)]
pub const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];
