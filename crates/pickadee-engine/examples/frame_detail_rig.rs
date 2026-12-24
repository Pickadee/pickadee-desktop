//! Second look: is anything in the frame, or on the subject, in focus at all?
//! The green plane is cut into 32×32-cell tiles; each tile's detail stands above its own noise by
//! (mean squared neighbour difference − 2·noise) / (2·noise), the noise coming from the
//! difference of the tile's two greens (robust MAD). A blurred bird or an empty sky has no tile
//! clear of the noise; a sharp one has some, whatever the ISO.
//!
//!     cargo run --release -p pickadee-engine --example frame_detail_rig -- <in.csv> <out.csv> [threads]
//!
//! `in.csv`: id,path,x0,y0,x1,y1 (subject box as fractions of the cropped image; empty: none).
//! Numbers only, never images.
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pickadee_raw::CfaImage;

const TILE: usize = 32;

struct Job {
    id: String,
    path: String,
    bbox: Option<[f64; 4]>,
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Per tile: (tile x, tile y, detail over noise, noise variance, mean level).
fn tiles(img: &CfaImage) -> (usize, usize, Vec<(usize, usize, f64, f64, f64)>) {
    let p = img.cfa.as_bytes();
    let g: Vec<usize> = (0..4).filter(|&i| p[i] == b'G').collect();
    let (w, h) = (img.width / 2, img.height / 2);
    let level = |i: usize, cx: usize, cy: usize| {
        (f64::from(img.data[(cy * 2 + i / 2) * img.width + cx * 2 + i % 2]) - f64::from(img.black[i]))
            / f64::from(img.white[i] - img.black[i])
    };
    let (tw, th) = (w / TILE, h / TILE);
    let mut out = Vec::with_capacity(tw * th);
    let mut cell = vec![0f64; TILE * TILE];
    let mut diff = vec![0f64; TILE * TILE];
    for ty in 0..th {
        for tx in 0..tw {
            for y in 0..TILE {
                for x in 0..TILE {
                    let (cx, cy) = (tx * TILE + x, ty * TILE + y);
                    let (a, b) = (level(g[0], cx, cy), level(g[1], cx, cy));
                    cell[y * TILE + x] = (a + b) / 2.0;
                    diff[y * TILE + x] = a - b;
                }
            }
            let mean = cell.iter().sum::<f64>() / cell.len() as f64;
            let med = median(&mut diff.clone());
            let mut dev: Vec<f64> = diff.iter().map(|d| (d - med).abs()).collect();
            let s = 1.4826 * median(&mut dev);
            let noise = s * s / 4.0;
            let (mut e, mut n) = (0.0, 0.0);
            for y in 0..TILE {
                for x in 0..TILE {
                    let v = cell[y * TILE + x];
                    if x + 1 < TILE {
                        e += (cell[y * TILE + x + 1] - v).powi(2);
                        n += 1.0;
                    }
                    if y + 1 < TILE {
                        e += (cell[(y + 1) * TILE + x] - v).powi(2);
                        n += 1.0;
                    }
                }
            }
            let detail = if noise > 0.0 { (e / n - 2.0 * noise) / (2.0 * noise) } else { f64::NAN };
            out.push((tx, ty, detail, noise, mean));
        }
    }
    (tw, th, out)
}

fn pct(v: &mut Vec<f64>, q: f64) -> String {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return String::new();
    }
    v.sort_by(f64::total_cmp);
    format!("{:.3}", v[((q * v.len() as f64) as usize).min(v.len() - 1)])
}

fn run(job: &Job) -> anyhow::Result<Vec<String>> {
    let img = pickadee_raw::decode(&std::fs::read(&job.path)?)?.cropped();
    let (tw, th, t) = tiles(&img);
    let mut all: Vec<f64> = t.iter().map(|x| x.2).collect();
    // Tiles inside the subject box (their centre in it), and outside it grown by 10% a side.
    let (mut inside, mut outside) = (Vec::new(), Vec::new());
    if let Some([x0, y0, x1, y1]) = job.bbox {
        let (gx, gy) = ((x1 - x0) * 0.1, (y1 - y0) * 0.1);
        for &(tx, ty, d, _, _) in &t {
            let (cx, cy) = ((tx as f64 + 0.5) / tw as f64, (ty as f64 + 0.5) / th as f64);
            if cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1 {
                inside.push(d);
            } else if !(cx >= x0 - gx && cx <= x1 + gx && cy >= y0 - gy && cy <= y1 + gy) {
                outside.push(d);
            }
        }
    }
    let n_in = inside.len();
    let mut noise: Vec<f64> = t.iter().map(|x| x.3).collect();
    // The engine's own measure, to check it against this rig's `frame_max`.
    let engine = pickadee_engine::green::detail_peak(&img).map_or(String::new(), |v| format!("{v:.3}"));
    Ok(vec![
        engine,
        job.id.clone(),
        img.model.clone(),
        pct(&mut all.clone(), 1.0 - 1e-9),
        pct(&mut all.clone(), 0.99),
        pct(&mut all, 0.9),
        pct(&mut inside.clone(), 1.0 - 1e-9),
        pct(&mut inside, 0.9),
        n_in.to_string(),
        pct(&mut outside.clone(), 1.0 - 1e-9),
        pct(&mut outside, 0.9),
        format!("{:.3e}", {
            noise.retain(|x| x.is_finite());
            median(&mut noise)
        }),
    ])
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(3);
    let jobs: Vec<Job> = std::fs::read_to_string(&args[0])?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let c: Vec<&str> = l.trim().split(',').collect();
            let b: Vec<f64> = c[2..6].iter().filter_map(|v| v.parse().ok()).collect();
            Job { id: c[0].into(), path: c[1].into(), bbox: (b.len() == 4).then(|| [b[0], b[1], b[2], b[3]]) }
        })
        .collect();
    let out = Arc::new(Mutex::new(std::fs::File::create(&args[1])?));
    writeln!(
        out.lock().unwrap(),
        "engine_peak,id,model,frame_max,frame_p99,frame_p90,subj_max,subj_p90,subj_tiles,bg_max,bg_p90,noise_med"
    )?;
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
                    if i % 50 == 0 {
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
