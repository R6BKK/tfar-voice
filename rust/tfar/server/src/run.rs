//! Keeps the voice server running, saves, and serves the super admin's page.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use acre2_voice_server::app::{App, Effect};
use acre2_voice_server::{Config, Identity, Server};
use tfar_voice_link::files::{self, Announcement};
use tfar_voice_link::web::{self, Site};

use crate::address;
use crate::data::Data;
use crate::hall::Hall;

const SAVE_EVERY: Duration = Duration::from_secs(2);
const TICK_EVERY: Duration = Duration::from_secs(5);
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// Some connections get a new public address every day.
const ADDRESS_EVERY: Duration = Duration::from_secs(30 * 60);
const ADDRESS_RETRY: Duration = Duration::from_secs(60);

struct Running {
    server: Server,
    announcement: Announcement,
}

/// The one that runs if nobody says otherwise.
pub const MAIN: &str = "main";

/// What the page can do that the voice server itself can't.
pub trait Computer: Send + Sync + 'static {
    fn starts_with_windows(&self) -> bool;
    fn start_with_windows(&self, on: bool) -> Result<(), String>;
    /// Starts another voice server on this computer.
    fn another(&self) -> Result<(), String>;
}

pub struct Program {
    hall: Arc<Hall>,
    identity: Identity,
    folder: PathBuf,
    bind: IpAddr,
    running: Mutex<Option<Running>>,
    computer: OnceLock<Box<dyn Computer>>,
}

/// A port no voice server uses, for one more on this computer.
fn free_port(bind: IpAddr) -> u16 {
    let taken: Vec<u16> = Announcement::all().iter().map(|a| a.port).collect();
    let first = Data::default().port;
    // 9988 and up are TCP and don't matter here, but would confuse people.
    let mut ports = (first + 13..=first + 200).filter(|p| !taken.contains(p));
    ports.find(|p| std::net::UdpSocket::bind((bind, *p)).is_ok()).unwrap_or(first)
}

impl Program {
    /// Loads what is in the folder. Starts nothing yet.
    pub fn load(folder: PathBuf, bind: IpAddr) -> Result<Arc<Self>, String> {
        let identity = Identity::load_or_generate(&folder.join("identity")).map_err(|e| format!("{e:#}"))?;
        let data = files::load::<Data>(&folder.join("server.json"))?;
        let data = data.unwrap_or_else(|| {
            let main = folder.file_name().is_none_or(|n| n == MAIN);
            let new = Data::default();
            Data { port: if main { new.port } else { free_port(bind) }, ..new }
        });
        let hall = Arc::new(Hall::new(data, identity.fingerprint()));
        Ok(Arc::new(Self { hall, identity, folder, bind, running: Mutex::new(None), computer: OnceLock::new() }))
    }

    pub fn set_computer(&self, computer: Box<dyn Computer>) {
        let _ = self.computer.set(computer);
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running().is_some()
    }

    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn hall(&self) -> &Hall {
        &self.hall
    }

    fn apply(&self, effects: Vec<Effect>) {
        if let Some(r) = &*self.running() {
            r.server.handle().apply(effects);
        }
    }

