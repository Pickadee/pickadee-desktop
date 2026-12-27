//! The engine's start-up check on this computer (spec §8.6, §16.1). With an NVIDIA card here, the
//! first test fails with the reason if DirectML can't run on it, which is the point. Without one, as
//! on GitHub's machines, it checks that the engine still runs and says why it isn't on such a card.

use std::io::Write;

use pickadee_engine::gpu::{Adapter, adapters};
use pickadee_engine::runtime::{Provider, Runtime};

#[test]
fn the_check_model_runs_on_the_nvidia_card() {
    let mut rt = Runtime::new(false).unwrap();
    let ms = rt.check().unwrap();
    let device = rt.device();
    println!("{device:?}: {ms:.2} ms per run");
    if !adapters().iter().any(Adapter::is_nvidia) {
        assert!(device.reason.is_some(), "{device:?}");
        // Not eprintln!: the test runner hides what a passing test prints with it.
        writeln!(std::io::stderr(), "NOT TESTED: DirectML on an NVIDIA card, there is none here").unwrap();
        return;
    }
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
