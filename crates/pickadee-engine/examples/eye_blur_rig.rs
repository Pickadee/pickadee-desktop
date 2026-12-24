//! Candidate measures of how soft the eye is, that do not depend on the eye's size,
//! contrast or brightness, computed on the same eye window the engine uses (facts-7).
//!
//!     cargo run --release -p pickadee-engine --example eye_blur_rig -- <in.csv> <out.csv> [threads]
//!
//! `in.csv`: id,path,eye_x,eye_y,eye_window (eye as fractions of the cropped image, window in
//! green cells). Writes one row per photo with every candidate, for the window and for a window
//! three times as wide (the head around the eye). Numbers only, never images.
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pickadee_engine::green::{Plane, green_plane};
use pickadee_engine::measures::laplacian_variance;
use pickadee_raw::CfaImage;

struct Job {
    id: String,
    path: String,
    ex: f64,
    ey: f64,
    side: usize,
}

/// Where `Plane::window` puts a `size` window centred on (cx, cy): its top-left cell and size.
fn placed(p: &Plane, cx: usize, cy: usize, size: usize) -> (usize, usize, usize, usize) {
    let w = size.min(p.width);
    let h = size.min(p.height);
    (cx.saturating_sub(w / 2).min(p.width - w), cy.saturating_sub(h / 2).min(p.height - h), w, h)
}

