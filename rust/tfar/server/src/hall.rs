//! Who is here, in which channel, on which Arma server, and who may do what.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use acre2_voice_proto::{ChannelRule, ExternalId, PeerId};
use acre2_voice_server::app::{App, Effect};
use tfar_voice_link::login::{Login, password_key, password_ok, secret};
use tfar_voice_link::{
    Ban, Briefing, Channel, FromGame, GamePlayer, Person, ToGame, ToPlayer, ToServer, You, channel_key,
    clean_name, decode, encode, is_uid, refusal,
};

use crate::address::Found;
use crate::data::{Data, Known, with_port};

const PASS_LIFE: Duration = Duration::from_secs(120);
/// This many wrong passwords, then a break.
const WRONG_PASSWORDS: u32 = 5;
const BREAK: Duration = Duration::from_secs(60);
/// Players keep their radio this long after the connection to their Arma server broke.
const GAME_LINGERS: Duration = Duration::from_secs(120);
/// Without news for this long, that Arma server runs no mission.
const STALE: Duration = Duration::from_secs(10);
const LOG_LEN: usize = 200;
const MAX_CHANNELS: usize = 50;
const MAX_GAME_DATA: usize = 4096;
/// Longest name in the game, in bytes.
const MAX_NICK: usize = 200;
/// The voice server's channels for a player's own voice and for frequencies (see `routing` in
/// the player's part): only for people on an Arma server.
const PLAYER_PREFIX: &str = "v:";
const RADIO_PREFIX: &str = "f:";

/// Someone who is connected.
struct Live {
    program: String,
    version: String,
    person: Person,
    game: Option<u64>,
    presence: Option<(String, i32)>,
}

impl Live {
    fn who(&self) -> &str {
        &self.person.who
    }
}

#[derive(Default)]
struct Game {
    /// The connection to it; None while it is broken.
    link: Option<u64>,
    lost: Option<Instant>,
    name: String,
    address: String,
    mission: String,
    briefing: bool,
    dead_hear: bool,
    players: Vec<GamePlayer>,
    updated: Option<Instant>,
}

impl Game {
    fn running(&self) -> bool {
        self.link.is_some() && self.updated.is_some_and(|t| t.elapsed() < STALE)
    }
}

struct Pass {
    uid: String,
    game: u64,
    made: Instant,
}

/// Who clicked.
#[derive(Clone, Copy)]
pub enum By<'a> {
    Super,
    Admin(&'a str),
}

struct State {
    data: Data,
    /// Our address, as far as the program knows it by itself.
    found: Found,
    changed: bool,
    fingerprint: [u8; 32],
    password: Option<[u8; 32]>,
    live: BTreeMap<PeerId, Live>,
    games: BTreeMap<u64, Game>,
    /// Connection -> Arma server
    links: HashMap<u64, u64>,
    passes: HashMap<String, Pass>,
    wrong: HashMap<IpAddr, (u32, Instant)>,
    /// Who is muted, and whether by the super admin (then admins can't unmute).
    muted: BTreeMap<String, bool>,
    log: VecDeque<(u64, String, String)>,
    restart: bool,
    /// Why the voice server doesn't run.
    pub error: String,
}

pub struct Hall(Mutex<State>);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn hex(b: &[u8; 32]) -> String {
    tfar_voice_link::login::hex(b)
}

impl State {
    fn set_password(&mut self) {
        let p = self.data.password.trim();
        self.password = (!p.is_empty()).then(|| password_key(p, &self.fingerprint));
    }

    fn save_soon(&mut self) {
        self.changed = true;
    }

    // ---- telling people ------------------------------------------------------------------------

    fn all(&self) -> Vec<PeerId> {
        self.live.keys().copied().collect()
    }

    fn admins(&self) -> Vec<PeerId> {
        self.live.iter().filter(|(_, l)| l.person.admin).map(|(p, _)| *p).collect()
    }

    /// The others on the same Arma server.
    fn fellows(&self, peer: PeerId) -> Vec<PeerId> {
        let game = self.live.get(&peer).and_then(|l| l.game);
        self.live.iter().filter(|(p, l)| **p != peer && game.is_some() && l.game == game).map(|(p, _)| *p).collect()
    }

    fn you(&self, peer: PeerId) -> You {
        self.live.get(&peer).map_or_else(You::default, |l| You {
            id: peer.0,
            uid: l.person.uid.clone(),
            admin: l.person.admin,
            game: l.game,
        })
    }

    fn tell_person(&self, peer: PeerId) -> Vec<Effect> {
        self.live
            .get(&peer)
            .map(|l| tell(self.all(), &ToPlayer::Person(l.person.clone())))
            .into_iter()
            .collect()
    }

