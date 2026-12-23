//! The voice server only sends a voice to those who can hear it, and to all of those.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use acre2_voice_client::audio::{Renderer, StereoFrame, StreamInfo};
use acre2_voice_client::{Authority, Client, ClientEvent};
use acre2_voice_codec::FrameKind;
use acre2_voice_proto::{ChannelKey, PeerId, ServerMsg, Target, TxId};
use acre2_voice_server::{Config, Identity, Server};
use tfar_voice::plugin::render::TfarRenderer;
use tfar_voice::plugin::state::{Sending, SpeakerData};
use tfar_voice::plugin::types::VehicleDescriptor;
use tfar_voice::plugin::{Action, State, TxMeta, commands, state};
use tfar_voice::routing;

/// Tests that use the plugin's one global state take turns.
static GLOBAL: Mutex<()> = Mutex::new(());

const NEVER_ON: &str = "[]";

/// A living player at x metres, with short range and long range radios on these frequencies.
fn player(name: &str, x: f32, sw: &str, lr: &str) -> State {
    let mut st = State { in_game: true, current_data_frame: 0, ..State::default() };
    st.set_my_nick(name);
    tune(&mut st, sw, lr);
    place(&mut st, name, x);
    st
}

fn playing() -> State {
    State { in_game: true, ..State::default() }
}

fn tune(st: &mut State, sw: &str, lr: &str) {
    let list = |f: &str| if f == NEVER_ON { f.to_string() } else { format!("[\"{f}|7|0|r1\"]") };
    let (sw, lr) = (list(sw), list(lr));
    st.set_freq_infos(&["FREQ", &sw, &lr, "true", "20", "", "0", "7", "1", "1", "20"]);
}

fn place(st: &mut State, name: &str, x: f32) {
    let frame = st.current_data_frame;
    let c = st.client_mut(name);
    c.position = [x, 0.0, 10.0];
    c.last_position_update = Instant::now();
    c.data_frame = frame;
}

fn keys(channels: &BTreeSet<String>) -> Vec<ChannelKey> {
    channels.iter().map(|c| ChannelKey::new(c.as_str()).unwrap()).collect()
}

struct Listener {
    name: &'static str,
    st: State,
    channels: BTreeSet<String>,
    client: Client,
    rx: tokio::sync::mpsc::Receiver<ClientEvent>,
}

impl Listener {
    /// What the background tick does ten times a second.
    fn tick(&mut self) {
        self.channels = routing::channels(&self.st, &self.channels);
        self.client.set_subscriptions(keys(&self.channels)).unwrap();
    }
    async fn started(&mut self) -> bool {
        let mut started = false;
        while let Ok(Some(e)) = tokio::time::timeout(Duration::from_millis(50), self.rx.recv()).await {
            started |= matches!(e, ClientEvent::Message(ServerMsg::TransmissionStarted { .. }));
        }
        started
    }
}

