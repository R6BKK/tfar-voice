//! What the voice server remembers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tfar_voice_link::{Ban, Channel, Rules, login::secret};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    /// What players see as the server's name.
    pub name: String,
    /// The IP or host name players reach it at.
    pub address: String,
    pub port: u16,
    pub panel_port: u16,
    /// For players who were never on the Arma server. Empty: they can't come in.
    pub password: String,
    /// Shown by Arma servers.
    pub secret: String,
    pub channels: Vec<Channel>,
    pub next_channel: u32,
    pub rules: Rules,
    /// The channel everyone is taken to when a mission ends.
    pub after: Option<u32>,
    /// Steam ID -> name
    pub admins: BTreeMap<String, String>,
    pub bans: Vec<Ban>,
    /// Program ID -> who uses it
    pub people: BTreeMap<String, Known>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub uid: Option<String>,
    pub name: String,
    /// Seconds since 1970.
    pub seen: u64,
}

impl Default for Data {
    fn default() -> Self {
        let channels = ["Lobby", "Group 1", "Group 2"];
        Self {
            name: "TFAR Voice".into(),
            address: String::new(),
            port: 9987,
            panel_port: 9988,
            password: String::new(),
            secret: secret(),
            channels: (1..).zip(channels).map(|(id, name)| Channel { id, name: name.into() }).collect(),
            next_channel: 4,
            rules: Rules::default(),
            after: None,
            admins: BTreeMap::new(),
            bans: Vec::new(),
            people: BTreeMap::new(),
        }
    }
}

/// People without a Steam ID are forgotten after this long.
const FORGET_AFTER: u64 = 90 * 24 * 3600;

impl Data {
    /// Puts right what somebody may have broken by editing the file.
    pub fn repair(&mut self) {
        if self.channels.is_empty() {
            self.channels = Self::default().channels;
        }
        if self.secret.len() < 16 {
            self.secret = secret();
        }
        let highest = self.channels.iter().map(|c| c.id).max().unwrap_or(0);
        self.next_channel = self.next_channel.max(highest + 1);
        self.rules.quality = self.rules.quality.min(3);
        self.after = self.after.filter(|id| self.channel(*id).is_some());
    }

    pub fn forget_strangers(&mut self, now: u64) {
        self.people.retain(|_, k| k.uid.is_some() || k.seen + FORGET_AFTER > now);
    }

    #[must_use]
    pub fn channel(&self, id: u32) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    /// Where people without a (valid) channel go.
    #[must_use]
    pub fn first_channel(&self) -> u32 {
        self.channels.first().map_or(0, |c| c.id)
    }
}

/// The address with a port, unless it has one already.
#[must_use]
pub fn with_port(address: &str, port: u16) -> String {
    let a = address.trim();
    let has_port = match a.rfind(':') {
        Some(i) => (a.starts_with('[') && a[..i].ends_with(']')) || (!a.starts_with('[') && a.matches(':').count() == 1),
        None => false,
    };
    if has_port {
        a.to_string()
    } else if a.contains(':') && !a.starts_with('[') {
        format!("[{a}]:{port}")
    } else {
        format!("{a}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(with_port("203.0.113.5", 9987), "203.0.113.5:9987");
        assert_eq!(with_port(" voice.example.org ", 9987), "voice.example.org:9987");
        assert_eq!(with_port("voice.example.org:1234", 9987), "voice.example.org:1234");
        assert_eq!(with_port("2001:db8::1", 9987), "[2001:db8::1]:9987");
        assert_eq!(with_port("[2001:db8::1]:1", 9987), "[2001:db8::1]:1");
    }

    #[test]
    fn an_edited_file_is_repaired() {
        let mut d: Data = serde_json::from_str("{\"channels\":[],\"after\":7,\"rules\":{\"quality\":9},\"secret\":\"\"}").unwrap();
        d.repair();
        assert_eq!((d.channels.len(), d.after, d.rules.quality, d.port), (3, None, 3, 9987));
        assert!(d.secret.len() == 32 && d.next_channel == 4);
    }
}
