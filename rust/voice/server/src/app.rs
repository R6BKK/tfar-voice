//! The application on top of the voice server. It decides who may log in without a token and
//! what the opaque messages of clients and game servers mean.

use std::net::SocketAddr;

use acre2_voice_proto::{ChannelRule, ExternalId, PeerId};

/// Called on the server's core task, one call at a time: don't block.
pub trait App: Send + Sync + 'static {
    /// A client wants in without a token. `binding` is a secret only this connection's two ends
    /// know. Returns who it is; `joined` follows.
    fn login(&self, peer: PeerId, data: &[u8], binding: &[u8; 32], from: SocketAddr) -> Result<ExternalId, String>;
    /// The client is in. What this sends arrives right after the welcome.
    fn joined(&self, peer: PeerId) -> Vec<Effect>;
    fn left(&self, peer: PeerId) -> Vec<Effect>;
    fn message(&self, peer: PeerId, data: &[u8]) -> Vec<Effect>;
    /// Game servers, by connection.
    fn game_joined(&self, game: u64) -> Vec<Effect>;
    fn game_left(&self, game: u64) -> Vec<Effect>;
    fn game_message(&self, game: u64, data: &[u8]) -> Vec<Effect>;
}

/// What the application wants the voice server to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Send { to: Vec<PeerId>, data: Vec<u8> },
    SendGame { game: u64, data: Vec<u8> },
    /// Closes a client's connection. The client is told the reason.
    Kick { peer: PeerId, reason: String },
    Rules { external_id: Option<ExternalId>, rules: Vec<ChannelRule> },
}