/// The speaker talks (on a frequency, with a tangent held): who gets the voice?
async fn reached(speaker: &Client, all: &mut [Listener], freq: Option<&str>) -> Vec<&'static str> {
    for l in all.iter_mut() {
        l.tick();
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    for l in all.iter_mut() {
        while l.rx.try_recv().is_ok() {}
    }
    speaker.start_transmission(TxId(0), routing::targets(&playing(), speaker.external_id(), freq), vec![]).unwrap();
    let mut out = Vec::new();
    for l in all.iter_mut() {
        if l.started().await {
            out.push(l.name);
        }
    }
    speaker.stop_transmission(TxId(0)).unwrap();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn short_range_long_range_and_retuning() {
    let identity = Identity::generate().unwrap();
    let mut config = Config::new("secret-for-tests");
    config.bind = SocketAddr::from(([127, 0, 0, 1], 0));
    let server = Server::start(config, &identity).unwrap();
    let addr = format!("127.0.0.1:{}", server.local_addr().unwrap().port());
    let (auth, _ev) = Authority::connect(&addr, Some(identity.fingerprint()), "secret-for-tests").await.unwrap();
    let join = async |uid: &str| {
        let token = auth.issue_token(uid.to_string()).await.unwrap().token;
        Client::connect(&addr, identity.fingerprint(), token).await.unwrap()
    };
    let (speaker, _srx) = join("speaker").await;
    let mut all = Vec::new();
    for (name, x, sw, lr) in [
        ("near", 30.0, NEVER_ON, NEVER_ON),
        ("sr", 3000.0, "43.1", NEVER_ON),
        ("lr", 4000.0, "99", "50"),
        ("other", 3000.0, "44", "51"),
        ("loudspeaker", 3000.0, NEVER_ON, NEVER_ON),
    ] {
        let (client, rx) = join(name).await;
        let mut st = player(name, x, sw, lr);
        place(&mut st, "Speaker", 0.0);
        st.peers.insert(speaker.peer_id(), "Speaker".into());
        st.uids.insert(speaker.peer_id(), "speaker".into());
        all.push(Listener { name, st, channels: BTreeSet::new(), client, rx });
    }
    // A radio on loudspeaker lies next to this one.
    let radio = SpeakerData {
        radio_id: "r".into(),
        owner: None,
        pos: [3001.0, 0.0, 10.0],
        volume: 7,
        vehicle: VehicleDescriptor::none(),
        wave_z: 1.0,
    };
    all[4].st.speakers = vec![("43.1".into(), radio)];

    assert_eq!(reached(&speaker, &mut all, None).await, ["near"], "just talking");
    assert_eq!(reached(&speaker, &mut all, Some("43.1")).await, ["near", "sr", "loudspeaker"], "short range");
    assert_eq!(reached(&speaker, &mut all, Some("50")).await, ["near", "lr"], "long range");
    assert_eq!(reached(&speaker, &mut all, Some("77")).await, ["near"], "nobody is on this one");

    // Everyone changes frequency in the middle of the mission.
    tune(&mut all[1].st, "45", NEVER_ON);
    tune(&mut all[2].st, "99", "52");
    tune(&mut all[3].st, "43.1", "50");
    assert_eq!(reached(&speaker, &mut all, Some("43.1")).await, ["near", "other", "loudspeaker"]);
    assert_eq!(reached(&speaker, &mut all, Some("45")).await, ["near", "sr"]);
    assert_eq!(reached(&speaker, &mut all, Some("50")).await, ["near", "other"]);
    assert_eq!(reached(&speaker, &mut all, Some("52")).await, ["near", "lr"]);

    // Tuning in while the other one is already talking.
    for l in &mut all {
        while l.rx.try_recv().is_ok() {}
    }
    speaker.start_transmission(TxId(0), routing::targets(&playing(), "speaker", Some("60")), vec![]).unwrap();
    assert!(!all[1].started().await);
    tune(&mut all[1].st, "60", NEVER_ON);
    all[1].tick();
    assert!(all[1].started().await, "picks up the running message");
    speaker.stop_transmission(TxId(0)).unwrap();

    // The same frequency on another Arma server of the same voice server.
    let elsewhere = State { in_game: true, game: 2, ..State::default() };
    assert_ne!(routing::targets(&elsewhere, "speaker", Some("43.1")), routing::targets(&playing(), "speaker", Some("43.1")));

    // Walking up, dying, and the briefing.
    place(&mut all[3].st, "Speaker", 2900.0);
    assert!(reached(&speaker, &mut all, None).await.contains(&"other"), "in range");
    all[3].st.alive = false;
    assert!(!reached(&speaker, &mut all, None).await.contains(&"other"), "the dead don't get the living");
    for l in &mut all {
        l.st.in_game = false;
    }
    assert!(reached(&speaker, &mut all, None).await.is_empty(), "lobby");
    all[2].st.briefing = Some((["speaker".to_string()].into(), Instant::now()));
    all[3].st.briefing = Some((["someone else".to_string()].into(), Instant::now()));
    assert_eq!(reached(&speaker, &mut all, None).await, ["lr"], "own side in the briefing");
    server.shutdown().await;
}

#[test]
fn the_tangent_picks_the_frequency() {
    let _turn = GLOBAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *state() = State::default();
    let radio = |acts: Vec<Action>| -> Vec<Option<String>> {
        acts.into_iter().filter_map(|a| if let Action::Radio(f) = a { Some(f) } else { None }).collect()
    };
    let send = |cmd: &str| radio(commands::call(cmd).1);
    let tick = || {
        let mut acts = Vec::new();
        commands::tick(&mut acts);
        radio(acts)
    };
    send("FREQ\t[\"43.1|7|0|r1\"]\t[\"50|7|0|r2\"]\ttrue\t20\tMe\t0\t7\t1\t1\t20~");
    send("POS\tMe\t[0,0,10]\t[0,1,0]\ttrue\ttrue\ttrue\tfalse\tno\t0\t1\t0\tfalse\tfalse~");
    assert_eq!(send("TANGENT\tPRESSED\t43.1\t5000\tdigital~"), [Some("43.1".into())]);
    // TFAR ends the message and starts a new one when the channel changes with the key held.
    assert_eq!(send("TANGENT\tRELEASED\t43.1\t5000\tdigital~"), []);
    assert_eq!(send("TANGENT\tPRESSED\t44\t5000\tdigital~"), [None, Some("44".into())]);
    assert_eq!(send("TANGENT\tRELEASED\t44\t5000\tdigital~"), []);
    assert_eq!(tick(), [None], "after the release delay");
    assert_eq!(send("TANGENT_LR\tPRESSED\t50\t20000\tdigital_lr~"), [Some("50".into())]);
    assert_eq!(send("MISSIONEND~"), [None], "a held key doesn't outlive the mission");
}

struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len() as u64) as usize]
    }
}

