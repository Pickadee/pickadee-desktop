//! Sensor data ready for the viewer: cropped to the image area, and summarised as a histogram.

use std::ops::Range;

use crate::decode::CfaImage;

pub const BINS: usize = 256;

/// The 2×2 pattern as seen from a new origin `dx`, `dy` pixels to the right and down.
pub fn shift_pattern(pattern: &str, dx: usize, dy: usize) -> String {
    let p: Vec<char> = pattern.chars().collect();
    if p.len() != 4 {
        return pattern.to_string();
    }
    (0..4).map(|i| p[((i / 2 + dy) % 2) * 2 + (i % 2 + dx) % 2]).collect()
}

impl CfaImage {
    /// Only the image area (the decoder's crop), with the pattern adjusted to the new origin.
    pub fn cropped(self) -> CfaImage {
        let Some([x0, y0, w, h]) = self.crop else { return self };
        if x0 + w > self.width || y0 + h > self.height {
            return CfaImage { crop: None, ..self };
        }
        let mut data = Vec::with_capacity(w * h);
        for row in y0..y0 + h {
            let start = row * self.width + x0;
            data.extend_from_slice(&self.data[start..start + w]);
        }
        CfaImage { width: w, height: h, cfa: shift_pattern(&self.cfa, x0, y0), crop: None, data, ..self }
    }
}

/// How each colour's photosites spread on a display (gamma 2.2) scale, and the share of them
/// clipped: at or above 98% of the white level, or within 0.2% of the black level.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// Red, green, blue; `BINS` bins each.
    pub bins: [Vec<u32>; 3],
    pub highlights: [f32; 3],
    pub shadows: [f32; 3],
}

pub fn histogram(img: &CfaImage) -> Histogram {
    let (colors, tables) = (colors(img), tables(img));
    // Bands of rows on several threads: one thread takes ~90 ms for a 26 Mpx frame, which would
    // sit between the decode and the photo on screen. The counts add up to the same histogram.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let band = img.height.div_ceil(threads).max(1);
    let mut total = Counts::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..img.height)
            .step_by(band)
            .map(|y0| {
                let (colors, tables) = (&colors, &tables);
                s.spawn(move || count_rows(img, colors, tables, y0..(y0 + band).min(img.height)))
            })
            .collect();
        for handle in handles {
            total.add(&handle.join().expect("histogram thread panicked"));
        }
    });
    let count = total.count;
    let share = |n: [u64; 3]| [0, 1, 2].map(|c| if count[c] == 0 { 0.0 } else { n[c] as f32 / count[c] as f32 });
    Histogram { highlights: share(total.high), shadows: share(total.low), bins: total.bins }
}

/// Colour (0 red, 1 green, 2 blue) at each position of the 2×2 pattern.
fn colors(img: &CfaImage) -> Vec<usize> {
    img.cfa
        .chars()
        .map(|c| match c {
            'R' => 0,
            'G' => 1,
            _ => 2,
        })
        .collect()
}

/// One lookup table per pattern position: raw value → (bin, highlight, shadow).
fn tables(img: &CfaImage) -> Vec<Vec<(u8, bool, bool)>> {
    (0..4)
        .map(|i| {
            (0..=u16::MAX)
                .map(|raw| {
                    let v = ((f32::from(raw) - img.black[i]) / (img.white[i] - img.black[i])).clamp(0.0, 1.0);
                    ((v.powf(1.0 / 2.2) * (BINS - 1) as f32).round() as u8, v >= 0.98, v <= 0.002)
                })
                .collect()
        })
        .collect()
}

struct Counts {
    bins: [Vec<u32>; 3],
    high: [u64; 3],
    low: [u64; 3],
    count: [u64; 3],
}

impl Counts {
    fn new() -> Self {
        Self { bins: [vec![0; BINS], vec![0; BINS], vec![0; BINS]], high: [0; 3], low: [0; 3], count: [0; 3] }
    }

    fn add(&mut self, other: &Counts) {
        for c in 0..3 {
            for (a, b) in self.bins[c].iter_mut().zip(&other.bins[c]) {
                *a += b;
            }
            self.high[c] += other.high[c];
            self.low[c] += other.low[c];
            self.count[c] += other.count[c];
        }
    }
}

