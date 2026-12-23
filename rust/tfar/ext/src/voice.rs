//! Player side: the voice connection, the microphone, and wiring the plugin port to it. The
//! connection stays the same in the channels, in a briefing and in a mission.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use acre2_voice_client::audio::{
    ActivationConfig, AgcConfig, DIRECT_TX, DeviceList, MicMonitor, NoiseConfig, Outgoing, SessionConfig, SessionEvent,
    VoiceSession, list_devices,
};
use acre2_voice_client::{Client, ConnectionStats, Error, LoginContext};
use acre2_voice_codec::VoiceQuality;
use acre2_voice_proto::{ChannelKey, PeerId, ServerMsg};
use tfar_voice_link::{ToServer, channel_key, encode};

use crate::plugin::{self, Action, Broadcast, Place, TxMeta, commands};
use crate::{devices, routing, runtime};

/// TFAR's normal voice, for the channels.
const CHANNEL_VOLUME: i32 = 20;

/// Whoever uses this module. Called from its threads: don't block for long.
pub trait Listener: Send + Sync + 'static {
    fn connected(&self, server: [u8; 32]);
    fn failed(&self, error: Error);
    fn closed(&self, reason: String);
    /// From the voice server's application.
    fn message(&self, data: Vec<u8>);
    /// Someone started or stopped talking to us; None: we did.
    fn talking(&self, who: Option<u32>, on: bool);
    /// We went into a briefing or mission, or came back from it (`ended`: it is over).
    fn playing(&self, on: bool, ended: bool);
}

static LISTENER: OnceLock<Box<dyn Listener>> = OnceLock::new();

/// Once, before anything else.
pub fn set_listener(listener: Box<dyn Listener>) {
    let _ = LISTENER.set(listener);
}

fn report(f: impl FnOnce(&dyn Listener)) {
    if let Some(l) = LISTENER.get() {
        f(l.as_ref());
    }
}

/// Settings of the microphone and the headphones.
#[derive(Debug, Clone, PartialEq)]
pub struct Audio {
    pub activation: ActivationConfig,
    pub noise: NoiseConfig,
    pub agc: AgcConfig,
    /// None: whatever Windows uses.
    pub input: Option<String>,
    pub output: Option<String>,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            activation: ActivationConfig::default(),
            noise: NoiseConfig::ON,
            agc: AgcConfig::default(),
            input: None,
            output: None,
        }
    }
}

struct State {
    session: Option<Arc<VoiceSession>>,
    connecting: bool,
    generation: u64,
    audio: Audio,
    quality: VoiceQuality,
    /// The push-to-talk key is held.
    ptt: bool,
    /// TFAR holds the microphone open for a radio.
    forced: bool,
    muted: bool,
    /// Our name in the channels.
    name: String,
    /// Our name and voice volume in the game.
    identity: Option<(String, i32)>,
    radio: Option<String>,
    monitor: Option<MicMonitor>,
    last_stats: Option<(Instant, ConnectionStats)>,
    /// What we are subscribed to on the voice server.
    channels: BTreeSet<String>,
    devices: devices::Watch,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        session: None,
        connecting: false,
        generation: 0,
        audio: Audio::default(),
        quality: VoiceQuality::default(),
        ptt: false,
        forced: false,
        muted: false,
        name: String::new(),
        identity: None,
        radio: None,
        monitor: None,
        last_stats: None,
        channels: BTreeSet::new(),
        devices: devices::Watch::default(),
    })
});

/// Lock order: this one before the plugin's.
fn st() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl State {
    /// Who our voice goes to and what comes with it.
    fn set_direct(&self) {
        let Some(s) = &self.session else { return };
        let p = plugin::state();
        let who = match p.place() {
            Place::Channel => Some((self.name.clone(), CHANNEL_VOLUME)),
            Place::Briefing | Place::Mission => self.identity.clone(),
        };
        let targets = routing::targets(&p, s.client().external_id(), self.radio.as_deref());
        drop(p);
        let direct = who.filter(|_| !targets.is_empty());
        let direct = direct.map(|(nick, volume)| Outgoing { targets, metadata: TxMeta { nick, volume }.encode() });
        s.transmitter().set_direct(direct);
    }

    /// Tells the voice server whose voice we need, when that changed.
    fn set_channels(&mut self, channels: BTreeSet<String>) {
        let Some(s) = &self.session else { return };
        if channels != self.channels {
            let keys = channels.iter().filter_map(|c| ChannelKey::new(c.as_str()).ok()).collect();
            if s.client().set_subscriptions(keys).is_ok() {
                self.channels = channels;
            }
        }
    }

    fn apply(&mut self) {
        let Some(s) = &self.session else { return };
        {
            let mut t = s.transmitter();
            t.set_exclusive(false);
            t.set_activation(self.audio.activation);
            t.set_noise(self.audio.noise);
            t.set_agc(self.audio.agc);
            let _ = t.set_quality(self.quality);
            t.set_direct_ptt(self.ptt || self.forced);
            t.set_muted(self.muted);
            t.set_loopback(DIRECT_TX, true);
        }
        self.set_direct();
    }

    fn take_session(&mut self) -> Option<Arc<VoiceSession>> {
        self.generation += 1;
        self.connecting = false;
        self.channels.clear();
        plugin::PLUGIN.my_peer.store(0, std::sync::atomic::Ordering::Relaxed);
        self.session.take()
    }
}

