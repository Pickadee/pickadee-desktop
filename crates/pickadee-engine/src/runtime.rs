//! ONNX Runtime for the engine (spec §11.2): DirectML on the adapter `gpu::pick` chooses, the CPU
//! otherwise. DirectML sessions run one `run` at a time with memory patterns and parallel
//! execution off. If DirectML fails to load a model, or the check model gives wrong numbers, the
//! runtime moves to the CPU for good and says why (the chip shows "Engine on CPU").

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use anyhow::{Result, bail};
use ort::environment::Environment;
use ort::ep;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};

use crate::gpu::{Adapter, adapters, pick};

/// The check model (tools/fixtures/make_box3.py): a 3×3 box blur on a 1×1×64×64 image.
const BOX3: &[u8] = include_bytes!("../tests/fixtures/box3.onnx");
const SIDE: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    DirectMl,
    Cpu,
}

/// Where the engine runs, for the chip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub provider: Provider,
    /// The adapter's name, or "CPU".
    pub name: String,
    pub nvidia: bool,
    /// Why the engine is not on the NVIDIA card, when it isn't.
    pub reason: Option<String>,
}

impl Device {
    pub fn cpu(reason: impl Into<String>) -> Self {
        Device { provider: Provider::Cpu, name: "CPU".into(), nvidia: false, reason: Some(reason.into()) }
    }
}

/// ONNX Runtime allows one environment per process, ever: `ort` refuses a second `build`, even
/// after the first environment is dropped. Every runtime in the process shares this one.
fn environment() -> Result<Environment> {
    static ENV: Mutex<Option<Environment>> = Mutex::new(None);
    let mut slot = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(env) = &*slot {
        return Ok(env.clone());
    }
    let env = ort::init().with_name("pickadee").build()?;
    *slot = Some(env.clone());
    Ok(env)
}

pub struct Runtime {
    env: Environment,
    /// None: the CPU.
    adapter: Option<Adapter>,
    reason: Option<String>,
    /// A model was loaded on the adapter: it stays there when a later one moves the runtime to the CPU.
    on_gpu: bool,
}

impl Runtime {
    /// Starts ONNX Runtime on the chosen adapter; `force_cpu` (PICKADEE_ENGINE_CPU) skips the GPU.
    pub fn new(force_cpu: bool) -> Result<Self> {
        let env = environment()?;
        let (adapter, reason) = if force_cpu {
            (None, Some("PICKADEE_ENGINE_CPU is set".to_string()))
        } else {
            match pick(&adapters()) {
                Some(a) => (Some(a.clone()), None),
                None => (None, Some("no hardware graphics adapter found".to_string())),
            }
        };
        Ok(Runtime { env, adapter, reason, on_gpu: false })
    }

    pub fn device(&self) -> Device {
        match &self.adapter {
            Some(a) => Device {
                provider: Provider::DirectMl,
                name: a.name.clone(),
                nvidia: a.is_nvidia(),
                reason: (!a.is_nvidia()).then(|| "no NVIDIA card found".to_string()),
            },
            None => Device::cpu(self.reason.clone().unwrap_or_default()),
        }
    }

    /// Whether a model this runtime loaded runs on the graphics card.
    pub fn on_gpu(&self) -> bool {
        self.on_gpu
    }

    /// Loads a model on this runtime's device. If DirectML fails, the runtime moves to the CPU.
    pub fn session(&mut self, model: &[u8]) -> Result<Session> {
        if let Some(index) = self.adapter.as_ref().map(|a| a.index) {
            match self.gpu_session(index, model) {
                Ok(s) => {
                    self.on_gpu = true;
                    return Ok(s);
                }
                Err(e) => {
                    self.reason = Some(format!("DirectML could not load a model: {e}"));
                    self.adapter = None;
                }
            }
        }
        Ok(self.cpu_session(model)?)
    }

    fn cpu_session(&self, model: &[u8]) -> ort::Result<Session> {
        Session::builder(&self.env)?.with_optimization_level(GraphOptimizationLevel::Level3)?.commit_from_memory(model)
    }

    fn gpu_session(&self, index: u32, model: &[u8]) -> ort::Result<Session> {
        Session::builder(&self.env)?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_memory_pattern(false)?
            .with_parallel_execution(false)?
            .with_execution_providers([ep::DirectML::default()
                .with_device_id(index as i32)
                .build()
                .error_on_failure()])?
            .commit_from_memory(model)
    }

    /// Runs the check model ten times and compares it with the same blur on the CPU. On the GPU, a
    /// failure moves the runtime to the CPU and checks again. Returns the median ms per run.
    pub fn check(&mut self) -> Result<f64> {
        let input = check_image();
        let expected = box3_zero_padded(&input);
        loop {
            let on_gpu = self.adapter.is_some();
            match self.run_check(&input, &expected) {
                Ok(ms) => return Ok(ms),
                Err(e) if on_gpu => {
                    self.reason = Some(format!("DirectML failed the check: {e:#}"));
                    (self.adapter, self.on_gpu) = (None, false);
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn run_check(&mut self, input: &[f32], expected: &[f32]) -> Result<f64> {
        let mut session = self.session(BOX3)?;
        let (mut times, mut out) = (Vec::new(), Vec::new());
        for _ in 0..10 {
            let start = Instant::now();
            let x = Tensor::from_array(([1usize, 1, SIDE, SIDE], input.to_vec()))?;
            let outputs = session.run(ort::inputs!["x" => x])?;
            let (_, y) = outputs["y"].try_extract_tensor::<f32>()?;
            out = y.to_vec();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let worst = out.iter().zip(expected).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        if out.len() != expected.len() || worst > 1e-4 {
            bail!("the check model gave wrong numbers (off by {worst})");
        }
        times.sort_by(f64::total_cmp);
        Ok(times[times.len() / 2])
    }
}

/// A 64×64 pattern with detail everywhere.
fn check_image() -> Vec<f32> {
    (0..SIDE * SIDE).map(|i| ((i % SIDE * 7 + i / SIDE * 13) % 17) as f32 / 16.0).collect()
}

/// The check model's answer: 3×3 mean with zeros outside the image.
fn box3_zero_padded(input: &[f32]) -> Vec<f32> {
    let at = |x: isize, y: isize| {
        if (0..SIDE as isize).contains(&x) && (0..SIDE as isize).contains(&y) {
            input[y as usize * SIDE + x as usize]
        } else {
            0.0
        }
    };
    (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = ((i % SIDE) as isize, (i / SIDE) as isize);
            let mut s = 0.0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    s += at(x + dx, y + dy);
                }
            }
            s / 9.0
        })
        .collect()
}