    fn start(&self) -> Result<(), String> {
        let data = self.hall.data();
        let mut config = Config::new(data.secret.clone());
        config.bind = SocketAddr::new(self.bind, data.port);
        let app: Arc<dyn App> = self.hall.clone();
        let server = Server::start_with(config, &self.identity, app).map_err(|e| {
            let taken = e.chain().any(|c| {
                c.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::AddrInUse)
            });
            if taken { format!("UDP port {} is used by another program", data.port) } else { format!("{e:#}") }
        })?;
        server.handle().apply(self.hall.first_effects());
        let announcement =
            Announcement { port: data.port, fingerprint: self.identity.fingerprint_hex(), secret: data.secret };
        if let Err(e) = announcement.publish() {
            tracing::warn!(error = %e, "Arma servers on this computer won't find this voice server");
        }
        self.hall.started();
        *self.running() = Some(Running { server, announcement });
        Ok(())
    }

    async fn stop(&self, why: &str) {
        let old = self.running().take();
        if let Some(r) = old {
            Announcement::withdraw(r.announcement.port);
            r.server.shutdown().await;
        }
        self.hall.stopped(why.into());
    }

    fn save(&self) {
        if let Some(data) = self.hall.unsaved()
            && let Err(e) = files::save(&self.folder.join("server.json"), &data)
        {
            tracing::error!(error = %e, "could not save");
            self.hall.save_later();
        }
    }

    /// Keeps finding out where players reach us. Asks outside only if nobody typed it in.
    async fn find_address(self: Arc<Self>, servers: &'static [&'static str]) {
        let IpAddr::V4(bind) = self.bind else { return };
        if bind.is_loopback() {
            return;
        }
        loop {
            let ask = self.hall.wants_address();
            let found = address::find(bind, if ask { servers } else { &[] }).await;
            let wait = if ask && found.public.is_none() { ADDRESS_RETRY } else { ADDRESS_EVERY };
            self.hall.found(found);
            let since = Instant::now();
            // At once if somebody empties the field.
            while since.elapsed() < wait && (ask || !self.hall.wants_address()) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }

    /// Runs until `stop` is told to.
    pub async fn run(self: Arc<Self>, mut stop: tokio::sync::watch::Receiver<bool>) {
        let address = tokio::spawn(self.clone().find_address(&address::ASK));
        let mut retry = Instant::now();
        let (mut saved, mut ticked) = (Instant::now(), Instant::now());
        while !*stop.borrow() {
            let alive = self.running().as_ref().is_some_and(|r| r.server.is_running());
            if self.hall.take_restart() {
                self.stop("restarting").await;
                retry = Instant::now();
            } else if !alive && Instant::now() >= retry {
                if self.running().is_some() {
                    self.stop("it stopped by itself").await;
                }
                if let Err(e) = self.start() {
                    tracing::error!(error = %e, "could not start the voice server");
                    self.hall.stopped(e);
                    retry = Instant::now() + RETRY_AFTER;
                }
            }
            if ticked.elapsed() > TICK_EVERY {
                ticked = Instant::now();
                self.apply(self.hall.tick());
            }
            if saved.elapsed() > SAVE_EVERY {
                saved = Instant::now();
                self.save();
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), stop.changed()).await;
        }
        address.abort();
        self.stop("").await;
        self.save();
    }

    #[must_use]
    pub fn panel(self: &Arc<Self>) -> Panel {
        Panel(self.clone())
    }

    /// Serves the super admin's page and returns its port, the same as last time if possible.
    pub fn open_panel(self: &Arc<Self>, runtime: &tokio::runtime::Handle) -> Result<u16, String> {
        let wanted = self.hall.data().panel_port;
        // 9989 is the players' program, which may run on the same computer.
        let mut ports = vec![wanted, 9988];
        ports.extend(9990..=9999);
        ports.push(0);
        let port = web::serve(runtime, &ports, Arc::new(self.panel())).map_err(|e| e.to_string())?;
        self.hall.set_panel_port(port);
        Ok(port)
    }
}

pub struct Panel(Arc<Program>);

impl Site for Panel {
    fn page(&self) -> &'static str {
        include_str!("panel.html")
    }

    fn colour(&self) -> [u8; 3] {
        [28, 95, 140]
    }

    fn get(&self, what: &str) -> Option<String> {
        if what != "state" {
            return None;
        }
        let announcement = self.0.running().as_ref().map(|r| r.announcement.clone());
        let mut state = self.0.hall.json(announcement.is_some());
        state["version"] = env!("CARGO_PKG_VERSION").into();
        state["link"] = announcement.map_or_else(String::new, |a| a.to_line(&self.0.hall.host())).into();
        state["autostart"] = self.0.computer.get().is_some_and(|c| c.starts_with_windows()).into();
        Some(state.to_string())
    }

    fn run(&self, words: &[String]) -> Result<String, String> {
        let word = |i: usize| words.get(i).map_or("", String::as_str);
        match (word(0), self.0.computer.get()) {
            ("autostart", Some(c)) => return c.start_with_windows(word(1) == "true").map(|()| String::new()),
            ("another", Some(c)) => return c.another().map(|()| "Another voice server started. Its page opens by itself".into()),
            _ => {}
        }
        let (answer, effects) = self.0.hall.act(word(0), word(1), word(2));
        self.0.apply(effects);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[tokio::test]
    async fn finds_its_address_by_itself() {
        if address::find([0, 0, 0, 0].into(), &[]).await.public.is_some() {
            return; // This computer's own network card has a public address.
        }
        // Tells everyone that they are 5.6.7.8.
        static ASKED: AtomicU32 = AtomicU32::new(0);
        let server = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at: &'static str = server.local_addr().unwrap().to_string().leak();
        tokio::spawn(async move {
            let mut m = [0; 32];
            while let Ok((20, from)) = server.recv_from(&mut m).await {
                ASKED.fetch_add(1, Relaxed);
                (m[0], m[3]) = (1, 12);
                m[20..].copy_from_slice(&[0, 1, 0, 8, 0, 1, 0, 0, 5, 6, 7, 8]);
                server.send_to(&m, from).await.unwrap();
            }
        });
        let folder = std::env::temp_dir().join(format!("tfar_voice_finds_{}", std::process::id()));
        let program = Program::load(folder.clone(), [0, 0, 0, 0].into()).unwrap();
        let reachable = || program.hall().json(true)["reachable"].as_str().unwrap().to_string();
        program.hall().act("network", "voice.example.org", "9987").0.unwrap();
        let job = tokio::spawn(program.clone().find_address(Box::leak(Box::new([at]))));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!((reachable().as_str(), ASKED.load(Relaxed)), ("voice.example.org:9987", 0), "nobody is asked");
        program.hall().act("network", "", "9987").0.unwrap();
        for _ in 0..60 {
            if reachable() == "5.6.7.8:9987" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!((reachable().as_str(), ASKED.load(Relaxed)), ("5.6.7.8:9987", 1));
        job.abort();
        let _ = std::fs::remove_dir_all(folder);
    }
}