/// Sends something to the voice server's application. False if we aren't connected.
pub fn tell(msg: &ToServer) -> bool {
    let session = st().session.clone();
    session.is_some_and(|s| s.client().app(encode(msg)).is_ok())
}

/// Runs the plugin's actions on the network side. Never call with the plugin state locked.
pub fn apply(actions: Vec<Action>) {
    for a in actions {
        match a {
            Action::Broadcast(Broadcast::Presence { nick, volume }) => {
                tell(&ToServer::Presence { nick, volume });
            }
            Action::Broadcast(b) => {
                tell(&ToServer::Game(b.encode()));
            }
            Action::ForceVoice(on) => {
                let mut s = st();
                s.forced = on;
                if let Some(sess) = &s.session {
                    sess.transmitter().set_direct_ptt(s.ptt || on);
                }
            }
            Action::Identity { nick, volume } => {
                let mut s = st();
                s.identity = Some((nick, volume));
                s.set_direct();
            }
            Action::Radio(freq) => {
                let mut s = st();
                s.radio = freq;
                s.set_direct();
            }
        }
    }
}

fn update_channels() {
    let current = st().channels.clone();
    let wanted = routing::channels(&plugin::state(), &current);
    st().set_channels(wanted);
}

/// Opens the devices again if they need it. On a thread of its own: that takes a while.
fn watch_devices() {
    let session = {
        let mut s = st();
        let (input, output) = (s.audio.input.clone(), s.audio.output.clone());
        if s.session.is_none() || !s.devices.due(input.as_deref(), output.as_deref(), Instant::now()) {
            return;
        }
        s.session.clone()
    };
    std::thread::spawn(move || {
        let list = list_devices();
        let mut s = st();
        let (input, output) = (s.audio.input.clone(), s.audio.output.clone());
        let plan = s.devices.plan(&list, input.as_deref(), output.as_deref(), Instant::now());
        drop(s);
        if let (Some((chosen_in, chosen_out)), Some(session)) = (plan, session) {
            tracing::info!("opening the audio devices again");
            session.set_devices(input.filter(|_| chosen_in), output.filter(|_| chosen_out));
        }
        st().devices.done(Instant::now());
    });
}

/// The background tick: delayed tangent releases, game timeout, where we are, routing.
pub fn start_ticker() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::Builder::new()
            .name("tfar-voice-tick".into())
            .spawn(|| {
                let (mut place, mut playing) = (Place::Channel, false);
                let mut last_channels = Instant::now();
                loop {
                    std::thread::sleep(Duration::from_millis(10));
                    let mut actions = Vec::new();
                    commands::tick(&mut actions);
                    apply(actions);

                    let (now, plays, ended) = {
                        let p = plugin::state();
                        (p.place(), p.playing(), p.mission_ended)
                    };
                    let moved = now != place;
                    if moved {
                        tracing::info!(from = ?place, to = ?now, "voice follows");
                        place = now;
                        st().set_direct();
                    }
                    if plays != playing {
                        playing = plays;
                        report(|l| l.playing(playing, ended));
                    }
                    if moved || last_channels.elapsed() > Duration::from_millis(100) {
                        last_channels = Instant::now();
                        update_channels();
                        watch_devices();
                    }
                }
            })
            .expect("spawning tick thread");
    });
}

