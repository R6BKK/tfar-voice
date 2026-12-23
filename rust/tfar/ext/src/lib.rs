//! TFAR's voice, twice:
//!
//! - as `tfar_voice_x64.dll` on the Arma server, which connects it to the voice server program
//!   (`game`);
//! - as a library for the player's program: the port of TFAR's TeamSpeak plugin and the voice
//!   connection (feature `client`).

pub mod args;
pub mod callback;
#[cfg(feature = "client")]
mod devices;
#[cfg(feature = "client")]
pub mod dsp;
pub mod game;
#[cfg(feature = "client")]
pub mod plugin;
#[cfg(feature = "client")]
pub mod routing;
pub mod runtime;
#[cfg(feature = "client")]
pub mod voice;

use std::ffi::{CStr, c_char, c_int};
use std::panic::AssertUnwindSafe;

use args::Args;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn write_out(output: *mut c_char, size: c_int, s: &str) {
    if output.is_null() || size <= 0 {
        return;
    }
    let max = (size as usize).saturating_sub(1);
    let mut n = s.len().min(max);
    while n > 0 && !s.is_char_boundary(n) {
        n -= 1;
    }
    // SAFETY: Arma gives a buffer of size bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr(), output.cast::<u8>(), n);
        *output.add(n) = 0;
    }
}

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: Arma passes NUL-terminated strings.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// What TFAR says to its TeamSpeak plugin (task_force_radio_pipe protocol).
#[cfg(feature = "client")]
#[must_use]
pub fn pipe_call(input: &str) -> String {
    let (answer, actions) = plugin::commands::call(input);
    voice::start_ticker();
    voice::apply(actions);
    answer
}

/// A command from the Arma server's scripts. Ok -> (answer, 0), Err -> (message, 1).
pub fn command(function: &str, a: &Args) -> Result<String, String> {
    match function {
        "version" => Ok(VERSION.into()),
        "init" => {
            runtime::init_logging();
            tracing::info!(version = VERSION, "TFAR voice extension initialised");
            Ok(VERSION.into())
        }
        f if f.starts_with("link:") => game::command(f, a),
        c => Err(format!("unknown command {c}")),
    }
}

/// # Safety
/// Called by Arma with a valid output buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RVExtensionVersion(output: *mut c_char, output_size: c_int) {
    write_out(output, output_size, VERSION);
}

/// # Safety
/// Called by Arma with a valid output buffer and input string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RVExtension(output: *mut c_char, output_size: c_int, _function: *const c_char) {
    write_out(output, output_size, VERSION);
}

/// # Safety
/// Called by Arma with a valid output buffer, function name and argc argument strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RVExtensionArgs(
    output: *mut c_char,
    output_size: c_int,
    function: *const c_char,
    argv: *const *const c_char,
    argc: c_int,
) -> c_int {
    let function = cstr(function);
    let mut list = Vec::new();
    if !argv.is_null() {
        for i in 0..argc.max(0) as usize {
            // SAFETY: Arma passes argc pointers.
            list.push(cstr(unsafe { *argv.add(i) }));
        }
    }
    let a = Args(list);
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| command(&function, &a)))
        .unwrap_or_else(|_| Err("panic".into()));
    match result {
        Ok(s) => {
            write_out(output, output_size, &s);
            0
        }
        Err(e) => {
            tracing::warn!(%function, error = %e, "command failed");
            write_out(output, output_size, &e);
            1
        }
    }
}

/// # Safety
/// Called by Arma with its callback function.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RVExtensionRegisterCallback(cb: callback::CallbackFn) {
    callback::register(cb);
}
