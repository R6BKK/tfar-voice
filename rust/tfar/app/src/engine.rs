//! The player's program without its window: connects to voice servers, keeps what they say, and
//! follows the game.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use acre2_voice_client::{Error, LoginContext, parse_fingerprint};
use serde_json::{Value, json};
use tfar_voice::plugin::{self, Place, commands};
use tfar_voice::voice::{self, Listener};
use tfar_voice_link::login::{Identity, Login, hex, password_key, password_proof};
use tfar_voice_link::{Ban, Briefing, Channel, Person, Rules, ToPlayer, ToServer, You, clean_name, decode, encode, refusal};

use crate::settings::{Folder, Server, Settings};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_PORT: u16 = 9987;
/// Waiting times between tries, in seconds; the last one repeats.
const RETRIES: [u64; 5] = [1, 2, 4, 8, 15];
/// The game's scripts ask for news every other second.
const GAME_SEEN: Duration = Duration::from_secs(8);
const PASS_LIFE: Duration = Duration::from_secs(110);

#[derive(Debug, Clone, PartialEq)]
enum Link {
    Off,
    Connecting,
    Connected,
    /// Trying again then.
    Waiting(Instant, String),
    /// Trying again wouldn't help: why, as a code and a text.
    Stopped(String, String),
}

struct Pass {
    pass: String,
    address: String,
    /// The voice server it is for. Another one could misuse it.
    fingerprint: String,
    since: Instant,
}

/// The Arma side.
#[derive(Default)]
struct Arma {
    /// The Steam ID the game told us, since the mission started.
    uid: String,
    /// The voice server knows that we are on this Arma server.
    known: bool,
    pass: Option<Pass>,
    seen: Option<Instant>,
    /// The briefing list while its parts arrive.
    list: Vec<String>,
    /// For the game's chat.
    texts: VecDeque<String>,
}

struct State {
    settings: Settings,
    link: Link,
    tries: usize,
    /// Another address of the same voice server, tried because the usual one doesn't answer.
    elsewhere: Option<String>,
    /// The login on its way has a pass from the Arma server.
    with_pass: bool,
    /// A password the user just typed.
    typed: Option<String>,
    server: String,
    you: You,
    rules: Rules,
    channels: Vec<Channel>,
    people: BTreeMap<u32, Person>,
    talking: HashSet<u32>,
    i_talk: bool,
    bans: Vec<Ban>,
    muted: bool,
    playing: bool,
    arma: Arma,
    bridge_taken: bool,
    /// For the page: number, text, whether something went wrong.
    notices: VecDeque<(u64, String, bool)>,
    next_notice: u64,
    unsaved: bool,
}

pub struct Engine {
    state: Mutex<State>,
    identity: Identity,
    folder: Folder,
}

fn fp_hex(f: &[u8; 32]) -> String {
    hex(f)
}

fn with_port(address: &str) -> String {
    let a = address.trim();
    let bare_v6 = a.matches(':').count() > 1 && !a.starts_with('[');
    let has_port = !bare_v6 && a.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    match (has_port, bare_v6) {
        (true, _) => a.into(),
        (false, true) => format!("[{a}]:{DEFAULT_PORT}"),
        (false, false) => format!("{a}:{DEFAULT_PORT}"),
    }
}

/// What the Arma server says: the public address, and maybe the one in the server's house.
fn addresses(list: &str) -> Vec<String> {
    list.split(',').filter(|a| !a.trim().is_empty()).map(with_port).collect()
}

impl State {
    /// The next address to try after one that didn't answer.
    fn next_address(&self) -> Option<String> {
        let server = self.settings.server()?;
        let usual = with_port(&server.address);
        let pass = self.arma.pass.as_ref().filter(|p| p.fingerprint == server.fingerprint)?;
        let mut others = addresses(&pass.address).into_iter().filter(|a| *a != usual);
        match &self.elsewhere {
            Some(tried) => others.skip_while(|a| a != tried).nth(1),
            None => others.next(),
        }
    }

    /// The voice server answered there, so that is its usual address now.
    fn keep_address(&mut self) {
        if let Some(address) = self.elsewhere.take()
            && let Some(server) = self.settings.server_mut()
        {
            server.address = address;
            self.unsaved = true;
        }
    }

