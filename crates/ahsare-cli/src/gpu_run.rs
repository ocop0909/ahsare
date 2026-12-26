//! Explicit GPU choice for a single interpreted program.
use crate::commands::{CliError, Result, RunOptions};
use crate::run_auto::{self, Engine};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub fn run(file: &str, opts: RunOptions) -> Result<()> {
    let device = ahsare_gpu::DenseSession::new()
        .map_err(|e| CliError::InvalidArgs(format!("E_GPU_INIT {e}")))?;
    eprintln!("ahsare: matmul=gpu dtype=f32 adapter={}", device.adapter);
    let device = Mutex::new(device);
    let calls = Arc::new(AtomicU64::new(0));
    let trace = std::env::var_os("AHSARE_GPU_TRACE").is_some();
    let dispatched = Arc::clone(&calls);
    if !ahsare_lang::install_f32_matmul(move |a, b, shape| {
        let mut gpu = device.lock().map_err(|_| "E_GPU_LOCK".to_string())?;
        let values = gpu.multiply(a, b, shape).map_err(|e| e.to_string())?;
        if trace {
            eprintln!("ahsare: gpu_shape={shape:?}");
        }
        dispatched.fetch_add(1, Ordering::Relaxed);
        Ok(values)
    }) {
        return Err(CliError::InvalidArgs("GPU backend already set".into()));
    }
    let result = run_auto::cmd_run(file, opts, Engine::Interpreter);
    eprintln!("ahsare: gpu_products={}", calls.load(Ordering::Relaxed));
    result
}
