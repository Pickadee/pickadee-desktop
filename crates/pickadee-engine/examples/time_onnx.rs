//! Times an ONNX model with one float input on Pickadee's runtime (DirectML when it starts):
//! `cargo run --release -p pickadee-engine --example time_onnx -- <model.onnx> <input name> <d0,d1,..>`.
//! Prints the device, the load time and the median of 20 runs after 3 warm-ups. Spikes only.

use std::time::Instant;

use pickadee_engine::runtime::Runtime;
use ort::value::Tensor;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (path, input, shape) = (&args[1], &args[2], &args[3]);
    let shape: Vec<usize> = shape.split(',').map(|d| d.parse()).collect::<Result<_, _>>()?;
    let mut rt = Runtime::new(false)?;
    let start = Instant::now();
    let mut session = rt.session(&std::fs::read(path)?)?;
    println!("device {:?}; loaded in {:.0} ms", rt.device(), start.elapsed().as_secs_f64() * 1000.0);
    let n: usize = shape.iter().product();
    let data: Vec<f32> = (0..n).map(|i| ((i % 251) as f32 / 125.0) - 1.0).collect();
    let mut ms = vec![];
    for k in 0..23 {
        let x = Tensor::from_array((shape.clone(), data.clone()))?;
        let start = Instant::now();
        let out = session.run(ort::inputs![input.as_str() => x])?;
        let _ = out[0].try_extract_tensor::<f32>()?;
        if k >= 3 {
            ms.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    ms.sort_by(f64::total_cmp);
    println!("median {:.1} ms, min {:.1}, max {:.1} over {} runs", ms[ms.len() / 2], ms[0], ms[ms.len() - 1], ms.len());
    Ok(())
}