    fn notice(&mut self, text: impl Into<String>, bad: bool) {
        self.next_notice += 1;
        self.notices.push_back((self.next_notice, text.into(), bad));
        while self.notices.len() > 20 {
            self.notices.pop_front();
        }
    }

    /// Also in the game's chat, while there is a game.
    fn announce(&mut self, text: &str, bad: bool) {
        self.notice(text, bad);
        if self.game_running() {
            self.arma.texts.push_back(text.into());
        }
    }

    /// Only in the game's chat: the page shows it in another way.
    fn tell_game(&mut self, text: &str) {
        self.notice("", false);
        if self.game_running() {
            self.arma.texts.push_back(text.into());
        }
    }

    fn game_running(&self) -> bool {
        self.arma.seen.is_some_and(|t| t.elapsed() < GAME_SEEN)
    }

    fn forget_server(&mut self) {
        self.you = You::default();
        self.people.clear();
        self.talking.clear();
        self.bans.clear();
        self.channels.clear();
        self.arma.known = false;
        self.i_talk = false;
    }

    fn wait(&mut self, why: String) {
        let seconds = RETRIES[self.tries.min(RETRIES.len() - 1)];
        self.tries += 1;
        // After a restart of the voice server, not everyone in the same moment.
        let spread = u64::from(std::process::id()) * 7919 % 1500;
        self.link = Link::Waiting(Instant::now() + Duration::from_millis(seconds * 1000 + spread), why);
    }
}

