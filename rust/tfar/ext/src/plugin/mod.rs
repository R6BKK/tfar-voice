//! Port of the TFAR TeamSpeak plugin's game logic: the command protocol the mod speaks to
//! "task_force_radio_pipe", who hears whom, and how they sound.

pub mod commands;
pub mod playback;
pub mod render;
pub mod state;
pub mod types;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

pub struct Plugin {
    pub state: Mutex<State>,
    pub sounds: Mutex<playback::Playbacks>,
    /// Our peer id on the voice server (0: not connected).
    pub my_peer: AtomicU32,
}

pub use state::{Place, State};

pub static PLUGIN: LazyLock<Plugin> = LazyLock::new(|| Plugin {
    state: Mutex::new(State::default()),
    sounds: Mutex::new(playback::Playbacks::default()),
    my_peer: AtomicU32::new(0),
});

pub fn state() -> MutexGuard<'static, State> {
    PLUGIN.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn sounds() -> MutexGuard<'static, playback::Playbacks> {
    PLUGIN.sounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[must_use]
pub fn my_peer() -> Option<acre2_voice_proto::PeerId> {
    match PLUGIN.my_peer.load(Ordering::Relaxed) {
        0 => None,
        p => Some(acre2_voice_proto::PeerId(p)),
    }
}

/// Game-level messages between players, relayed by the voice server (TeamSpeak plugin commands).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Broadcast {
    /// Who we are in game, and how loud we speak (TeamSpeak nickname + "VOLUME").
    Presence { nick: String, volume: i32 },
    /// A tangent PRESSED/RELEASED, in the plugin's own text format.
    Tangent(String),
    /// RELEASE_ALL_TANGENTS for a nickname.
    ReleaseAll(String),
}

impl Broadcast {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }
    #[must_use]
    pub fn decode(b: &[u8]) -> Option<Self> {
        postcard::from_bytes(b).ok()
    }
}

/// Metadata of our voice transmission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TxMeta {
    pub nick: String,
    pub volume: i32,
}

impl TxMeta {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_stdvec(self).unwrap_or_default()
    }
    #[must_use]
    pub fn decode(b: &[u8]) -> Option<Self> {
        postcard::from_bytes(b).ok()
    }
}

/// Something the network side has to do after a command.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Broadcast(Broadcast),
    /// Force the microphone open (a tangent is held) or give it back to voice activation / PTT.
    ForceVoice(bool),
    /// Our nickname or voice volume changed: re-announce the voice transmission metadata.
    Identity { nick: String, volume: i32 },
    /// The frequency our voice goes out on while a tangent is held.
    Radio(Option<String>),
}