fn count_rows(img: &CfaImage, colors: &[usize], tables: &[Vec<(u8, bool, bool)>], rows: Range<usize>) -> Counts {
    let mut n = Counts::new();
    for y in rows {
        let row = &img.data[y * img.width..(y + 1) * img.width];
        for (x, &raw) in row.iter().enumerate() {
            let i = (y % 2) * 2 + x % 2;
            let c = colors.get(i).copied().unwrap_or(1);
            let (bin, h, l) = tables[i][raw as usize];
            n.bins[c][bin as usize] += 1;
            n.high[c] += u64::from(h);
            n.low[c] += u64::from(l);
            n.count[c] += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: usize, height: usize, data: Vec<u16>, crop: Option<[usize; 4]>) -> CfaImage {
        CfaImage {
            make: "Test".into(),
            model: "Test".into(),
            width,
            height,
            cfa: "RGGB".into(),
            black: [0.0; 4],
            white: [1000.0; 4],
            wb: [2.0, 1.0, 1.5, f32::NAN],
            crop,
            orientation: 1,
            matrix: crate::color::IDENTITY,
            data,
        }
    }

    #[test]
    fn shifting_a_pattern_moves_its_origin() {
        assert_eq!(shift_pattern("RGGB", 0, 0), "RGGB");
        assert_eq!(shift_pattern("RGGB", 1, 0), "GRBG");
        assert_eq!(shift_pattern("RGGB", 0, 1), "GBRG");
        assert_eq!(shift_pattern("RGGB", 1, 1), "BGGR");
        assert_eq!(shift_pattern("RGGB", 26, 20), "RGGB");
    }

    #[test]
    fn cropping_keeps_the_image_area_and_its_pattern() {
        let data: Vec<u16> = (0..6 * 4).collect();
        let cropped = image(6, 4, data, Some([1, 1, 3, 2])).cropped();
        assert_eq!((cropped.width, cropped.height, cropped.crop), (3, 2, None));
        assert_eq!(cropped.data, vec![7, 8, 9, 13, 14, 15]);
        assert_eq!(cropped.cfa, "BGGR");
        let uncropped = image(2, 2, vec![1, 2, 3, 4], None).cropped();
        assert_eq!(uncropped.data, vec![1, 2, 3, 4]);
    }

    #[test]
    fn the_histogram_counts_each_colour_and_its_clipping() {
        // RGGB 2×2: R at 1000 (clipped), two greens at 0 (crushed) and 1000, B at 250.
        let h = histogram(&image(2, 2, vec![1000, 0, 1000, 250], None));
        assert_eq!(h.bins[0][BINS - 1], 1);
        assert_eq!((h.bins[1][0], h.bins[1][BINS - 1]), (1, 1));
        let b_bin = ((0.25f32).powf(1.0 / 2.2) * (BINS - 1) as f32).round() as usize;
        assert_eq!(h.bins[2][b_bin], 1);
        assert_eq!(h.highlights, [1.0, 0.5, 0.0]);
        assert_eq!(h.shadows, [0.0, 0.5, 0.0]);
    }

    #[test]
    fn bands_of_rows_add_up_to_the_whole_frame() {
        // Odd sizes, so the bands split unevenly and start on both row parities.
        let (w, h) = (37, 23);
        let data: Vec<u16> = (0..w * h).map(|i| ((i * 7919) % 1100) as u16).collect();
        let img = image(w, h, data, None);
        let (colors, tables) = (colors(&img), tables(&img));
        let whole = count_rows(&img, &colors, &tables, 0..h);
        let banded = histogram(&img);
        assert_eq!(banded.bins, whole.bins);
        let count: u64 = whole.count.iter().sum();
        assert_eq!(count, (w * h) as u64);
        assert_eq!(banded.highlights[1], whole.high[1] as f32 / whole.count[1] as f32);
        assert_eq!(banded.shadows[0], whole.low[0] as f32 / whole.count[0] as f32);
    }
}