impl Engine {
    /// Loads the settings and gets ready. `start` connects.
    pub fn load(folder: Folder) -> Result<Arc<Self>, String> {
        let (settings, identity) = folder.load()?;
        voice::set_audio(settings.audio());
        voice::set_name(&settings.name);
        voice::set_channel_volume(settings.volume);
        let state = State {
            settings,
            link: Link::Off,
            tries: 0,
            elsewhere: None,
            with_pass: false,
            typed: None,
            server: String::new(),
            you: You::default(),
            rules: Rules::default(),
            channels: Vec::new(),
            people: BTreeMap::new(),
            talking: HashSet::new(),
            i_talk: false,
            bans: Vec::new(),
            muted: false,
            playing: false,
            arma: Arma::default(),
            bridge_taken: false,
            notices: VecDeque::new(),
            next_notice: 0,
            unsaved: true,
        };
        let engine = Arc::new(Self { state: Mutex::new(state), identity, folder });
        voice::set_listener(Box::new(Ears(engine.clone())));
        Ok(engine)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Connects to the server they used last, and keeps the connection alive from now on.
    pub fn start(self: &Arc<Self>) {
        if self.lock().settings.current.is_some() {
            self.connect();
        }
        let me = self.clone();
        std::thread::Builder::new()
            .name("tfar-voice-engine".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(200));
                    me.tick();
                }
            })
            .expect("spawning a thread");
    }

    fn tick(self: &Arc<Self>) {
        let mut s = self.lock();
        let due = matches!(&s.link, Link::Waiting(at, _) if Instant::now() >= *at);
        let save = std::mem::take(&mut s.unsaved).then(|| s.settings.clone());
        drop(s);
        if due {
            self.connect();
        }
        if let Some(settings) = save {
            self.folder.save(&settings);
        }
    }

    pub fn save_now(&self) {
        let settings = self.lock().settings.clone();
        self.folder.save(&settings);
    }

    // ---- the connection ------------------------------------------------------------------------

    /// To the current server, instead of whatever there is.
    fn connect(self: &Arc<Self>) {
        let mut s = self.lock();
        let Some(server) = s.settings.server().cloned() else {
            s.link = Link::Off;
            return;
        };
        s.link = Link::Connecting;
        s.forget_server();
        s.server.clone_from(&server.name);
        let pass = s.arma.pass.as_ref().filter(|p| p.since.elapsed() < PASS_LIFE).map(|p| (p.fingerprint.clone(), p.pass.clone()));
        s.with_pass = pass.as_ref().is_some_and(|(meant, _)| *meant == server.fingerprint);
        let address = with_port(s.elsewhere.as_deref().unwrap_or(&server.address));
        let (typed, name) = (s.typed.clone(), s.settings.name.clone());
        drop(s);

        let me = self.clone();
        let login = move |c: LoginContext| {
            let key = match typed {
                Some(p) => Some(password_key(&p, &c.fingerprint)),
                None => parse_fingerprint(&server.password),
            };
            if let (Some(key), Some(profile)) = (key, me.lock().settings.server_mut()) {
                profile.password = hex(&key);
            }
            let login = Login {
                version: VERSION.into(),
                name,
                key: [0; 32],
                signature: Vec::new(),
                password: key.map(|k| password_proof(&k, &c.binding)),
                pass: pass.filter(|(server, _)| *server == hex(&c.fingerprint)).map(|(_, pass)| pass),
                channel: server.channel,
            };
            encode(&me.identity.sign(login, &c.binding))
        };
        voice::connect(address, parse_fingerprint(&server.fingerprint), login);
    }

    fn connect_to(self: &Arc<Self>, index: usize) {
        {
            let mut s = self.lock();
            s.settings.current = Some(index);
            (s.tries, s.elsewhere) = (0, None);
            s.unsaved = true;
        }
        self.connect();
    }

    pub fn disconnect(&self) {
        voice::disconnect();
        voice::set_channel(None);
        let mut s = self.lock();
        (s.link, s.elsewhere) = (Link::Off, None);
        s.forget_server();
    }

    fn connected(&self, server: [u8; 32]) {
        let (muted, playing) = {
            let mut s = self.lock();
            s.link = Link::Connected;
            s.tries = 0;
            s.typed = None;
            s.keep_address();
            if let Some(p) = s.settings.server_mut() {
                p.fingerprint = fp_hex(&server);
            }
            s.unsaved = true;
            (s.muted, s.playing)
        };
        if muted {
            voice::tell(&ToServer::MicOff(true));
        }
        if playing {
            voice::tell(&ToServer::Playing { on: true, ended: false });
        }
    }

    fn failed(self: &Arc<Self>, error: &Error) {
        let mut s = self.lock();
        s.forget_server();
        match error {
            Error::Rejected(reason) => {
                // It wasn't used up if we never got that far; now it is.
                s.arma.pass = None;
                s.keep_address();
                let (code, text) = refusal::split(reason);
                let text = if text.contains("protocol version") {
                    "This voice server runs another version of TFAR Voice. Get the version it uses.".to_string()
                } else {
                    text.to_string()
                };
                if code == refusal::WRONG_PASSWORD || code == refusal::NEEDS_PASSWORD {
                    s.typed = None;
                    if let Some(p) = s.settings.server_mut() {
                        p.password.clear();
                    }
                }
                if text == "server is full" {
                    s.wait("The voice server is full".into());
                    return;
                }
                s.tell_game(&text);
                s.link = Link::Stopped(code.into(), text);
            }
            Error::OtherServer if s.elsewhere.is_none() => {
                let text = "This isn't the voice server that was there before. If its admin set it up anew, trust it.";
                s.tell_game(text);
                s.link = Link::Stopped("other-server".into(), text.into());
            }
            e => {
                // The game may know other addresses than the one we have.
                s.elsewhere = s.next_address();
                if s.elsewhere.is_some() {
                    drop(s);
                    self.connect();
                    return;
                }
                let first = s.tries == 0;
                let text = format!("Can't reach the voice server: {e}");
                if first {
                    s.announce(&text, true);
                }
                s.wait(text);
            }
        }
    }

    fn closed(&self, reason: &str) {
        voice::set_channel(None);
        let mut s = self.lock();
        s.forget_server();
        let (code, text) = refusal::split(reason);
        if code == refusal::KICKED || code == refusal::BANNED {
            s.tell_game(text);
            s.link = Link::Stopped(code.into(), text.into());
        } else if reason.contains("replaced by a new connection") {
            let text = "You connected from another computer or program.";
            s.tell_game(text);
            s.link = Link::Stopped("replaced".into(), text.into());
        } else {
            s.announce("Lost the voice server, connecting again", true);
            s.wait(format!("Lost the connection: {reason}"));
        }
    }

    // ---- what the voice server says ------------------------------------------------------------

    fn message(&self, data: &[u8]) {
        let Some(msg) = decode::<ToPlayer>(data) else { return };
        match msg {
            ToPlayer::Welcome { server, you, rules, channels, people } => {
                let channel = people.iter().find(|p| p.id == you.id).map(|p| p.channel);
                let mut s = self.lock();
                s.server.clone_from(&server);
                if let Some(p) = s.settings.server_mut() {
                    p.name.clone_from(&server);
                }
                s.arma.known = you.game.is_some();
                if you.game.is_some() {
                    s.arma.pass = None;
                }
                let game = you.game;
                (s.you, s.rules, s.channels) = (you, rules, channels);
                s.people = people.into_iter().map(|p| (p.id, p)).collect();
                s.tell_game(&format!("Connected to {server}"));
                s.unsaved = true;
                drop(s);
                Self::follow(rules);
                voice::set_game(game);
                voice::set_channel(channel);
            }
            ToPlayer::You(you) => {
                let mut s = self.lock();
                if you.game.is_some() {
                    s.arma.known = true;
                    s.arma.pass = None;
                }
                if you.admin && !s.you.admin {
                    s.announce("You are now an admin of this voice server", false);
                }
                let game = you.game;
                s.you = you;
                drop(s);
                voice::set_game(game);
            }
            ToPlayer::Server(name) => {
                let mut s = self.lock();
                s.server.clone_from(&name);
                if let Some(p) = s.settings.server_mut() {
                    p.name = name;
                }
                s.unsaved = true;
            }
            ToPlayer::Rules(rules) => {
                let mut s = self.lock();
                if rules.channels_only != s.rules.channels_only && s.playing {
                    let text = if rules.channels_only { "An admin called everyone into the channels" } else { "Voice follows the mission again" };
                    s.announce(text, false);
                }
                s.rules = rules;
                drop(s);
                Self::follow(rules);
            }
            ToPlayer::Channels(channels) => self.lock().channels = channels,
            ToPlayer::Person(p) => {
                let mut s = self.lock();
                let me = p.id == s.you.id;
                let channel = p.channel;
                let before = s.people.insert(p.id, p.clone());
                if me && before.as_ref().is_some_and(|b| b.muted != p.muted) {
                    s.announce(if p.muted { "An admin muted you" } else { "You are no longer muted" }, p.muted);
                }
                let moved = me && before.is_none_or(|b| b.channel != channel);
                if moved {
                    if let Some(server) = s.settings.server_mut() {
                        server.channel = Some(channel);
                    }
                    s.talking.clear();
                    s.unsaved = true;
                }
                drop(s);
                if moved {
                    voice::set_channel(Some(channel));
                }
            }
            ToPlayer::Gone(id) => {
                let mut s = self.lock();
                s.people.remove(&id);
                s.talking.remove(&id);
                drop(s);
                voice::gone(id);
            }
            ToPlayer::Presence { id, uid, nick, volume } => voice::met(id, uid, nick, volume),
            ToPlayer::Game { id, data } => voice::from_fellow(id, &data),
            ToPlayer::Answer { ok, text } => self.lock().notice(text, !ok),
            ToPlayer::Bans(bans) => self.lock().bans = bans,
        }
    }

    fn follow(rules: Rules) {
        voice::set_quality(rules.quality);
        voice::set_channels_only(rules.channels_only);
    }

    // ---- what the game says --------------------------------------------------------------------

    /// A message over TFAR's bridge: TFAR's own, or our addon's (they start with TFV).
    pub fn game_says(self: &Arc<Self>, text: &str) -> String {
        let Some(ours) = text.strip_prefix("TFV\t") else { return tfar_voice::pipe_call(text) };
        let ours = ours.strip_suffix('~').unwrap_or(ours);
        let words: Vec<&str> = ours.split('\t').collect();
        let word = |i: usize| words.get(i).copied().unwrap_or_default();
        self.lock().arma.seen = Some(Instant::now());
        match word(0) {
            // join, Steam ID, version of the mod
            "join" => {
                let mut s = self.lock();
                (s.arma.uid, s.arma.known) = (word(1).into(), false);
                if word(2) != VERSION {
                    let text = format!("The mod has version {}, but this program has {VERSION}. Get the same for both", word(2));
                    s.announce(&text, true);
                }
            }
            "poll" => return self.poll(),
            // pass, Steam ID, address, fingerprint, pass
            "pass" => self.pass(word(1), word(2), word(3), word(4)),
            "refused" => {
                let text = format!("The voice server doesn't let you in: {}", word(1));
                self.lock().announce(&text, true);
            }
            // briefing, name, first part, last part, Steam IDs
            "briefing" => {
                let mut s = self.lock();
                if word(2) == "1" {
                    s.arma.list.clear();
                }
                s.arma.list.extend(word(4).split(',').filter(|u| !u.is_empty()).map(str::to_string));
                if word(3) == "1" {
                    let list = std::mem::take(&mut s.arma.list);
                    drop(s);
                    voice::start_ticker();
                    voice::apply(commands::briefing(word(1), list));
                }
            }
            "talk" => voice::push_to_talk(word(1) == "1"),
            "mute" => self.toggle_mute(),
            _ => tracing::debug!(%ours, "unknown message from the addon"),
        }
        String::new()
    }

    /// [connected, knows who plays, needs a pass, briefing rule, [texts for the chat]]
    fn poll(&self) -> String {
        let mut s = self.lock();
        let texts: Vec<String> = s.arma.texts.drain(..).take(5).map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect();
        let waiting = s.arma.pass.as_ref().is_some_and(|p| p.since.elapsed() < Duration::from_secs(15));
        let joined = !s.arma.uid.is_empty();
        let needs = joined && !s.arma.known && !waiting;
        let briefing = match s.rules.briefing {
            Briefing::Side => "side",
            Briefing::Squad => "squad",
            Briefing::Channel => "channel",
        };
        format!("[{},{joined},{needs},\"{briefing}\",[{}]]", s.link == Link::Connected, texts.join(","))
    }

    /// The Arma server vouches for us.
    fn pass(self: &Arc<Self>, uid: &str, address: &str, fingerprint: &str, pass: &str) {
        let mut s = self.lock();
        let here = s.link == Link::Connected && s.settings.server().is_some_and(|p| p.fingerprint == fingerprint);
        s.arma.pass = Some(Pass {
            pass: pass.into(),
            address: address.into(),
            fingerprint: fingerprint.into(),
            since: Instant::now(),
        });
        if here && s.you.uid.as_deref() == Some(uid) {
            drop(s);
            voice::tell(&ToServer::Pass(pass.into()));
            return;
        }
        // Another server than ours, or it doesn't know our Steam ID yet: log in with the pass.
        let all = addresses(address);
        let index = s.settings.servers.iter().position(|p| p.fingerprint == fingerprint).or_else(|| {
            // Typed in, but never reached.
            s.settings.servers.iter().position(|p| p.fingerprint.is_empty() && all.contains(&with_port(&p.address)))
        });
        // With a pass on its way already, starting anew would never get to the other addresses.
        if index.is_some() && index == s.settings.current && s.link == Link::Connecting && s.with_pass {
            return;
        }
        let index = index.unwrap_or_else(|| {
            let first = all.first().cloned().unwrap_or_default();
            s.settings.servers.push(Server {
                name: first.clone(),
                address: first,
                fingerprint: fingerprint.into(),
                ..Server::default()
            });
            s.settings.servers.len() - 1
        });
        s.settings.servers[index].fingerprint = fingerprint.into();
        if s.settings.servers[index].address.is_empty() {
            s.arma.pass = None;
            s.announce("The voice server's public address isn't set. Tell the admin", true);
            return;
        }
        drop(s);
        // The game is waiting for us; closing the old connection takes a moment.
        let me = self.clone();
        std::thread::spawn(move || me.connect_to(index));
    }

    fn playing(&self, on: bool, ended: bool) {
        self.lock().playing = on;
        voice::tell(&ToServer::Playing { on, ended });
    }

    /// Something the user should know.
    pub fn warn(&self, text: &str) {
        self.lock().notice(text, true);
    }

    pub fn bridge_taken(&self, taken: bool) {
        let mut s = self.lock();
        s.bridge_taken = taken;
        if taken {
            s.notice("TeamSpeak with the TFAR plugin is running. Close it, or you have no voice in Arma", true);
        }
    }

    // ---- the user ------------------------------------------------------------------------------

    pub fn toggle_mute(&self) {
        let muted = {
            let mut s = self.lock();
            s.muted = !s.muted;
            let (muted, running) = (s.muted, s.game_running());
            if running {
                s.arma.texts.push_back(if muted { "microphone off" } else { "microphone on" }.into());
            }
            muted
        };
        voice::mute(muted);
        voice::tell(&ToServer::MicOff(muted));
    }

    #[must_use]
    pub fn is_muted(&self) -> bool {
        self.lock().muted
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.lock().link == Link::Connected
    }

    /// (talk, mute)
    #[must_use]
    pub fn keys(&self) -> (u16, u16) {
        let s = self.lock();
        (s.settings.talk_key, s.settings.mute_key)
    }

    pub fn set_key(&self, which: &str, code: u16) {
        let mut s = self.lock();
        match which {
            "talk" => s.settings.talk_key = code,
            _ => s.settings.mute_key = code,
        }
        s.unsaved = true;
    }

    /// A click on the page.
    pub fn click(self: &Arc<Self>, words: &[String]) -> Result<String, String> {
        let word = |i: usize| words.get(i).map_or("", String::as_str);
        let index = || word(1).parse::<usize>().ok().filter(|i| *i < self.lock().settings.servers.len()).ok_or("There is no such server");
        match word(0) {
            "connect" => {
                let i = index()?;
                self.connect_to(i);
            }
            "disconnect" => self.disconnect(),
            "add" => {
                let address = word(1).trim();
                let ok = !address.is_empty() && address.len() <= 255 && address.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b));
                if !ok {
                    return Err("Enter the voice server's address, for example voice.example.org".into());
                }
                let mut s = self.lock();
                let known = s.settings.servers.iter().position(|p| with_port(&p.address) == with_port(address));
                let i = known.unwrap_or_else(|| {
                    s.settings.servers.push(Server { name: address.into(), address: address.into(), ..Server::default() });
                    s.settings.servers.len() - 1
                });
                s.typed = Some(word(2).to_string()).filter(|p| !p.is_empty());
                drop(s);
                self.connect_to(i);
            }
            "remove" => {
                let i = index()?;
                if self.lock().settings.current == Some(i) {
                    self.disconnect();
                }
                let mut s = self.lock();
                s.settings.servers.remove(i);
                s.settings.current = s.settings.current.filter(|c| *c != i).map(|c| if c > i { c - 1 } else { c });
                s.unsaved = true;
            }
            "password" => {
                self.lock().typed = Some(word(1).to_string());
                self.connect();
            }
            "trust" => {
                if let Some(p) = self.lock().settings.server_mut() {
                    p.fingerprint.clear();
                    p.password.clear();
                }
                self.connect();
            }
            "channel" => {
                let id = word(1).parse().map_err(|_| "There is no such channel")?;
                if !voice::tell(&ToServer::Channel(id)) {
                    return Err("You aren't connected".into());
                }
            }
            "name" => {
                let name = clean_name(word(1));
                if name.is_empty() {
                    return Err("Enter a name".into());
                }
                voice::set_name(&name);
                voice::tell(&ToServer::Name(name.clone()));
                let mut s = self.lock();
                s.settings.name = name;
                s.unsaved = true;
            }
            "mute" => self.toggle_mute(),
            "set" => {
                let mut s = self.lock();
                s.settings.set(word(1), word(2))?;
                s.unsaved = true;
                let (audio, volume) = (s.settings.audio(), s.settings.volume);
                drop(s);
                voice::set_audio(audio);
                voice::set_channel_volume(volume);
            }
            "admin" => {
                let msg = ToServer::Admin { action: word(1).into(), a: word(2).into(), b: word(3).into() };
                if !voice::tell(&msg) {
                    return Err("You aren't connected".into());
                }
            }
            a => return Err(format!("Unknown action {a}")),
        }
        Ok(String::new())
    }

    /// Everything the page shows.
    #[must_use]
    pub fn json(&self) -> Value {
        let place = match plugin::state().place() {
            Place::Channel => "channel",
            Place::Briefing => "briefing",
            Place::Mission => "mission",
        };
        let stats = voice::stats().unwrap_or_default();
        let s = self.lock();
        let (state, code, text) = match &s.link {
            Link::Off => ("off", "", ""),
            Link::Connecting => ("connecting", "", ""),
            Link::Connected => ("connected", "", ""),
            Link::Waiting(_, why) => ("waiting", "", why.as_str()),
            Link::Stopped(code, why) => ("stopped", code.as_str(), why.as_str()),
        };
        let people: Vec<Value> = s
            .people
            .values()
            .map(|p| {
                let mut v = json!(p);
                v["talking"] = (if p.id == s.you.id { s.i_talk } else { s.talking.contains(&p.id) }).into();
                v
            })
            .collect();
        let servers: Vec<Value> = s.settings.servers.iter().map(|p| json!({"name": p.name, "address": p.address})).collect();
        json!({
            "version": VERSION, "place": place, "playing": s.playing, "arma": s.game_running(), "teamspeak": s.bridge_taken,
            "link": {"state": state, "code": code, "text": text, "server": s.server, "ping": stats.rtt_ms.round(),
                     "lossIn": stats.loss_in, "lossOut": stats.loss_out},
            "servers": servers, "current": s.settings.current, "you": s.you, "rules": s.rules, "channels": s.channels,
            "people": people, "muted": s.muted, "bans": s.bans,
            "settings": {
                "name": s.settings.name, "push_to_talk": s.settings.push_to_talk, "threshold": s.settings.threshold,
                "noise": s.settings.noise, "speech": s.settings.speech, "gain": s.settings.gain, "input": s.settings.input,
                "output": s.settings.output, "volume": s.settings.volume,
            },
            "notices": s.notices.iter().map(|(id, text, bad)| json!({"id": id, "text": text, "bad": bad})).collect::<Vec<_>>(),
        })
    }
}