/// Connects to a voice server instead of the one before. The listener hears how it went.
pub fn connect(
    address: String,
    fingerprint: Option<[u8; 32]>,
    login: impl FnOnce(LoginContext) -> Vec<u8> + Send + 'static,
) {
    let (old, generation, config) = {
        let mut s = st();
        let old = s.take_session();
        s.connecting = true;
        let config = SessionConfig {
            activation: s.audio.activation,
            input_device: s.audio.input.clone(),
            output_device: s.audio.output.clone(),
            ..SessionConfig::default()
        };
        (old, s.generation, config)
    };
    drop(old);
    start_ticker();
    runtime::get().spawn(async move {
        let result = async {
            let (client, events) = Client::login(&address, fingerprint, login).await?;
            let (peer, server) = (client.peer_id(), client.fingerprint());
            let renderer = Box::new(plugin::render::TfarRenderer::new());
            let (session, events) =
                VoiceSession::start(client, events, config, renderer).map_err(|e| Error::Protocol(e.to_string()))?;
            Ok::<_, Error>((peer, server, session, events))
        }
        .await;
        let mut s = st();
        if s.generation != generation {
            return;
        }
        s.connecting = false;
        match result {
            Ok((peer, server, session, events)) => {
                tracing::info!(%peer, %address, "connected to voice server");
                let presence = {
                    // Peer ids are per voice server.
                    let mut p = plugin::state();
                    p.uids.clear();
                    p.peers.clear();
                    (!p.my_nick.is_empty()).then(|| (p.my_nick.clone(), p.my_voice_volume))
                };
                plugin::PLUGIN.my_peer.store(peer.0, std::sync::atomic::Ordering::Relaxed);
                s.session = Some(Arc::new(session));
                s.last_stats = None;
                s.devices = devices::Watch::default();
                s.apply();
                drop(s);
                if let Some((nick, volume)) = presence {
                    tell(&ToServer::Presence { nick, volume });
                }
                report(|l| l.connected(server));
                std::thread::Builder::new()
                    .name("tfar-voice-events".into())
                    .spawn(move || pump(&events, generation))
                    .expect("spawning event thread");
            }
            Err(e) => {
                tracing::warn!(error = %e, %address, "could not connect to voice server");
                drop(s);
                report(|l| l.failed(e));
            }
        }
    });
}

pub fn disconnect() {
    let old = st().take_session();
    drop(old);
}

fn pump(events: &std::sync::mpsc::Receiver<SessionEvent>, generation: u64) {
    for ev in events {
        if st().generation != generation {
            return;
        }
        let me = plugin::my_peer();
        match ev {
            SessionEvent::Server(ServerMsg::TransmissionStarted { speaker, metadata, .. }) => {
                if Some(speaker) != me {
                    if plugin::state().in_game {
                        commands::remote_talk(speaker, TxMeta::decode(&metadata), true);
                    }
                    report(|l| l.talking(Some(speaker.0), true));
                }
            }
            SessionEvent::Server(ServerMsg::TransmissionEnded { speaker, .. }) => {
                if Some(speaker) != me {
                    commands::remote_talk(speaker, None, false);
                    report(|l| l.talking(Some(speaker.0), false));
                }
            }
            SessionEvent::Server(ServerMsg::App { data }) => report(|l| l.message(data)),
            SessionEvent::Server(ServerMsg::Error { message }) => {
                tracing::debug!(%message, "voice server refused a request");
            }
            SessionEvent::Server(_) => {}
            SessionEvent::Transmitting { tx, active } => {
                if tx == DIRECT_TX {
                    commands::local_talk(active);
                    report(|l| l.talking(None, active));
                }
            }
            SessionEvent::Device(d) => {
                tracing::info!(?d, "audio device");
                st().devices.event(&d, Instant::now());
            }
            SessionEvent::Closed { reason } => {
                let old = st().take_session();
                drop(old);
                commands::local_talk(false);
                tracing::info!(%reason, "disconnected from voice server");
                report(|l| l.closed(reason));
                return;
            }
        }
    }
}

// ---- what the voice server's application says ---------------------------------------------------

/// Another player on our Arma server.
pub fn met(peer: u32, uid: String, nick: String, volume: i32) {
    plugin::state().uids.insert(PeerId(peer), uid);
    commands::remote(PeerId(peer), Broadcast::Presence { nick, volume });
}

/// A message from the game of another player on our Arma server.
pub fn from_fellow(peer: u32, data: &[u8]) {
    if let Some(b) = Broadcast::decode(data) {
        commands::remote(PeerId(peer), b);
    }
}

pub fn gone(peer: u32) {
    commands::peer_gone(PeerId(peer));
}

/// The Arma server we play on.
pub fn set_game(game: Option<u64>) {
    let changed = {
        let mut p = plugin::state();
        let new = game.unwrap_or(0);
        let changed = p.game != new;
        if changed {
            p.uids.clear();
        }
        p.game = new;
        changed
    };
    if changed {
        st().set_direct();
        update_channels();
    }
}

