//! The green photosites of a Bayer image as a half-size plane: one value per 2×2 cell, the mean of
//! its two greens, normalised to 0–1 with the black and white levels. Green carries most of the
//! detail; using it straight from the sensor avoids both demosaicing and the camera's sharpening.

use pickadee_raw::CfaImage;

#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

/// The half-size green plane; None unless the pattern is a 2×2 Bayer pattern with two greens.
pub fn green_plane(img: &CfaImage) -> Option<Plane> {
    let p = img.cfa.as_bytes();
    let greens: Vec<usize> = (0..4).filter(|&i| p.get(i) == Some(&b'G')).collect();
    if p.len() != 4 || greens.len() != 2 || greens[0] + greens[1] != 3 {
        return None;
    }
    let (width, height) = (img.width / 2, img.height / 2);
    let mut data = Vec::with_capacity(width * height);
    for cy in 0..height {
        for cx in 0..width {
            let mut sum = 0.0f32;
            for &i in &greens {
                let (x, y) = (cx * 2 + i % 2, cy * 2 + i / 2);
                sum += (f32::from(img.data[y * img.width + x]) - img.black[i]) / (img.white[i] - img.black[i]);
            }
            data.push((sum / 2.0).clamp(0.0, 1.0));
        }
    }
    Some(Plane { width, height, data })
}

/// The side of `detail_peak`'s tiles, in green cells.
pub const DETAIL_TILE: usize = 32;

/// How far the sharpest part of the frame stands above the sensor's noise: the frame is
/// cut into `DETAIL_TILE`-cell tiles; in each, the detail between neighbouring cells (their mean
/// squared difference, across and down) less what noise alone gives, over that share. The noise
/// is the tile's own, from the difference of its two greens, which sample the same light: a robust
/// spread (median absolute deviation), so a little detail between them doesn't count as noise.
/// The largest over the frame: about 0 where nothing is in focus (a missed burst, empty sky),
/// whatever the scene's brightness or contrast; it falls as the ISO rises, so the check that reads
/// it allows for that (`suggest`). None unless the image is a Bayer one at least a tile in size.
pub fn detail_peak(img: &CfaImage) -> Option<f64> {
    let p = img.cfa.as_bytes();
    let greens: Vec<usize> = (0..4).filter(|&i| p.get(i) == Some(&b'G')).collect();
    if p.len() != 4 || greens.len() != 2 || greens[0] + greens[1] != 3 {
        return None;
    }
    let (w, h) = (img.width / 2, img.height / 2);
    let level = |i: usize, cx: usize, cy: usize| {
        (f64::from(img.data[(cy * 2 + i / 2) * img.width + cx * 2 + i % 2]) - f64::from(img.black[i]))
            / f64::from(img.white[i] - img.black[i])
    };
    const T: usize = DETAIL_TILE;
    let mut cell = vec![0f64; T * T];
    let mut diff = vec![0f64; T * T];
    let mut peak: Option<f64> = None;
    for ty in 0..h / T {
        for tx in 0..w / T {
            for y in 0..T {
                for x in 0..T {
                    let (a, b) = (level(greens[0], tx * T + x, ty * T + y), level(greens[1], tx * T + x, ty * T + y));
                    cell[y * T + x] = (a + b) / 2.0;
                    diff[y * T + x] = a - b;
                }
            }
            // The two greens' difference has twice a photosite's noise variance; a cell, their
            // mean, half of it: a quarter of the difference's.
            let mid = median(&mut diff);
            for d in diff.iter_mut() {
                *d = (*d - mid).abs();
            }
            let spread = 1.4826 * median(&mut diff);
            let noise = spread * spread / 4.0;
            if noise <= 0.0 {
                continue;
            }
            let (mut sum, mut n) = (0.0, 0.0);
            for y in 0..T {
                for x in 0..T {
                    let v = cell[y * T + x];
                    if x + 1 < T {
                        sum += (cell[y * T + x + 1] - v).powi(2);
                        n += 1.0;
                    }
                    if y + 1 < T {
                        sum += (cell[(y + 1) * T + x] - v).powi(2);
                        n += 1.0;
                    }
                }
            }
            let detail = (sum / n - 2.0 * noise) / (2.0 * noise);
            peak = Some(peak.map_or(detail, |p: f64| p.max(detail)));
        }
    }
    peak
}

/// The middle value (the upper one of an even count); reorders `v`.
fn median(v: &mut [f64]) -> f64 {
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f64::total_cmp).1
}

impl Plane {
    /// A `size`×`size` window centred on (cx, cy), shifted to lie inside the plane (Pickadee's rule),
    /// or the whole plane when it is smaller.
    pub fn window(&self, cx: usize, cy: usize, size: usize) -> Plane {
        let w = size.min(self.width);
        let h = size.min(self.height);
        let x0 = cx.saturating_sub(w / 2).min(self.width - w);
        let y0 = cy.saturating_sub(h / 2).min(self.height - h);
        let mut data = Vec::with_capacity(w * h);
        for y in y0..y0 + h {
            data.extend_from_slice(&self.data[y * self.width + x0..y * self.width + x0 + w]);
        }
        Plane { width: w, height: h, data }
    }