    /// Where someone may talk and listen: in their own channel, and with the players of the Arma
    /// server they are on. Nobody can listen to a mission from outside.
    fn permissions(&self, peer: PeerId) -> Option<Effect> {
        let l = self.live.get(&peer)?;
        let talk = !l.person.muted;
        let rule = |prefix: String, tx: bool| ChannelRule { prefix, allow_tx: tx, allow_rx: true };
        let mut rules = vec![rule(channel_key(l.person.channel), talk)];
        if let Some(game) = l.game {
            rules.push(rule(PLAYER_PREFIX.into(), false));
            rules.push(rule(format!("{PLAYER_PREFIX}{}", l.who()), talk));
            rules.push(rule(format!("{RADIO_PREFIX}{game}:"), talk));
        }
        Some(Effect::Rules { external_id: Some(l.who().to_string()), rules })
    }

    fn enter(&mut self, peer: PeerId, channel: u32) -> Vec<Effect> {
        let Some(l) = self.live.get_mut(&peer) else { return Vec::new() };
        if l.person.channel == channel || self.data.channel(channel).is_none() {
            return Vec::new();
        }
        l.person.channel = channel;
        let mut out: Vec<Effect> = self.permissions(peer).into_iter().collect();
        out.extend(self.tell_person(peer));
        out
    }

    // ---- coming and going ----------------------------------------------------------------------

    fn ban_of(&self, program: &str, uid: Option<&str>) -> Option<&Ban> {
        self.data.bans.iter().find(|b| b.who == program || Some(b.who.as_str()) == uid)
    }

    fn check_password(&mut self, from: IpAddr, login: &Login, binding: &[u8; 32]) -> Result<(), String> {
        let Some(key) = self.password else {
            return Err(refusal::new(
                refusal::OTHER,
                "Only players who have been on this server's Arma server can come in. Join it once, then it works.",
            ));
        };
        if let Some((n, since)) = self.wrong.get(&from)
            && *n >= WRONG_PASSWORDS
            && since.elapsed() < BREAK
        {
            return Err(refusal::new(refusal::OTHER, "Too many wrong passwords. Try again in a minute."));
        }
        match &login.password {
            None => Err(refusal::new(refusal::NEEDS_PASSWORD, "This voice server needs a password.")),
            Some(proof) if password_ok(&key, binding, proof) => {
                self.wrong.remove(&from);
                Ok(())
            }
            Some(_) => {
                let entry = self.wrong.entry(from).or_insert((0, Instant::now()));
                if entry.1.elapsed() >= BREAK {
                    entry.0 = 0;
                }
                *entry = (entry.0 + 1, Instant::now());
                Err(refusal::new(refusal::WRONG_PASSWORD, "The password is wrong."))
            }
        }
    }

    fn redeem(&mut self, pass: &str) -> Option<Pass> {
        self.passes.remove(pass).filter(|p| p.made.elapsed() < PASS_LIFE)
    }