/// The green plane's noise variance in a window, from the difference of each cell's two greens
/// (robust: 1.4826 × MAD). The cell is their mean, so its noise variance is var(diff) / 4.
fn noise(img: &CfaImage, x0: usize, y0: usize, w: usize, h: usize) -> f64 {
    let p = img.cfa.as_bytes();
    let g: Vec<usize> = (0..4).filter(|&i| p[i] == b'G').collect();
    let norm = |i: usize, x: usize, y: usize| {
        (f64::from(img.data[y * img.width + x]) - f64::from(img.black[i])) / f64::from(img.white[i] - img.black[i])
    };
    let mut d: Vec<f64> = Vec::with_capacity(w * h);
    for cy in y0..y0 + h {
        for cx in x0..x0 + w {
            let a = norm(g[0], cx * 2 + g[0] % 2, cy * 2 + g[0] / 2);
            let b = norm(g[1], cx * 2 + g[1] % 2, cy * 2 + g[1] / 2);
            d.push(a - b);
        }
    }
    let med = median(&mut d.clone());
    let mut dev: Vec<f64> = d.iter().map(|v| (v - med).abs()).collect();
    let s = 1.4826 * median(&mut dev);
    s * s / 4.0
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Mean squared difference at distance k, across and down.
fn energy(p: &Plane, k: usize) -> f64 {
    let at = |x: usize, y: usize| f64::from(p.data[y * p.width + x]);
    let (mut s, mut n) = (0.0, 0.0);
    for y in 0..p.height {
        for x in 0..p.width {
            if x + k < p.width {
                s += (at(x + k, y) - at(x, y)).powi(2);
                n += 1.0;
            }
            if y + k < p.height {
                s += (at(x, y + k) - at(x, y)).powi(2);
                n += 1.0;
            }
        }
    }
    if n == 0.0 { 0.0 } else { s / n }
}

/// Edge widths in cells (Marziliano): from each strong local gradient peak, walk both ways while
/// the intensity keeps rising (or falling). Profiles are averaged over 3 lines across the walk,
/// which cuts noise without blurring along it. Returns (median width of the strongest quarter of
/// edges by height, number of edges).
fn edge_width(p: &Plane, n: f64) -> (Option<f64>, usize) {
    let at = |x: usize, y: usize| f64::from(p.data[y * p.width + x]);
    let t = 4.0 * (2.0 * n / 3.0).sqrt();
    let mut edges: Vec<(f64, f64)> = Vec::new();
    let mut walk = |line: &[f64]| {
        let d: Vec<f64> = line.windows(2).map(|w| w[1] - w[0]).collect();
        for i in 1..d.len().saturating_sub(1) {
            let g = d[i];
            if g.abs() <= t || g.abs() < d[i - 1].abs() || g.abs() <= d[i + 1].abs() {
                continue;
            }
            let (mut j, mut k) = (i, i);
            while j > 0 && d[j - 1] * g > 0.0 {
                j -= 1;
            }
            while k + 1 < d.len() && d[k + 1] * g > 0.0 {
                k += 1;
            }
            // An edge cut by the window's border has no known width.
            if j == 0 || k + 1 == d.len() {
                continue;
            }
            let height: f64 = d[j..=k].iter().sum::<f64>().abs();
            edges.push(((k - j + 1) as f64, height));
        }
    };
    for y in 1..p.height.saturating_sub(1) {
        let line: Vec<f64> = (0..p.width).map(|x| (at(x, y - 1) + at(x, y) + at(x, y + 1)) / 3.0).collect();
        walk(&line);
    }
    for x in 1..p.width.saturating_sub(1) {
        let line: Vec<f64> = (0..p.height).map(|y| (at(x - 1, y) + at(x, y) + at(x + 1, y)) / 3.0).collect();
        walk(&line);
    }
    if edges.len() < 4 {
        return (None, edges.len());
    }
    let mut heights: Vec<f64> = edges.iter().map(|e| e.1).collect();
    heights.sort_by(f64::total_cmp);
    let cut = heights[heights.len() * 3 / 4];
    let mut widths: Vec<f64> = edges.iter().filter(|e| e.1 >= cut).map(|e| e.0).collect();
    (Some(median(&mut widths)), edges.len())
}

fn measures(img: &CfaImage, plane: &Plane, cx: usize, cy: usize, side: usize) -> Vec<String> {
    let (x0, y0, w, h) = placed(plane, cx, cy, side);
    let win = plane.window(cx, cy, side);
    let n = noise(img, x0, y0, w, h);
    let (e1, e2, e4) = (energy(&win, 1), energy(&win, 2), energy(&win, 4));
    let (s1, s2, s4) = (e1 - 2.0 * n, e2 - 2.0 * n, e4 - 2.0 * n);
    let ratio = |a: f64, b: f64| if a > 0.0 && b > 0.0 { format!("{:.4}", 2.0 * a / b) } else { String::new() };
    let (width, edges) = edge_width(&win, n);
    vec![
        format!("{:.4}", laplacian_variance(&win)),
        format!("{n:.3e}"),
        format!("{e1:.3e}"),
        format!("{e2:.3e}"),
        format!("{e4:.3e}"),
        ratio(s1, s2),
        ratio(s2, s4),
        if s1 > 0.0 { format!("{:.3}", s1 / (2.0 * n).max(1e-12)) } else { "0".into() },
        width.map(|v| format!("{v:.2}")).unwrap_or_default(),
        edges.to_string(),
    ]
}

const COLS: &[&str] = &["lap", "noise", "e1", "e2", "e4", "sharp12", "sharp24", "snr", "width", "edges"];

fn run(job: &Job) -> anyhow::Result<Vec<String>> {
    let img = pickadee_raw::decode(&std::fs::read(&job.path)?)?.cropped();
    let plane = green_plane(&img).ok_or_else(|| anyhow::anyhow!("not a Bayer raw"))?;
    let cx = (job.ex.clamp(0.0, 1.0) * plane.width as f64) as usize;
    let cy = (job.ey.clamp(0.0, 1.0) * plane.height as f64) as usize;
    let mut row = vec![job.id.clone(), img.model.clone()];
    row.extend(measures(&img, &plane, cx, cy, job.side));
    row.extend(measures(&img, &plane, cx, cy, job.side * 3));
    Ok(row)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(3);
    let jobs: Vec<Job> = std::fs::read_to_string(&args[0])?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let c: Vec<&str> = l.trim().split(',').collect();
            Job {
                id: c[0].into(),
                path: c[1].into(),
                ex: c[2].parse().unwrap(),
                ey: c[3].parse().unwrap(),
                side: c[4].parse().unwrap(),
            }
        })
        .collect();
    let out = Arc::new(Mutex::new(std::fs::File::create(&args[1])?));
    let head: Vec<String> = ["id", "model"]
        .iter()
        .map(|s| s.to_string())
        .chain(COLS.iter().map(|c| c.to_string()))
        .chain(COLS.iter().map(|c| format!("{c}_h")))
        .collect();
    writeln!(out.lock().unwrap(), "{}", head.join(","))?;
    let next = Arc::new(AtomicUsize::new(0));
    let jobs = Arc::new(jobs);
    let start = std::time::Instant::now();
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let (jobs, next, out) = (jobs.clone(), next.clone(), out.clone());
            std::thread::spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(job) = jobs.get(i) else { break };
                    match run(job) {
                        Ok(row) => writeln!(out.lock().unwrap(), "{}", row.join(",")).unwrap(),
                        Err(e) => eprintln!("{} {}: {e}", job.id, job.path),
                    }
                    if i % 25 == 0 {
                        eprintln!("{i}/{} in {:.0} s", jobs.len(), start.elapsed().as_secs_f64());
                    }
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    eprintln!("done {} in {:.0} s", jobs.len(), start.elapsed().as_secs_f64());
    Ok(())
}
