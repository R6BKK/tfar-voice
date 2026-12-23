//! What the player's program remembers.

use std::path::{Path, PathBuf};

use acre2_voice_client::audio::{ActivationConfig, ActivationMode, AgcConfig, NoiseConfig};
use serde::{Deserialize, Serialize};
use tfar_voice::voice::Audio;
use tfar_voice_link::files;
use tfar_voice_link::login::Identity;

/// A voice server they know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    /// host or host:port
    pub address: String,
    /// Its certificate, once they were there.
    pub fingerprint: String,
    /// What the password became (see `login::password_key`), not the password.
    pub password: String,
    pub channel: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    pub push_to_talk: bool,
    /// The microphone opens above this level, in dBFS.
    pub threshold: f32,
    pub noise: bool,
    pub speech: bool,
    pub gain: bool,
    /// Device IDs; empty: whatever Windows uses.
    pub input: String,
    pub output: String,
    /// How loud others are in the channels, 1 is normal.
    pub volume: f32,
    /// Windows' key codes, 0 for none.
    pub talk_key: u16,
    pub mute_key: u16,
    pub servers: Vec<Server>,
    pub current: Option<usize>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            push_to_talk: false,
            threshold: -45.0,
            noise: true,
            speech: true,
            gain: true,
            input: String::new(),
            output: String::new(),
            volume: 1.0,
            talk_key: 0,
            mute_key: 0,
            servers: Vec::new(),
            current: None,
        }
    }
}

impl Settings {
    #[must_use]
    pub fn audio(&self) -> Audio {
        let device = |id: &str| (!id.is_empty()).then(|| id.to_string());
        let mode = if self.push_to_talk { ActivationMode::PushToTalk } else { ActivationMode::Voice };
        Audio {
            activation: ActivationConfig {
                mode,
                open_db: self.threshold,
                close_db: self.threshold - 5.0,
                ..ActivationConfig::default()
            },
            noise: NoiseConfig { suppress: self.noise, speech_gate: self.speech },
            agc: AgcConfig { enabled: self.gain, ..AgcConfig::default() },
            input: device(&self.input),
            output: device(&self.output),
        }
    }

    /// Changes one setting from the page.
    pub fn set(&mut self, what: &str, value: &str) -> Result<(), String> {
        let truth = || value.parse::<bool>().map_err(|_| format!("{value} is neither true nor false"));
        let number = |low: f32, high: f32| {
            value.parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(low, high)).ok_or("not a number")
        };
        match what {
            "push_to_talk" => self.push_to_talk = truth()?,
            "noise" => self.noise = truth()?,
            "speech" => self.speech = truth()?,
            "gain" => self.gain = truth()?,
            "threshold" => self.threshold = number(-70.0, -10.0)?,
            "volume" => self.volume = number(0.0, 2.0)?,
            "input" => self.input = value.into(),
            "output" => self.output = value.into(),
            _ => return Err(format!("There is no setting {what}")),
        }
        Ok(())
    }

    #[must_use]
    pub fn server(&self) -> Option<&Server> {
        self.servers.get(self.current?)
    }

    pub fn server_mut(&mut self) -> Option<&mut Server> {
        self.servers.get_mut(self.current?)
    }
}

/// Where the settings and the program's key are.
#[derive(Debug, Clone)]
pub struct Folder(pub PathBuf);

impl Folder {
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn load(&self) -> Result<(Settings, Identity), String> {
        let mut settings: Settings = files::load(&self.file("settings.json"))?.unwrap_or_default();
        settings.current = settings.current.filter(|i| *i < settings.servers.len());
        if settings.name.is_empty() {
            settings.name = std::env::var("USERNAME").unwrap_or_else(|_| "Player".into());
        }
        let path = self.file("identity.key");
        let identity = match std::fs::read(&path) {
            Ok(stored) => Identity::load(&stored).ok_or_else(|| format!("{} is damaged", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => new_identity(&path)?,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok((settings, identity))
    }

    pub fn save(&self, settings: &Settings) {
        if let Err(e) = files::save(&self.file("settings.json"), settings) {
            tracing::error!(error = %e, "could not save the settings");
        }
    }
}

fn new_identity(path: &Path) -> Result<Identity, String> {
    let (identity, stored) = Identity::generate();
    files::write(path, &stored).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_the_page() {
        let mut s = Settings::default();
        s.set("push_to_talk", "true").unwrap();
        s.set("threshold", "-200").unwrap();
        s.set("input", "mic").unwrap();
        assert!(s.set("volume", "NaN").is_err() && s.set("noise", "yes").is_err() && s.set("x", "1").is_err());
        let a = s.audio();
        assert_eq!((a.activation.mode, a.activation.open_db, a.activation.close_db), (ActivationMode::PushToTalk, -70.0, -75.0));
        assert_eq!((a.input.as_deref(), a.output), (Some("mic"), None));
    }

    #[test]
    fn the_program_stays_the_same_person() {
        let folder = Folder(std::env::temp_dir().join(format!("tfar_voice_app_{}", std::process::id())));
        let (mut s, a) = folder.load().unwrap();
        s.servers.push(Server { name: "One".into(), ..Server::default() });
        s.current = Some(5);
        folder.save(&s);
        let (s, b) = folder.load().unwrap();
        assert_eq!((s.servers.len(), s.current), (1, None));
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        std::fs::remove_dir_all(folder.0).unwrap();
    }
}