pub fn set_channel(id: Option<u32>) {
    plugin::state().channel = id.map(channel_key);
    st().set_direct();
    update_channels();
}

pub fn set_channels_only(on: bool) {
    plugin::state().channels_only = on;
}

/// How loud others are in the channels, 1 is normal.
pub fn set_channel_volume(volume: f32) {
    plugin::state().channel_volume = volume.clamp(0.0, 2.0);
}

// ---- settings and state -------------------------------------------------------------------------

#[must_use]
pub fn is_connected() -> bool {
    st().session.is_some()
}

#[must_use]
pub fn is_connecting() -> bool {
    st().connecting
}

/// Our name in the channels.
pub fn set_name(name: &str) {
    let mut s = st();
    s.name = name.into();
    s.set_direct();
}

pub fn set_audio(audio: Audio) {
    let mut s = st();
    let devices = (s.audio.input != audio.input) || (s.audio.output != audio.output);
    let monitor = (s.audio.input != audio.input || s.audio.noise != audio.noise).then(|| s.monitor.take()).flatten();
    s.audio = audio;
    let session = s.session.clone();
    if let Some(sess) = &session {
        let mut t = sess.transmitter();
        t.set_activation(s.audio.activation);
        t.set_noise(s.audio.noise);
        t.set_agc(s.audio.agc);
    }
    let (input, output) = (s.audio.input.clone(), s.audio.output.clone());
    drop(s);
    if monitor.is_some() {
        drop(monitor);
        listen_to_microphone(true);
    }
    if devices && let Some(sess) = session {
        sess.set_devices(input, output);
    }
}

pub fn set_quality(preset: u8) {
    let Some(quality) = VoiceQuality::from_index(preset) else { return };
    let mut s = st();
    s.quality = quality;
    if let Some(sess) = &s.session {
        let _ = sess.transmitter().set_quality(quality);
    }
}

/// The push-to-talk key.
pub fn push_to_talk(pressed: bool) {
    let mut s = st();
    s.ptt = pressed;
    if let Some(sess) = &s.session {
        sess.transmitter().set_direct_ptt(pressed || s.forced);
    }
}

pub fn mute(muted: bool) {
    let mut s = st();
    s.muted = muted;
    if let Some(sess) = &s.session {
        sess.transmitter().set_muted(muted);
    }
}

#[must_use]
pub fn audio_devices() -> DeviceList {
    list_devices()
}

/// Level of the microphone in dBFS.
#[must_use]
pub fn level() -> f32 {
    let s = st();
    match (&s.session, &s.monitor) {
        (Some(sess), _) => sess.mic_level_db(),
        (None, Some(m)) => m.level_db(),
        _ => -100.0,
    }
}

/// Lets `level` work while we aren't connected.
pub fn listen_to_microphone(on: bool) {
    let mut s = st();
    if on && s.session.is_none() {
        if s.monitor.is_none() {
            let (input, noise) = (s.audio.input.clone(), s.audio.noise);
            s.monitor = Some(MicMonitor::start(input, Arc::new(|_| {}), noise));
        }
    } else {
        let old = s.monitor.take();
        drop(s);
        drop(old);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub rtt_ms: f64,
    pub loss_out: f64,
    pub loss_in: f64,
    pub kbit_in: f64,
    pub kbit_out: f64,
}

/// How good the connection is, since the last call.
#[must_use]
pub fn stats() -> Option<Stats> {
    let mut s = st();
    let session = s.session.clone()?;
    let (now, c) = (Instant::now(), session.client().stats());
    let kbit = |new: u64, old: u64, secs: f64| new.saturating_sub(old) as f64 * 8.0 / 1000.0 / secs;
    let (kbit_in, kbit_out) = s.last_stats.map_or((0.0, 0.0), |(then, old)| {
        let secs = now.duration_since(then).as_secs_f64().max(0.001);
        (kbit(c.rx_bytes, old.rx_bytes, secs), kbit(c.tx_bytes, old.tx_bytes, secs))
    });
    s.last_stats = Some((now, c));
    drop(s);
    let loss_out = if c.sent_packets == 0 { 0.0 } else { c.lost_packets as f64 / c.sent_packets as f64 * 100.0 };
    let loss_in = session.mixer().totals().loss() * 100.0;
    Some(Stats { rtt_ms: c.rtt.as_secs_f64() * 1000.0, loss_out, loss_in, kbit_in, kbit_out })
}
