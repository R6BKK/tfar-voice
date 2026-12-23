//! A microphone that hears a tone and headphones that measure, for tests: nothing on the
//! computer is opened. Chosen like any device, by these ids.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use acre2_voice_codec::SAMPLE_RATE;
use rtrb::RingBuffer;

use super::activation::level_db;
use super::device::{DeviceCallback, DeviceEvent, Rings};

pub const TONE: &str = "test:tone";
pub const METER: &str = "test:meter";

static SILENT: AtomicBool = AtomicBool::new(false);
static HEARD: AtomicU32 = AtomicU32::new(0);

/// Turns the tone off and on.
pub fn set_silent(silent: bool) {
    SILENT.store(silent, Ordering::Relaxed);
}

/// Level of the last 100 ms in the headphones, in dBFS.
#[must_use]
pub fn heard_db() -> f32 {
    f32::from_bits(HEARD.load(Ordering::Relaxed))
}

pub(super) fn wanted(input: Option<&str>, output: Option<&str>) -> bool {
    input == Some(TONE) || output == Some(METER)
}

/// Runs both until `commands` says something.
pub(super) fn run<T>(rings: &Sender<Rings>, commands: &Receiver<T>, events: &DeviceCallback) {
    const STEP: Duration = Duration::from_millis(10);
    let samples = SAMPLE_RATE as usize / 100;
    let (mut microphone, capture) = RingBuffer::<f32>::new(SAMPLE_RATE as usize);
    let (playback, mut headphones) = RingBuffer::<f32>::new(SAMPLE_RATE as usize);
    let _ = rings.send(Rings { capture, playback, output_rate: SAMPLE_RATE, output_active: true });
    events(DeviceEvent::InputOpened { id: TONE.into(), name: "Tone".into(), sample_rate: SAMPLE_RATE });
    events(DeviceEvent::OutputOpened { id: METER.into(), name: "Meter".into(), sample_rate: SAMPLE_RATE });

    let (mut phase, mut recent) = (0.0f32, Vec::new());
    let mut next = Instant::now();
    while let Err(RecvTimeoutError::Timeout) = commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
        next += STEP;
        for _ in 0..samples {
            phase = (phase + 440.0 / SAMPLE_RATE as f32).fract();
            let s = if SILENT.load(Ordering::Relaxed) { 0.0 } else { (phase * std::f32::consts::TAU).sin() * 0.3 };
            let _ = microphone.push(s);
        }
        for _ in 0..samples * 2 {
            recent.push(headphones.pop().unwrap_or(0.0));
        }
        if recent.len() >= samples * 20 {
            HEARD.store(level_db(&recent).to_bits(), Ordering::Relaxed);
            recent.clear();
        }
    }
}
