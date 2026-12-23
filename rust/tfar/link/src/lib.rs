//! What the player's program, the server program and Arma servers say to each other, and what the
//! two programs have in common.

#[cfg(windows)]
pub mod desktop;
pub mod files;
pub mod icon;
pub mod login;
pub mod web;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Longest name of a person, channel or server, in characters.
pub const MAX_NAME: usize = 40;

#[must_use]
pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_stdvec(msg).unwrap_or_default()
}

#[must_use]
pub fn decode<T: DeserializeOwned>(data: &[u8]) -> Option<T> {
    postcard::from_bytes(data).ok()
}

#[must_use]
pub fn is_uid(s: &str) -> bool {
    s.len() == 17 && s.bytes().all(|b| b.is_ascii_digit())
}

/// A name without line breaks and the like, cut to a sensible length.
#[must_use]
pub fn clean_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.trim().chars().take(MAX_NAME).collect::<String>().trim_end().to_string()
}

/// The voice server's name for a channel. The mark at the end keeps 1 and 10 apart.
#[must_use]
pub fn channel_key(id: u32) -> String {
    format!("{CHANNEL_PREFIX}{id};")
}
pub const CHANNEL_PREFIX: &str = "l:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: u32,
    pub name: String,
}

/// Someone who is connected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: u32,
    /// Steam ID or the program's own ID: what admins mean when they mute, kick or ban.
    pub who: String,
    pub name: String,
    /// Steam ID, once their program was linked to it by joining an Arma server.
    pub uid: Option<String>,
    pub channel: u32,
    /// In a briefing or mission, so not listening to the channel.
    pub playing: bool,
    /// By an admin.
    pub muted: bool,
    /// By themselves.
    pub mic_off: bool,
    pub admin: bool,
}

/// Whom players hear before the mission starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Briefing {
    #[default]
    Side,
    Squad,
    Channel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Everyone stays in their channel, even during a mission.
    pub channels_only: bool,
    pub briefing: Briefing,
    /// 0 to 3, see `VoiceQuality`.
    pub quality: u8,
}

impl Default for Rules {
    fn default() -> Self {
        Self { channels_only: false, briefing: Briefing::Side, quality: 2 }
    }
}

/// What the server knows about the program it talks to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct You {
    pub id: u32,
    pub uid: Option<String>,
    pub admin: bool,
    /// The Arma server they play on.
    pub game: Option<u64>,
}

/// From a player's program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToServer {
    Name(String),
    Channel(u32),
    MicOff(bool),
    /// In a briefing or mission, or not any more; `ended` if the mission is over.
    Playing { on: bool, ended: bool },
    /// A pass from the Arma server they are on, for the same Steam ID.
    Pass(String),
    /// Name and voice volume in the mission.
    Presence { nick: String, volume: i32 },
    /// For the others on the same Arma server.
    Game(Vec<u8>),
    /// A click on an admin's page.
    Admin { action: String, a: String, b: String },
}

/// To a player's program.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToPlayer {
    Welcome { server: String, you: You, rules: Rules, channels: Vec<Channel>, people: Vec<Person> },
    You(You),
    Server(String),
    Rules(Rules),
    Channels(Vec<Channel>),
    /// New or changed.
    Person(Person),
    Gone(u32),
    Presence { id: u32, uid: String, nick: String, volume: i32 },
    Game { id: u32, data: Vec<u8> },
    /// The answer to a click on an admin's page.
    Answer { ok: bool, text: String },
    /// For admins.
    Bans(Vec<Ban>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ban {
    /// Steam ID, or the program's own ID for someone who was never on an Arma server.
    pub who: String,
    pub name: String,
    pub reason: String,
    pub by: String,
    /// Admins can't lift what the super admin did.
    pub by_super: bool,
    /// Seconds since 1970.
    pub at: u64,
}

/// A player as their Arma server sees them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePlayer {
    pub uid: String,
    pub name: String,
    pub side: String,
    pub group: String,
    /// alive, dead or lobby
    pub state: String,
}

/// From an Arma server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromGame {
    /// `id` stays the same as long as that Arma server runs. `address` is what its admin set in
    /// Arma, for a voice server that has none yet.
    Hello { id: u64, name: String, address: String },
    State { mission: String, briefing: bool, dead_hear: bool, players: Vec<GamePlayer> },
    /// The player is on the server and needs a pass.
    Pass { uid: String },
}

/// To an Arma server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToGame {
    /// `address` is where players reach the voice server.
    Pass { uid: String, pass: String, address: String, fingerprint: String },
    Refused { uid: String, reason: String },
    DeadHear(bool),
}

/// Why a login was refused, as `code|text`. The program reacts to the code.
pub mod refusal {
    pub const NEEDS_PASSWORD: &str = "needs-password";
    pub const WRONG_PASSWORD: &str = "wrong-password";
    pub const BANNED: &str = "banned";
    pub const KICKED: &str = "kicked";
    pub const OTHER: &str = "refused";

    #[must_use]
    pub fn new(code: &str, text: &str) -> String {
        format!("{code}|{text}")
    }

    /// (code, text)
    #[must_use]
    pub fn split(reason: &str) -> (&str, &str) {
        reason.split_once('|').unwrap_or((OTHER, reason))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  Anna\r\n\tB \u{7}"), "Anna   B");
        assert_eq!(clean_name(&"é".repeat(100)).chars().count(), MAX_NAME);
        assert_eq!(clean_name("\n"), "");
    }

    #[test]
    fn channels_with_similar_numbers_are_different() {
        assert!(!channel_key(10).starts_with(&channel_key(1)));
    }

    #[test]
    fn a_reason_without_a_code_still_works() {
        assert_eq!(refusal::split(&refusal::new(refusal::BANNED, "No | thanks")), ("banned", "No | thanks"));
        assert_eq!(refusal::split("server is full"), ("refused", "server is full"));
    }
}
