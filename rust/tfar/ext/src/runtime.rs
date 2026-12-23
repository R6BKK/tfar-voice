//! Tokio runtime, logging, environment overrides.

use std::sync::{Mutex, OnceLock};

use tokio::runtime::Runtime;

pub fn get() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("tfar-voice-net")
            .enable_all()
            .build()
            .expect("building tokio runtime")
    })
}

/// TFAR_VOICE_<suffix>
pub fn env_var(suffix: &str) -> Option<(String, String)> {
    let name = format!("TFAR_VOICE_{suffix}");
    std::env::var(&name).ok().map(|v| (name, v))
}

/// Where Arma keeps its logs (%LOCALAPPDATA%\Arma 3), or the working directory.
#[must_use]
pub fn folder() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| std::path::PathBuf::from(d).join("Arma 3"))
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// The DLL's log, next to Arma's. TFAR_VOICE_LOG sets the filter (default info).
pub fn init_logging() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let Ok(file) = std::fs::File::create(folder().join("tfar_voice_server.log")) else {
            return;
        };
        let filter = env_var("LOG")
            .and_then(|(_, f)| tracing_subscriber::EnvFilter::try_new(f).ok())
            .unwrap_or_else(|| tracing_subscriber::EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .try_init();
    });
}
