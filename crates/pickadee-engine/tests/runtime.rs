//! The engine's start-up check on this computer (spec §8.6, §16.1). The first test needs the GTX
//! 1050 Ti: if DirectML can't run here, it fails with the reason, which is the point.

use pickadee_engine::runtime::{Provider, Runtime};

#[test]
fn the_check_model_runs_on_the_nvidia_card() {
    let mut rt = Runtime::new(false).unwrap();
    let ms = rt.check().unwrap();
    let device = rt.device();
    println!("{device:?}: {ms:.2} ms per run");
    assert_eq!(device.provider, Provider::DirectMl, "{:?}", device.reason);
    assert!(device.nvidia, "running on {}", device.name);
}

#[test]
fn the_cpu_gives_the_same_numbers() {
    let mut rt = Runtime::new(true).unwrap();
    let ms = rt.check().unwrap();
    println!("CPU: {ms:.2} ms per run");
    assert_eq!(rt.device().provider, Provider::Cpu);
    assert_eq!(rt.device().name, "CPU");
}