    fn login(&mut self, peer: PeerId, data: &[u8], binding: &[u8; 32], from: SocketAddr) -> Result<ExternalId, String> {
        let login: Login = decode(data)
            .filter(|l: &Login| l.is_genuine(binding))
            .ok_or_else(|| refusal::new(refusal::OTHER, "The voice server didn't understand the login."))?;
        let program = login.id();
        let pass = login.pass.as_deref().and_then(|p| self.redeem(p));
        let known = self.data.people.get(&program).cloned().unwrap_or_default();
        let uid = pass.as_ref().map(|p| p.uid.clone()).or(known.uid);
        if let Some(ban) = self.ban_of(&program, uid.as_deref()) {
            let why = if ban.reason.is_empty() { String::new() } else { format!(": {}", ban.reason) };
            return Err(refusal::new(refusal::BANNED, &format!("You are banned from this voice server{why}")));
        }
        if uid.is_none() {
            self.check_password(from.ip(), &login, binding)?;
        }

        let name = Some(clean_name(&login.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Player".into());
        self.data.people.insert(program.clone(), Known { uid: uid.clone(), name: name.clone(), seen: now() });
        self.save_soon();
        let channel = login.channel.filter(|c| self.data.channel(*c).is_some()).unwrap_or(self.data.first_channel());
        let who = uid.clone().unwrap_or_else(|| program.clone());
        let live = Live {
            version: login.version.chars().take(20).collect(),
            person: Person {
                id: peer.0,
                who: who.clone(),
                name,
                channel,
                playing: false,
                muted: self.muted.contains_key(&who),
                mic_off: false,
                admin: uid.as_ref().is_some_and(|u| self.data.admins.contains_key(u)),
                uid,
            },
            program,
            game: pass.map(|p| p.game),
            presence: None,
        };
        self.live.insert(peer, live);
        Ok(who)
    }

    fn joined(&mut self, peer: PeerId) -> Vec<Effect> {
        let Some(l) = self.live.get(&peer) else { return Vec::new() };
        let (person, admin) = (l.person.clone(), l.person.admin);
        let mut out: Vec<Effect> = self.permissions(peer).into_iter().collect();
        let welcome = ToPlayer::Welcome {
            server: self.data.name.clone(),
            you: self.you(peer),
            rules: self.data.rules,
            channels: self.data.channels.clone(),
            people: self.live.values().map(|l| l.person.clone()).collect(),
        };
        out.push(tell(vec![peer], &welcome));
        if admin {
            out.push(tell(vec![peer], &ToPlayer::Bans(self.data.bans.clone())));
        }
        let others = self.all().into_iter().filter(|p| *p != peer).collect();
        out.push(tell(others, &ToPlayer::Person(person)));
        out.extend(self.introduce(peer));
        out
    }

    /// Tells someone who just came to an Arma server who the others there are.
    fn introduce(&self, peer: PeerId) -> Vec<Effect> {
        self.fellows(peer)
            .into_iter()
            .filter_map(|p| self.presence(p))
            .map(|m| tell(vec![peer], &m))
            .collect()
    }

    fn presence(&self, peer: PeerId) -> Option<ToPlayer> {
        let l = self.live.get(&peer)?;
        let (nick, volume) = l.presence.clone()?;
        Some(ToPlayer::Presence { id: peer.0, uid: l.who().to_string(), nick, volume })
    }

    fn left(&mut self, peer: PeerId) -> Vec<Effect> {
        let Some(l) = self.live.remove(&peer) else { return Vec::new() };
        if let Some(k) = self.data.people.get_mut(&l.program) {
            k.seen = now();
            self.save_soon();
        }
        vec![tell(self.all(), &ToPlayer::Gone(peer.0))]
    }

    fn message(&mut self, peer: PeerId, data: &[u8]) -> Vec<Effect> {
        let (Some(msg), Some(l)) = (decode::<ToServer>(data), self.live.get_mut(&peer)) else { return Vec::new() };
        match msg {
            ToServer::Name(name) => {
                let name = clean_name(&name);
                if name.is_empty() || name == l.person.name {
                    return Vec::new();
                }
                l.person.name.clone_from(&name);
                if let Some(k) = self.data.people.get_mut(&l.program) {
                    k.name = name;
                }
                self.save_soon();
                self.tell_person(peer)
            }
            ToServer::Channel(id) => self.enter(peer, id),
            ToServer::MicOff(off) => {
                l.person.mic_off = off;
                self.tell_person(peer)
            }
            ToServer::Playing { on, ended } => {
                l.person.playing = on;
                let mut out = self.tell_person(peer);
                if !on && ended && let Some(channel) = self.data.after {
                    out.extend(self.enter(peer, channel));
                }
                out
            }
            ToServer::Pass(pass) => {
                let uid = l.person.uid.clone();
                let Some(pass) = self.redeem(&pass).filter(|p| Some(&p.uid) == uid.as_ref()) else { return Vec::new() };
                if let Some(l) = self.live.get_mut(&peer) {
                    l.game = Some(pass.game);
                }
                let mut out: Vec<Effect> = self.permissions(peer).into_iter().collect();
                out.push(tell(vec![peer], &ToPlayer::You(self.you(peer))));
                out.extend(self.introduce(peer));
                out.extend(self.presence(peer).map(|m| tell(self.fellows(peer), &m)));
                out
            }
            ToServer::Presence { nick, .. } if nick.len() > MAX_NICK => Vec::new(),
            ToServer::Presence { nick, volume } => {
                l.presence = Some((nick, volume));
                self.presence(peer).map(|m| tell(self.fellows(peer), &m)).into_iter().collect()
            }
            ToServer::Game(data) if data.len() <= MAX_GAME_DATA => {
                vec![tell(self.fellows(peer), &ToPlayer::Game { id: peer.0, data })]
            }
            ToServer::Game(_) => Vec::new(),
            ToServer::Admin { action, a, b } => {
                let Some(uid) = l.person.uid.clone().filter(|_| l.person.admin) else { return Vec::new() };
                let (answer, mut out) = self.act(By::Admin(&uid), &action, &a, &b);
                let (ok, text) = answer.map_or_else(|e| (false, e), |t| (true, t));
                out.push(tell(vec![peer], &ToPlayer::Answer { ok, text }));
                out
            }
        }
    }

    // ---- Arma servers --------------------------------------------------------------------------

    fn game_message(&mut self, link: u64, data: &[u8]) -> Vec<Effect> {
        let Some(msg) = decode::<FromGame>(data) else { return Vec::new() };
        if let FromGame::Hello { id, name, address } = msg {
            self.links.insert(link, id);
            let g = self.games.entry(id).or_default();
            (g.link, g.lost) = (Some(link), None);
            (g.name, g.address) = (clean_name(&name), address.trim().to_string());
            let text = format!("Arma server connected: {}", g.name);
            self.note("Voice server", text);
            return Vec::new();
        }
        let Some(id) = self.links.get(&link).copied() else { return Vec::new() };
        let Some(g) = self.games.get_mut(&id) else { return Vec::new() };
        match msg {
            FromGame::Hello { .. } => Vec::new(),
            FromGame::State { mission, briefing, dead_hear, mut players } => {
                // Arma takes the dead out of their group.
                for p in &mut players {
                    if p.side == "UNKNOWN" && p.state == "dead" && let Some(o) = g.players.iter().find(|o| o.uid == p.uid) {
                        p.side.clone_from(&o.side);
                        p.group.clone_from(&o.group);
                    }
                }
                (g.mission, g.briefing, g.dead_hear, g.players) = (mission, briefing, dead_hear, players);
                g.updated = Some(Instant::now());
                Vec::new()
            }
            FromGame::Pass { uid } => {
                if !is_uid(&uid) {
                    return Vec::new();
                }
                if let Some(ban) = self.ban_of("", Some(&uid)) {
                    let reason = if ban.reason.is_empty() { "banned".to_string() } else { format!("banned: {}", ban.reason) };
                    return vec![tell_game(link, &ToGame::Refused { uid, reason })];
                }
                let pass = secret() + &secret();
                self.passes.insert(pass.clone(), Pass { uid: uid.clone(), game: id, made: Instant::now() });
                let address = self.addresses();
                vec![tell_game(link, &ToGame::Pass { uid, pass, address, fingerprint: hex(&self.fingerprint) })]
            }
        }
    }

    fn game_left(&mut self, link: u64) -> Vec<Effect> {
        if let Some(g) = self.links.remove(&link).and_then(|id| self.games.get_mut(&id))
            && g.link == Some(link)
        {
            (g.link, g.lost) = (None, Some(Instant::now()));
            let text = format!("Arma server disconnected: {}", g.name);
            self.note("Voice server", text);
        }
        Vec::new()
    }

    /// What somebody typed in: here, or on an Arma server.
    fn typed_address(&self) -> &str {
        if self.data.address.is_empty() {
            self.games.values().map(|g| g.address.as_str()).find(|a| !a.is_empty()).unwrap_or_default()
        } else {
            &self.data.address
        }
    }

    /// Where players reach us.
    fn address(&self) -> String {
        match (self.typed_address(), self.found.public) {
            ("", None) => String::new(),
            ("", Some(ip)) => with_port(&ip.to_string(), self.data.port),
            (typed, _) => with_port(typed, self.data.port),
        }
    }

    /// The same for a player's program. Not every router lets players in the house use the public
    /// address, so the one in the house comes second.
    fn addresses(&self) -> String {
        let local = self.found.local.map(|ip| with_port(&ip.to_string(), self.data.port));
        let mut all = vec![self.address()];
        all.extend(local);
        all.retain(|a| !a.is_empty());
        all.dedup();
        all.join(",")
    }

    fn tick(&mut self) -> Vec<Effect> {
        self.passes.retain(|_, p| p.made.elapsed() < PASS_LIFE);
        self.wrong.retain(|_, (_, t)| t.elapsed() < BREAK);
        let gone: Vec<u64> =
            self.games.iter().filter(|(_, g)| g.lost.is_some_and(|t| t.elapsed() > GAME_LINGERS)).map(|(id, _)| *id).collect();
        let mut out = Vec::new();
        for id in gone {
            self.games.remove(&id);
            let peers: Vec<PeerId> = self.live.iter().filter(|(_, l)| l.game == Some(id)).map(|(p, _)| *p).collect();
            for peer in peers {
                if let Some(l) = self.live.get_mut(&peer) {
                    (l.game, l.presence) = (None, None);
                }
                out.extend(self.permissions(peer));
                out.push(tell(vec![peer], &ToPlayer::You(self.you(peer))));
            }
        }
        out
    }

    // ---- admins --------------------------------------------------------------------------------

    fn note(&mut self, who: &str, what: String) {
        tracing::info!(%who, %what, "activity");
        self.log.push_front((now(), who.to_string(), what));
        self.log.truncate(LOG_LEN);
    }

    fn peers_of(&self, who: &str) -> Vec<PeerId> {
        self.live.iter().filter(|(_, l)| l.who() == who || l.program == who).map(|(p, _)| *p).collect()
    }

    fn name_of(&self, who: &str) -> String {
        let live = self.live.values().find(|l| l.who() == who || l.program == who).map(|l| l.person.name.clone());
        let in_game = || self.games.values().flat_map(|g| &g.players).find(|p| p.uid == who).map(|p| p.name.clone());
        let known = || self.data.people.iter().find(|(id, k)| *id == who || k.uid.as_deref() == Some(who)).map(|(_, k)| k.name.clone());
        let banned = || self.data.bans.iter().find(|b| b.who == who).map(|b| b.name.clone());
        live.or_else(in_game)
            .or_else(known)
            .or_else(banned)
            .or_else(|| self.data.admins.get(who).cloned())
            .unwrap_or_else(|| who.to_string())
    }

    /// Runs a click. The answer is for whoever clicked.
    fn act(&mut self, by: By<'_>, action: &str, a: &str, b: &str) -> (Result<String, String>, Vec<Effect>) {
        let mut out = Vec::new();
        let result = self.run(by, action, a.trim(), b.trim(), &mut out);
        if let Ok(done) = &result {
            let who = match by {
                By::Super => "Super admin".to_string(),
                By::Admin(uid) => self.name_of(uid),
            };
            self.note(&who, done.clone());
            self.save_soon();
        }
        (result, out)
    }

    fn check_channel(&self, id: &str) -> Result<Channel, String> {
        id.parse().ok().and_then(|id| self.data.channel(id)).cloned().ok_or_else(|| "There is no such channel".into())
    }

    #[allow(clippy::too_many_lines)]
    fn run(&mut self, by: By<'_>, action: &str, a: &str, b: &str, out: &mut Vec<Effect>) -> Result<String, String> {
        let by_super = matches!(by, By::Super);
        let for_super = matches!(
            action,
            "promote" | "demote" | "name" | "password" | "network" | "restart" | "channel-add" | "channel-name" | "channel-up" | "channel-remove"
        );
        if for_super && !by_super {
            return Err("Only the super admin can do that".into());
        }
        if matches!(action, "mute" | "unmute" | "kick" | "ban" | "move") {
            let here = !self.peers_of(a).is_empty();
            if !here && !is_uid(a) && !self.data.people.contains_key(a) {
                return Err("Nobody here has that ID".into());
            }
            let same = matches!(by, By::Admin(uid) if uid == a);
            if !by_super && !same && self.data.admins.contains_key(a) {
                return Err("Only the super admin can do that to an admin".into());
            }
        }
        let name = self.name_of(a);
        let truth = |s: &str| match s {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(format!("{s} is neither true nor false")),
        };
        Ok(match action {
            "mute" => {
                let locked = by_super || self.muted.get(a) == Some(&true);
                self.muted.insert(a.to_string(), locked);
                self.show_muted(a, true, out);
                format!("{name} is muted")
            }
            "unmute" => {
                if !by_super && self.muted.get(a) == Some(&true) {
                    return Err("The super admin muted this player".into());
                }
                self.muted.remove(a);
                self.show_muted(a, false, out);
                format!("{name} is no longer muted")
            }
            "kick" => {
                let peers = self.peers_of(a);
                if peers.is_empty() {
                    return Err(format!("{name} isn't connected"));
                }
                kick(&peers, refusal::KICKED, "You were kicked from this voice server", b, out);
                format!("{name} was kicked{}", because(b))
            }
            "ban" => {
                self.data.bans.retain(|x| x.who != a);
                let by = match by {
                    By::Super => "Super admin".into(),
                    By::Admin(uid) => self.name_of(uid),
                };
                self.data.bans.push(Ban { who: a.into(), name: name.clone(), reason: clean_text(b), by, by_super, at: now() });
                self.passes.retain(|_, p| p.uid != a);
                kick(&self.peers_of(a), refusal::BANNED, "You are banned from this voice server", b, out);
                self.show_bans(out);
                format!("{name} is banned{}", because(b))
            }
            "unban" => {
                let ban = self.data.bans.iter().find(|x| x.who == a).ok_or("Nobody with that ID is banned")?;
                if ban.by_super && !by_super {
                    return Err("The super admin banned this player".into());
                }
                self.data.bans.retain(|x| x.who != a);
                self.show_bans(out);
                format!("{name} is no longer banned")
            }
            "move" => {
                let channel = self.check_channel(b)?;
                let peers = self.peers_of(a);
                if peers.is_empty() {
                    return Err(format!("{name} isn't connected"));
                }
                for p in peers {
                    out.extend(self.enter(p, channel.id));
                }
                format!("{name} was moved to {}", channel.name)
            }
            "gather" => {
                let channel = self.check_channel(a)?;
                let all = self.data.rules.channels_only;
                let peers: Vec<PeerId> = self.live.iter().filter(|(_, l)| all || !l.person.playing).map(|(p, _)| *p).collect();
                for p in peers {
                    out.extend(self.enter(p, channel.id));
                }
                format!("Everyone was moved to {}", channel.name)
            }
            "briefing" => {
                self.data.rules.briefing = match a {
                    "side" => Briefing::Side,
                    "squad" => Briefing::Squad,
                    "channel" => Briefing::Channel,
                    _ => return Err("Side, squad or channel".into()),
                };
                self.show_rules(out);
                format!("In the briefing, players hear their own {a}")
            }
            "quality" => {
                let q = a.parse().ok().filter(|q| *q <= 3).ok_or("0 to 3")?;
                self.data.rules.quality = q;
                self.show_rules(out);
                format!("Voice quality: {}", ["low", "standard", "high", "highest"][usize::from(q)])
            }
            "only" => {
                self.data.rules.channels_only = truth(a)?;
                self.show_rules(out);
                if self.data.rules.channels_only {
                    "Everyone talks in the channels, also during a mission".into()
                } else {
                    "Voice follows the mission again".into()
                }
            }
            "after" => {
                if a.is_empty() {
                    self.data.after = None;
                    "After a mission, everyone goes back to their own channel".into()
                } else {
                    let channel = self.check_channel(a)?;
                    self.data.after = Some(channel.id);
                    format!("After a mission, everyone goes to {}", channel.name)
                }
            }
            "deadhear" => {
                let on = truth(a)?;
                for g in self.games.values_mut() {
                    g.dead_hear = on;
                    out.extend(g.link.map(|l| tell_game(l, &ToGame::DeadHear(on))));
                }
                if on { "Dead players hear the living".into() } else { "Dead players don't hear the living".into() }
            }
            "promote" => {
                if !is_uid(a) {
                    return Err("A Steam ID has 17 digits".into());
                }
                self.data.admins.insert(a.into(), name.clone());
                self.show_admin(a, true, out);
                format!("{name} is now an admin")
            }
            "demote" => {
                self.data.admins.remove(a).ok_or("Nobody with that ID is an admin")?;
                self.show_admin(a, false, out);
                format!("{name} is no longer an admin")
            }
            "channel-add" => {
                let name = clean_name(a);
                if name.is_empty() {
                    return Err("The channel needs a name".into());
                }
                if self.data.channels.len() >= MAX_CHANNELS {
                    return Err(format!("There can be {MAX_CHANNELS} channels"));
                }
                self.data.channels.push(Channel { id: self.data.next_channel, name: name.clone() });
                self.data.next_channel += 1;
                self.show_channels(out);
                format!("New channel: {name}")
            }
            "channel-name" => {
                let (channel, name) = (self.check_channel(a)?, clean_name(b));
                if name.is_empty() {
                    return Err("The channel needs a name".into());
                }
                for c in &mut self.data.channels {
                    if c.id == channel.id {
                        c.name.clone_from(&name);
                    }
                }
                self.show_channels(out);
                format!("Channel {} is now called {name}", channel.name)
            }
            "channel-up" => {
                let channel = self.check_channel(a)?;
                let i = self.data.channels.iter().position(|c| c.id == channel.id).unwrap_or(0);
                if i > 0 {
                    self.data.channels.swap(i, i - 1);
                }
                self.show_channels(out);
                format!("Channel {} moved up", channel.name)
            }
            "channel-remove" => {
                let channel = self.check_channel(a)?;
                if self.data.channels.len() == 1 {
                    return Err("One channel has to stay".into());
                }
                self.data.channels.retain(|c| c.id != channel.id);
                self.data.after = self.data.after.filter(|id| *id != channel.id);
                self.show_channels(out);
                let first = self.data.first_channel();
                let there: Vec<PeerId> =
                    self.live.iter().filter(|(_, l)| l.person.channel == channel.id).map(|(p, _)| *p).collect();
                for p in there {
                    out.extend(self.enter(p, first));
                }
                format!("Channel {} removed", channel.name)
            }
            "name" => {
                let name = clean_name(a);
                if name.is_empty() {
                    return Err("The server needs a name".into());
                }
                self.data.name.clone_from(&name);
                out.push(tell(self.all(), &ToPlayer::Server(name.clone())));
                format!("The server is now called {name}")
            }
            "password" => {
                self.data.password = a.chars().take(100).collect();
                self.set_password();
                if a.is_empty() {
                    "No password: only players who have been on the Arma server can come in".into()
                } else {
                    "The password was changed".into()
                }
            }
            "network" => {
                let ok = a.len() <= 255 && a.bytes().all(|c| c.is_ascii_alphanumeric() || b".-:[]".contains(&c));
                let port = b.parse::<u16>().ok().filter(|p| *p > 0);
                let (true, Some(port)) = (ok, port) else {
                    return Err("Enter an IP or host name, and a port from 1 to 65535".into());
                };
                self.restart |= port != self.data.port;
                (self.data.address, self.data.port) = (a.into(), port);
                match self.address() {
                    a if a.is_empty() => "The server looks for its public IP by itself".into(),
                    a => format!("Players reach this server at {a}"),
                }
            }
            "restart" => {
                self.restart = true;
                "The voice server restarts".into()
            }
            _ => return Err(format!("Unknown action {action}")),
        })
    }

    fn show_muted(&mut self, who: &str, muted: bool, out: &mut Vec<Effect>) {
        for p in self.peers_of(who) {
            if let Some(l) = self.live.get_mut(&p) {
                l.person.muted = muted;
            }
            out.extend(self.permissions(p));
            out.extend(self.tell_person(p));
        }
    }

    fn show_admin(&mut self, uid: &str, admin: bool, out: &mut Vec<Effect>) {
        for p in self.peers_of(uid) {
            if let Some(l) = self.live.get_mut(&p) {
                l.person.admin = admin;
            }
            out.push(tell(vec![p], &ToPlayer::You(self.you(p))));
            let bans = if admin { self.data.bans.clone() } else { Vec::new() };
            out.push(tell(vec![p], &ToPlayer::Bans(bans)));
            out.extend(self.tell_person(p));
        }
    }

    fn show_bans(&self, out: &mut Vec<Effect>) {
        out.push(tell(self.admins(), &ToPlayer::Bans(self.data.bans.clone())));
    }

    fn show_rules(&self, out: &mut Vec<Effect>) {
        out.push(tell(self.all(), &ToPlayer::Rules(self.data.rules)));
    }

    fn show_channels(&self, out: &mut Vec<Effect>) {
        out.push(tell(self.all(), &ToPlayer::Channels(self.data.channels.clone())));
    }

    /// Everything the super admin sees.
    fn json(&self, running: bool) -> serde_json::Value {
        use serde_json::json;
        let row = |who: &str| {
            let game = self.games.values().filter(|g| g.running()).find_map(|g| {
                g.players.iter().find(|p| p.uid == who).map(|p| json!({"server": g.name, "side": p.side, "group": p.group, "state": p.state}))
            });
            json!({"who": who, "muted": self.muted.contains_key(who), "game": game})
        };
        let mut people: Vec<serde_json::Value> = self
            .live
            .values()
            .map(|l| {
                let mut r = row(l.who());
                r["person"] = json!(l.person);
                r["version"] = json!(l.version);
                r["name"] = json!(l.person.name);
                r
            })
            .collect();
        for g in self.games.values().filter(|g| g.running()) {
            for p in &g.players {
                if self.peers_of(&p.uid).is_empty() {
                    let mut r = row(&p.uid);
                    r["name"] = json!(p.name);
                    people.push(r);
                }
            }
        }
        let games: Vec<serde_json::Value> = self
            .games
            .values()
            .map(|g| {
                json!({"name": g.name, "connected": g.link.is_some(), "running": g.running(), "mission": g.mission,
                       "briefing": g.briefing, "players": g.players.len(), "deadHear": g.dead_hear})
            })
            .collect();
        let d = &self.data;
        json!({
            "name": d.name, "address": d.address, "port": d.port, "password": d.password,
            "reachable": self.address(), "by_itself": self.typed_address().is_empty(), "found": self.found.public,
            "running": running, "error": self.error, "channels": d.channels, "rules": d.rules, "after": d.after,
            "admins": d.admins.iter().map(|(uid, name)| json!({"uid": uid, "name": name})).collect::<Vec<_>>(),
            "bans": d.bans, "people": people, "games": games,
            "log": self.log.iter().map(|(t, who, what)| json!({"t": t, "who": who, "what": what})).collect::<Vec<_>>(),
        })
    }
}

fn tell(to: Vec<PeerId>, msg: &ToPlayer) -> Effect {
    Effect::Send { to, data: encode(msg) }
}

fn tell_game(game: u64, msg: &ToGame) -> Effect {
    Effect::SendGame { game, data: encode(msg) }
}

fn clean_text(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().to_string()
}

fn because(reason: &str) -> String {
    let reason = clean_text(reason);
    if reason.is_empty() { reason } else { format!(": {reason}") }
}

fn kick(peers: &[PeerId], code: &str, text: &str, reason: &str, out: &mut Vec<Effect>) {
    let reason = refusal::new(code, &format!("{text}{}", because(reason)));
    out.extend(peers.iter().map(|peer| Effect::Kick { peer: *peer, reason: reason.clone() }));
}

impl Hall {
    #[must_use]
    pub fn new(mut data: Data, fingerprint: [u8; 32]) -> Self {
        data.repair();
        data.forget_strangers(now());
        let mut state = State {
            data,
            found: Found::default(),
            changed: true,
            fingerprint,
            password: None,
            live: BTreeMap::new(),
            games: BTreeMap::new(),
            links: HashMap::new(),
            passes: HashMap::new(),
            wrong: HashMap::new(),
            muted: BTreeMap::new(),
            log: VecDeque::new(),
            restart: false,
            error: String::new(),
        };
        state.set_password();
        Self(Mutex::new(state))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Nobody may use anything but what `permissions` allows them.
    #[must_use]
    pub fn first_effects(&self) -> Vec<Effect> {
        let rules = vec![ChannelRule { prefix: String::new(), allow_tx: false, allow_rx: false }];
        vec![Effect::Rules { external_id: None, rules }]
    }

    /// The voice server stopped, so everyone is gone.
    pub fn stopped(&self, error: String) {
        let mut s = self.lock();
        s.live.clear();
        s.links.clear();
        for g in s.games.values_mut() {
            (g.link, g.lost) = (None, Some(Instant::now()));
        }
        s.error = error;
    }

    pub fn started(&self) {
        self.lock().error.clear();
    }

    #[must_use]
    pub fn data(&self) -> Data {
        self.lock().data.clone()
    }

    /// What to save, if anything changed since the last call.
    #[must_use]
    pub fn unsaved(&self) -> Option<Data> {
        let mut s = self.lock();
        std::mem::take(&mut s.changed).then(|| s.data.clone())
    }

    pub fn save_later(&self) {
        self.lock().changed = true;
    }

    pub fn set_panel_port(&self, port: u16) {
        let mut s = self.lock();
        s.changed |= s.data.panel_port != port;
        s.data.panel_port = port;
    }

    /// Whether nobody typed in where players reach us.
    #[must_use]
    pub fn wants_address(&self) -> bool {
        self.lock().typed_address().is_empty()
    }

    /// What the program found out about our address. Without an answer, the last one counts.
    pub fn found(&self, new: Found) {
        let mut s = self.lock();
        let public = new.public.or(s.found.public);
        if let Some(ip) = public.filter(|_| public != s.found.public && s.typed_address().is_empty()) {
            s.note("Voice server", format!("Found this server's public IP: {ip}"));
        }
        s.found = Found { public, local: new.local };
    }

    /// Where players reach us, without the port.
    #[must_use]
    pub fn host(&self) -> String {
        let address = self.lock().address();
        address.rsplit_once(':').map_or_else(|| "?".to_string(), |(host, _)| host.to_string())
    }

    /// Whether the voice server has to restart, e.g. on another port.
    #[must_use]
    pub fn take_restart(&self) -> bool {
        std::mem::take(&mut self.lock().restart)
    }

    #[must_use]
    pub fn tick(&self) -> Vec<Effect> {
        self.lock().tick()
    }

    /// A click on the super admin's page.
    pub fn act(&self, action: &str, a: &str, b: &str) -> (Result<String, String>, Vec<Effect>) {
        self.lock().act(By::Super, action, a, b)
    }

    #[must_use]
    pub fn json(&self, running: bool) -> serde_json::Value {
        self.lock().json(running)
    }
}

impl App for Hall {
    fn login(&self, peer: PeerId, data: &[u8], binding: &[u8; 32], from: SocketAddr) -> Result<ExternalId, String> {
        let result = self.lock().login(peer, data, binding, from);
        if let Err(reason) = &result {
            tracing::info!(%from, %reason, "login refused");
        }
        result
    }
    fn joined(&self, peer: PeerId) -> Vec<Effect> {
        self.lock().joined(peer)
    }
    fn left(&self, peer: PeerId) -> Vec<Effect> {
        self.lock().left(peer)
    }
    fn message(&self, peer: PeerId, data: &[u8]) -> Vec<Effect> {
        self.lock().message(peer, data)
    }
    fn game_joined(&self, _: u64) -> Vec<Effect> {
        Vec::new()
    }
    fn game_left(&self, game: u64) -> Vec<Effect> {
        self.lock().game_left(game)
    }
    fn game_message(&self, game: u64, data: &[u8]) -> Vec<Effect> {
        self.lock().game_message(game, data)
    }
}

#[cfg(test)]
#[path = "hall_tests.rs"]
mod tests;