/// What the voice module reports.
struct Ears(Arc<Engine>);

impl Listener for Ears {
    fn connected(&self, server: [u8; 32]) {
        self.0.connected(server);
    }
    fn failed(&self, error: Error) {
        self.0.failed(&error);
    }
    fn closed(&self, reason: String) {
        self.0.closed(&reason);
    }
    fn message(&self, data: Vec<u8>) {
        self.0.message(&data);
    }
    fn talking(&self, who: Option<u32>, on: bool) {
        let mut s = self.0.lock();
        match who {
            None => s.i_talk = on,
            Some(id) if on => drop(s.talking.insert(id)),
            Some(id) => drop(s.talking.remove(&id)),
        }
    }
    fn playing(&self, on: bool, ended: bool) {
        self.0.playing(on, ended);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (typed, meant) in [
            ("voice.example.org", "voice.example.org:9987"),
            (" 203.0.113.5:1234 ", "203.0.113.5:1234"),
            ("2001:db8::1", "[2001:db8::1]:9987"),
            ("[2001:db8::1]:5", "[2001:db8::1]:5"),
        ] {
            assert_eq!(with_port(typed), meant);
        }
    }

    #[test]
    fn other_addresses_of_the_same_server() {
        let folder = std::env::temp_dir().join(format!("tfar_voice_addresses_{}", std::process::id()));
        let engine = Engine::load(Folder(folder.clone())).unwrap();
        let mut s = engine.lock();
        s.settings.servers = vec![Server { address: "1.1.1.1".into(), fingerprint: "aa".into(), ..Server::default() }];
        s.settings.current = Some(0);
        assert_eq!(s.next_address(), None, "the game said nothing");
        let address = "5.6.7.8:9987,1.1.1.1:9987,192.168.1.20:9987".to_string();
        s.arma.pass = Some(Pass { pass: "x".into(), address, fingerprint: "aa".into(), since: Instant::now() });
        let mut order = Vec::new();
        while let Some(a) = s.next_address() {
            order.push(a.clone());
            s.elsewhere = Some(a);
        }
        assert_eq!(order, ["5.6.7.8:9987", "192.168.1.20:9987"]);
        // The last one answered: from now on it comes first, and the others after it.
        s.keep_address();
        assert_eq!((s.settings.servers[0].address.as_str(), s.elsewhere.is_none()), ("192.168.1.20:9987", true));
        assert_eq!(s.next_address().as_deref(), Some("5.6.7.8:9987"));
        s.arma.pass.as_mut().unwrap().fingerprint = "bb".into();
        assert_eq!(s.next_address(), None, "those are for another voice server");
        drop(s);
        let _ = std::fs::remove_dir_all(folder);
    }
}