    /// The cells in [x0, x1) × [y0, y1), clamped to the plane (at least one cell).
    pub fn region(&self, [x0, y0, x1, y1]: [usize; 4]) -> Plane {
        let x0 = x0.min(self.width - 1);
        let y0 = y0.min(self.height - 1);
        let x1 = x1.clamp(x0 + 1, self.width);
        let y1 = y1.clamp(y0 + 1, self.height);
        let mut data = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            data.extend_from_slice(&self.data[y * self.width + x0..y * self.width + x1]);
        }
        Plane { width: x1 - x0, height: y1 - y0, data }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn cfa(width: usize, height: usize, pattern: &str, f: impl Fn(usize, usize) -> u16) -> CfaImage {
        CfaImage {
            make: "T".into(),
            model: "T".into(),
            width,
            height,
            cfa: pattern.into(),
            black: [0.0; 4],
            white: [1000.0; 4],
            wb: [1.0; 4],
            crop: None,
            orientation: 1,
            matrix: pickadee_raw::IDENTITY,
            data: (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect(),
        }
    }

    #[test]
    fn averages_the_two_greens_of_each_cell() {
        // RGGB: greens at (1,0) and (0,1) of each cell.
        let img = cfa(4, 2, "RGGB", |x, y| match (x % 2, y % 2) {
            (1, 0) => 200,
            (0, 1) => 400,
            _ => 1000,
        });
        let p = green_plane(&img).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert!(p.data.iter().all(|v| (v - 0.3).abs() < 1e-6), "{:?}", p.data);
        assert!(green_plane(&cfa(4, 2, "RGBG", |_, _| 0)).is_none(), "not a Bayer pattern");
    }

    #[test]
    fn windows_stay_inside_the_plane() {
        let p = Plane { width: 10, height: 8, data: (0..80).map(|v| v as f32).collect() };
        let w = p.window(9, 7, 4);
        assert_eq!((w.width, w.height), (4, 4));
        assert_eq!(w.data[0], (4 * 10 + 6) as f32, "shifted so it fits: starts at (6, 4)");
        let big = p.window(5, 4, 100);
        assert_eq!((big.width, big.height), (10, 8));
    }

    /// Repeatable noise, about normal, with standard deviation `sd`: a sum of four uniform draws
    /// from a hash of `i`.
    pub(crate) fn noisy(i: usize, sd: f64) -> f64 {
        let mut s = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
        let mut sum = 0.0;
        for _ in 0..4 {
            s ^= s >> 33;
            s = s.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            s ^= s >> 29;
            sum += (s >> 11) as f64 / (1u64 << 53) as f64 - 0.5;
        }
        // Each draw has variance 1/12; four of them, 1/3.
        sum * sd * 3f64.sqrt()
    }

    #[test]
    fn detail_peak_is_near_zero_with_nothing_in_focus_and_high_with_an_edge() {
        let noise = |x: usize, y: usize| noisy(y * 4096 + x, 8.0);
        // Grey with noise (empty sky), and the same with a slow gradient (a blurred bird).
        let sky = cfa(512, 512, "RGGB", |x, y| (400.0 + noise(x, y)).round() as u16);
        let soft = cfa(512, 512, "RGGB", |x, y| (300.0 + x as f64 * 0.6 + noise(x, y)).round() as u16);
        // A sharp stripe pattern in one corner only.
        let sharp = cfa(512, 512, "RGGB", |x, y| {
            let bars = if x < 64 && y < 64 && (x / 4) % 2 == 0 { 300.0 } else { 0.0 };
            (400.0 + bars + noise(x, y)).round() as u16
        });
        let (a, b, c) = (detail_peak(&sky).unwrap(), detail_peak(&soft).unwrap(), detail_peak(&sharp).unwrap());
        assert!(a < 0.5 && b < 0.5, "nothing in focus: {a}, {b}");
        assert!(c > 50.0, "one sharp corner is enough: {c}");
        // Brightness and contrast don't change it: the same scene, darker and at half the contrast.
        let dim = cfa(512, 512, "RGGB", |x, y| (100.0 + 0.5 * noise(x, y)).round() as u16);
        assert!(detail_peak(&dim).unwrap() < 0.5);
        assert!(detail_peak(&cfa(16, 16, "RGGB", |_, _| 0)).is_none(), "smaller than a tile");
        assert!(detail_peak(&cfa(64, 64, "RGBG", |_, _| 0)).is_none(), "not a Bayer pattern");
    }

    #[test]
    fn regions_are_clamped_to_the_plane() {
        let p = Plane { width: 10, height: 8, data: (0..80).map(|v| v as f32).collect() };
        let r = p.region([2, 3, 5, 100]);
        assert_eq!((r.width, r.height), (3, 5));
        assert_eq!(r.data[0], 32.0);
    }
}