/// Whatever the renderer makes audible has to be sent to us.
#[test]
fn nobody_who_can_be_heard_is_left_out() {
    let _turn = GLOBAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut r = Random(1);
    let freqs = ["43.1", "44", "50", NEVER_ON];
    let (mut heard, mut by_radio, mut sent) = (0, 0, 0);
    const CASES: u32 = 20_000;
    for case in 0..CASES {
        let (sw, lr) = (r.pick(&freqs), r.pick(&freqs));
        let mut st = player("Me", 0.0, sw, lr);
        st.alive = r.chance(80);
        st.settings.full_duplex = r.chance(50);
        st.settings.disable_automatic_mute = r.chance(5);
        st.settings.spectator_not_hear_enemies = r.chance(50);
        st.settings.spectator_can_hear_friendlies = r.chance(50);
        let far = r.chance(50);
        place(&mut st, "Speaker", if far { 500.0 + r.below(5000) as f32 } else { r.below(90) as f32 });
        let vehicles = ["no", "tank", "truck"];
        for name in ["Me", "Speaker"] {
            let (spectating, vehicle, slot) = (r.chance(20), r.pick(&vehicles), r.below(3) as i32 - 1);
            let c = st.client_mut(name);
            c.is_spectating = spectating;
            c.vehicle = VehicleDescriptor { name: vehicle.into(), isolation: 0.3, intercom_slot: slot };
            (c.can_use_sw, c.can_use_lr) = (true, true);
        }
        let tangent = [Sending::None, Sending::Sw, Sending::Lr][r.below(3) as usize];
        let on = r.pick(&freqs[..3]);
        let c = st.client_mut("Speaker");
        c.is_enemy = r.chance(50);
        c.voice_volume = [5, 20, 60][r.below(3) as usize];
        c.tangent_over = tangent;
        if tangent != Sending::None {
            c.range = 5000;
            c.current_tx_freq = on.into();
            c.current_tx_subtype = if tangent == Sending::Lr { "digital_lr" } else { "digital" }.into();
        }
        if r.chance(20) {
            let data = SpeakerData {
                radio_id: "r".into(),
                owner: None,
                pos: [3.0, 0.0, 10.0],
                volume: 7,
                vehicle: VehicleDescriptor::none(),
                wave_z: 1.0,
            };
            st.speakers = vec![(r.pick(&freqs[..3]).into(), data)];
        }
        st.peers.insert(PeerId(7), "Speaker".into());
        st.uids.insert(PeerId(7), "speaker".into());

        let channels = keys(&routing::channels(&st, &BTreeSet::new()));
        let gets_it = routing::targets(&playing(), "speaker", (tangent != Sending::None).then_some(on))
            .iter()
            .any(|t| matches!(t, Target::Channel(k) if channels.contains(k)));
        *state() = st;
        let info = StreamInfo {
            speaker: PeerId(7),
            speaker_external_id: "speaker".into(),
            tx: TxId(0),
            matched: vec![],
            metadata: TxMeta { nick: "Speaker".into(), volume: 20 }.encode(),
        };
        // The radio effects are silent for the first two frames.
        let mut renderer = TfarRenderer::new();
        let mut out = StereoFrame::new(960);
        for f in 0..4 {
            let mut mono: Vec<f32> = (0..960).map(|i| ((f * 960 + i) as f32 * 0.05).sin() * 0.5).collect();
            renderer.render(&info, FrameKind::Audio, &mut mono, &mut out);
        }
        let audible = out.left.iter().chain(&out.right).any(|s| s.abs() > 1e-6);
        assert!(gets_it || !audible, "case {case}: audible, but not sent: {:?}", state());
        heard += u32::from(audible);
        by_radio += u32::from(audible && far && tangent != Sending::None);
        sent += u32::from(gets_it);
    }
    println!("{CASES} situations: {heard} audible ({by_radio} of them far away by radio), {sent} sent");
    assert!(by_radio > CASES / 50, "also over the radio");
    assert!(heard > CASES / 10, "the test has to contain audible cases");
    assert!(sent < CASES * 8 / 10, "and leave some out");
}
