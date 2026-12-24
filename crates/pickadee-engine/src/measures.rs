//! Sharpness measures on a plane. All are "more is sharper" and only mean something compared with
//! other frames of the same burst (spec §11.3): absolute values depend on the scene.
//! - `laplacian_variance`: variance of the 4-neighbour Laplacian (Pickadee's base measure).
//! - `smoothed_laplacian_variance`: the same after a 3×3 box blur, which removes most sensor
//!   noise; at high ISO raw noise otherwise reads as detail.
//! - `tenengrad`: mean squared Sobel gradient magnitude.
//! Values are scaled by 1e4 so typical numbers are readable.

use crate::green::Plane;

const SCALE: f64 = 1e4;

pub fn laplacian_variance(p: &Plane) -> f64 {
    laplacian_variance_where(p, |_, _| true)
}

/// Laplacian variance over the cells outside [x0, x1) × [y0, y1): the background around a subject.
pub fn laplacian_variance_outside(p: &Plane, [x0, y0, x1, y1]: [usize; 4]) -> f64 {
    laplacian_variance_where(p, |x, y| !((x0..x1).contains(&x) && (y0..y1).contains(&y)))
}

fn laplacian_variance_where(p: &Plane, keep: impl Fn(usize, usize) -> bool) -> f64 {
    if p.width < 3 || p.height < 3 {
        return 0.0;
    }
    let (mut sum, mut sum2, mut n) = (0f64, 0f64, 0f64);
    for y in 1..p.height - 1 {
        for x in 1..p.width - 1 {
            if !keep(x, y) {
                continue;
            }
            let i = y * p.width + x;
            let l =
                f64::from(p.data[i - 1] + p.data[i + 1] + p.data[i - p.width] + p.data[i + p.width] - 4.0 * p.data[i]);
            sum += l;
            sum2 += l * l;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return 0.0;
    }
    let mean = sum / n;
    (sum2 / n - mean * mean).max(0.0) * SCALE
}

pub fn smoothed_laplacian_variance(p: &Plane) -> f64 {
    laplacian_variance(&box3(p))
}

pub fn tenengrad(p: &Plane) -> f64 {
    if p.width < 3 || p.height < 3 {
        return 0.0;
    }
    let at = |x: usize, y: usize| f64::from(p.data[y * p.width + x]);
    let (mut sum, mut n) = (0f64, 0f64);
    for y in 1..p.height - 1 {
        for x in 1..p.width - 1 {
            let gx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1);
            let gy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1);
            sum += gx * gx + gy * gy;
            n += 1.0;
        }
    }
    sum / n * SCALE
}

/// 3×3 box blur; the one-pixel border is copied unchanged.
pub fn box3(p: &Plane) -> Plane {
    let mut out = p.clone();
    if p.width < 3 || p.height < 3 {
        return out;
    }
    for y in 1..p.height - 1 {
        for x in 1..p.width - 1 {
            let mut s = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    s += p.data[(y + dy - 1) * p.width + (x + dx - 1)];
                }
            }
            out.data[y * p.width + x] = s / 9.0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::green::Plane;

    fn plane(w: usize, h: usize, f: impl Fn(usize, usize) -> f32) -> Plane {
        Plane {
            width: w,
            height: h,
            data: (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect(),
        }
    }

    fn checker(blur: bool) -> Plane {
        let sharp = plane(32, 32, |x, y| if (x / 2 + y / 2) % 2 == 0 { 0.8 } else { 0.2 });
        if blur { box3(&sharp) } else { sharp }
    }

    #[test]
    fn a_flat_plane_has_no_sharpness() {
        let flat = plane(16, 16, |_, _| 0.5);
        assert_eq!(laplacian_variance(&flat), 0.0);
        assert_eq!(tenengrad(&flat), 0.0);
    }

    #[test]
    fn blur_lowers_every_measure() {
        let (sharp, soft) = (checker(false), checker(true));
        assert!(laplacian_variance(&sharp) > 2.0 * laplacian_variance(&soft));
        assert!(tenengrad(&sharp) > tenengrad(&soft));
        assert!(smoothed_laplacian_variance(&sharp) > smoothed_laplacian_variance(&soft));
    }

    #[test]
    fn smoothing_takes_out_pixel_noise_more_than_edges() {
        // Alternating single pixels (noise-like) against wide stripes (detail-like).
        let noise = plane(32, 32, |x, y| if (x + y) % 2 == 0 { 0.55 } else { 0.45 });
        let stripes = plane(32, 32, |x, _| if (x / 8) % 2 == 0 { 0.55 } else { 0.45 });
        let noise_kept = smoothed_laplacian_variance(&noise) / laplacian_variance(&noise);
        let stripes_kept = smoothed_laplacian_variance(&stripes) / laplacian_variance(&stripes);
        assert!(noise_kept < stripes_kept, "noise {noise_kept} stripes {stripes_kept}");
    }

    #[test]
    fn background_sharpness_leaves_out_the_subject() {
        // Detail on the left half only.
        let p = plane(32, 32, |x, y| if x < 16 && (x + y) % 2 == 0 { 0.8 } else { 0.2 });
        assert!(laplacian_variance_outside(&p, [16, 0, 32, 32]) > 0.0, "the left half is outside");
        assert_eq!(laplacian_variance_outside(&p, [0, 0, 18, 32]), 0.0, "only the flat right half is left");
        assert_eq!(laplacian_variance_outside(&p, [0, 0, 32, 32]), 0.0, "nothing left");
    }
}
