//! Where the programs keep their things, and saving them so that a crash or a full disk can't
//! destroy what was there.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Serialize, de::DeserializeOwned};

fn folder(variable: &str, name: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(|| PathBuf::from("."), PathBuf::from).join(name)
}

/// The player's program.
#[must_use]
pub fn player_folder() -> PathBuf {
    folder("APPDATA", "TFAR Voice")
}

/// One voice server on this computer. TFAR_VOICE_SERVER_FOLDER puts them somewhere else.
#[must_use]
pub fn server_folder(instance: &str) -> PathBuf {
    let all = std::env::var_os("TFAR_VOICE_SERVER_FOLDER");
    all.map_or_else(|| folder("LOCALAPPDATA", "TFAR Voice Server"), PathBuf::from).join(instance)
}

fn copy_of(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(ending);
    path.with_file_name(name)
}

/// Writes a file completely or not at all.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = copy_of(path, ".new");
    std::fs::write(&new, data)?;
    std::fs::rename(&new, path)
}

/// Saves as JSON and keeps the version before.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let failed = |e: io::Error| format!("{}: {e}", path.display());
    if path.exists() {
        std::fs::copy(path, copy_of(path, ".bak")).map_err(failed)?;
    }
    write(path, &text).map_err(failed)
}

/// Loads what `save` wrote, or the version before if it is damaged. None if there is nothing.
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let read = |p: &Path| -> Result<Option<T>, String> {
        match std::fs::read(p) {
            Ok(b) => serde_json::from_slice(&b).map(Some).map_err(|e| format!("{}: {e}", p.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    };
    let backup = copy_of(path, ".bak");
    match read(path) {
        Ok(None) => read(&backup),
        Err(e) => match read(&backup) {
            Ok(Some(old)) => {
                tracing::warn!(error = %e, "damaged file, using the version before");
                Ok(Some(old))
            }
            _ => Err(e),
        },
        ok => ok,
    }
}

/// How an Arma server on the same computer finds a voice server and shows that it may connect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Announcement {
    pub port: u16,
    pub fingerprint: String,
    pub secret: String,
}

fn announcements() -> PathBuf {
    folder("PROGRAMDATA", "TFAR Voice")
}

fn announcement(port: u16) -> PathBuf {
    announcements().join(format!("server-{port}.json"))
}

impl Announcement {
    pub fn publish(&self) -> Result<(), String> {
        let path = announcement(self.port);
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn withdraw(port: u16) {
        let _ = std::fs::remove_file(announcement(port));
    }

    #[must_use]
    pub fn find(port: u16) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(announcement(port)).ok()?).ok()
    }

    /// Every voice server on this computer.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let files = std::fs::read_dir(announcements()).into_iter().flatten().flatten();
        let mut all: Vec<Self> = files
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|f| serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok())
            .collect();
        all.sort_by_key(|a| a.port);
        all
    }

    /// For an Arma server on another computer: everything it needs in one line.
    #[must_use]
    pub fn to_line(&self, host: &str) -> String {
        format!("{host}:{}#{}#{}", self.port, self.fingerprint, self.secret)
    }

    /// (host, rest)
    #[must_use]
    pub fn from_line(line: &str) -> Option<(String, Self)> {
        let mut parts = line.trim().split('#');
        let (host, port) = parts.next()?.rsplit_once(':')?;
        let (fingerprint, secret) = (parts.next()?.to_string(), parts.next()?.to_string());
        (!host.is_empty() && fingerprint.len() == 64 && !secret.is_empty())
            .then(|| Some((host.to_string(), Self { port: port.parse().ok()?, fingerprint, secret })))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_not_the_end() {
        let dir = std::env::temp_dir().join(format!("tfar_voice_link_{}", std::process::id()));
        let file = dir.join("sub/data.json");
        assert_eq!(load::<Vec<u32>>(&file), Ok(None));
        save(&file, &vec![1]).unwrap();
        assert_eq!(load(&file), Ok(Some(vec![1])));
        save(&file, &vec![1, 2]).unwrap();
        std::fs::write(&file, "[1, 2, 3").unwrap();
        assert_eq!(load(&file), Ok(Some(vec![1])), "the version before");
        std::fs::write(copy_of(&file, ".bak"), "?").unwrap();
        assert!(load::<Vec<u32>>(&file).is_err(), "said, not silently replaced by nothing");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_line_for_another_computer() {
        let a = Announcement { port: 9987, fingerprint: "ab".repeat(32), secret: "s3cret".into() };
        let line = a.to_line("voice.example.org");
        assert_eq!(Announcement::from_line(&format!(" {line}\r\n")), Some(("voice.example.org".into(), a)));
        for wrong in ["", "voice.example.org", "h:x#a#b", &line.replace("9987", "99999"), ":1#a#b"] {
            assert_eq!(Announcement::from_line(wrong), None, "{wrong}");
        }
    }
}
