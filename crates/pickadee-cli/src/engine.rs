//! `pickadee engine probe`: this computer's adapters, the one the engine picks, and the check model on it
//! and on the CPU. `pickadee-cli engine-worker`: the worker loop on stdin/stdout, as the app runs it.

use anyhow::Result;
use pickadee_engine::gpu::{adapters, pick};
use pickadee_engine::runtime::Runtime;

pub fn probe() -> Result<()> {
    let list = adapters();
    for a in &list {
        println!(
            "adapter {}: {} (vendor {:04x}, {} MB{})",
            a.index,
            a.name,
            a.vendor,
            a.memory_mb,
            if a.software { ", software" } else { "" }
        );
    }
    println!("picked: {}", pick(&list).map_or("none".to_string(), |a| format!("{} {}", a.index, a.name)));
    for force_cpu in [false, true] {
        let mut rt = Runtime::new(force_cpu)?;
        let ms = rt.check();
        let d = rt.device();
        println!(
            "{:?} on {}: check {:?} ms; reason {:?}",
            d.provider,
            d.name,
            ms.map(|m| (m * 100.0).round() / 100.0),
            d.reason
        );
    }
    Ok(())
}

pub fn worker() -> Result<()> {
    pickadee_engine::worker::main()
}
