//! Scene search end to end on one raw, through the engine's own code: the detector's subject, the
//! image tower on the runtime's device (the GPU when there is one), the text tower on the CPU.
//!
//!     cargo run --release -p pickadee-engine --example scene_check -- <raw> "query" ["query" ...]
use std::path::PathBuf;
use std::time::Instant;

use pickadee_engine::pipeline::Models;
use pickadee_engine::runtime::Runtime;
use pickadee_engine::scene::{SceneText, dot};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let raw = PathBuf::from(args.next().expect("a raw"));
    let queries: Vec<String> = args.collect();
    let mut rt = Runtime::new(false)?;
    let mut models = Models::load(&mut rt, pickadee_engine::DETECTOR);
    println!("device {:?}; scene {:?}", rt.device().name, models.scene_error);
    let img = pickadee_raw::decode(&std::fs::read(&raw)?)?.cropped();
    let aspect = img.width as f64 / img.height as f64;
    let pic = pickadee_engine::preview::detection_image(&raw, img.width, img.height).expect("a preview");
    let look = models.look(&pic, None, aspect, 1, false);
    let bbox = look.found.as_ref().and_then(|(_, d)| pickadee_engine::subject::locate(d, None, aspect)).map(|s| s.bbox);
    println!("subject {bbox:?}");
    models.embed(&raw, bbox, aspect)?; // warm up
    let e = models.embed(&raw, bbox, aspect)?;
    println!("embedded both views in {:.0} ms", e.ms);
    let start = Instant::now();
    let mut text = SceneText::load(&pickadee_engine::models::dir().expect("models").join("scene"))?;
    println!("text tower loaded in {:.1} s", start.elapsed().as_secs_f64());
    for q in &queries {
        let start = Instant::now();
        let t = text.embed(q)?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let s = e.subject.as_ref().map_or(f32::MIN, |v| dot(v, &t));
        println!("{:.3} frame {:.3} subject {:.3}  ({ms:.0} ms)  {q}", dot(&e.frame, &t).max(s), dot(&e.frame, &t), s);
    }
    Ok(())
}
