//! A whole evening with the player's program: the channels, a briefing, a mission, and back, on
//! real voice servers. What Arma would say comes from here, and so does the other player.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use acre2_voice_client::audio::fake;
use acre2_voice_client::{Authority, AuthorityEvent, Client, ClientEvent, parse_fingerprint};
use acre2_voice_codec::{EncoderConfig, VoiceEncoder};
use acre2_voice_proto::{ChannelKey, ServerMsg, Target, TxId};
use serde_json::Value;
use tfar_voice_app::engine::Engine;
use tfar_voice_app::settings::Folder;
use tfar_voice_link::files::Announcement;
use tfar_voice_link::login::{Identity, Login, password_key, password_proof};
use tfar_voice_link::{FromGame, ToGame, ToPlayer, ToServer, channel_key, decode, encode};
use tfar_voice_server::run::Program;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const ANNA: &str = "76561190000000001";
const BEN: &str = "76561190000000002";
const WAIT: Duration = Duration::from_secs(8);

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The voice server program.
struct VoiceServer {
    program: Arc<Program>,
    stop: watch::Sender<bool>,
    running: JoinHandle<()>,
    port: u16,
}

impl VoiceServer {
    async fn start(folder: PathBuf, port: u16, name: &str, password: &str) -> Self {
        let program = Program::load(folder, "127.0.0.1".parse().unwrap()).unwrap();
        for (what, a, b) in [("network", "127.0.0.1", port.to_string().as_str()), ("name", name, ""), ("password", password, "")] {
            program.hall().act(what, a, b).0.unwrap();
        }
        let (stop, stopped) = watch::channel(false);
        let running = tokio::spawn(program.clone().run(stopped));
        while Announcement::find(port).is_none() {
            sleep(Duration::from_millis(10)).await;
        }
        Self { program, stop, running, port }
    }
    async fn stop(self) {
        let _ = self.stop.send(true);
        self.running.await.unwrap();
    }
    fn click(&self, action: &str, a: &str, b: &str) {
        // Through the page's way, so that it reaches the players.
        use tfar_voice_link::web::Site;
        let words = [action, a, b].map(str::to_string);
        self.program.panel().run(&words).unwrap();
    }
    /// An Arma server of this voice server.
    async fn arma(&self, id: u64) -> Arma {
        let a = Announcement::find(self.port).unwrap();
        let at = format!("127.0.0.1:{}", self.port);
        let (link, news) = Authority::connect(&at, parse_fingerprint(&a.fingerprint), &a.secret).await.unwrap();
        link.app(encode(&FromGame::Hello { id, name: format!("Arma {id}"), address: String::new() })).unwrap();
        Arma { link, news }
    }
}

struct Arma {
    link: Authority,
    news: mpsc::Receiver<AuthorityEvent>,
}

impl Arma {
    /// (pass, address, fingerprint)
    async fn pass(&mut self, uid: &str) -> (String, String, String) {
        self.link.app(encode(&FromGame::Pass { uid: uid.into() })).unwrap();
        loop {
            if let AuthorityEvent::App { data } = timeout(WAIT, self.news.recv()).await.unwrap().unwrap()
                && let ToGame::Pass { pass, address, fingerprint, .. } = decode(&data).unwrap()
            {
                return (pass, address, fingerprint);
            }
        }
    }
    /// What our addon does when a mission starts: ask, and hand the pass to the program.
    async fn vouch(&mut self, anna: &Arc<Engine>) {
        anna.game_says(&format!("TFV\tjoin\t{ANNA}\t{}~", env!("CARGO_PKG_VERSION")));
        assert!(anna.game_says("TFV\tpoll").contains(",true,true,"), "it needs a pass for every mission");
        let (pass, address, fingerprint) = self.pass(ANNA).await;
        anna.game_says(&format!("TFV\tpass\t{ANNA}\t{address}\t{fingerprint}\t{pass}~"));
    }
}

/// The other player: talks and listens where we tell him.
struct Ben {
    client: Client,
    events: mpsc::Receiver<ClientEvent>,
    seq: u16,
}

impl Ben {
    async fn enter(port: u16, id: &Identity, password: &str, pass: Option<String>) -> Self {
        let (client, events) = Client::login(&format!("127.0.0.1:{port}"), None, |c| {
            let login = Login {
                version: "2".into(),
                name: "Ben".into(),
                key: [0; 32],
                signature: Vec::new(),
                password: Some(password_proof(&password_key(password, &c.fingerprint), &c.binding)),
                pass,
                channel: None,
            };
            encode(&id.sign(login, &c.binding))
        })
        .await
        .unwrap();
        Self { client, events, seq: 0 }
    }
    fn listen(&self, keys: &[&str]) {
        self.client.set_subscriptions(keys.iter().map(|k| ChannelKey::new(*k).unwrap()).collect()).unwrap();
    }
    /// Whether voice arrives while Anna holds the push-to-talk key.
    async fn hears_anna(&mut self) -> bool {
        sleep(Duration::from_millis(250)).await;
        while self.events.try_recv().is_ok() {}
        tfar_voice::voice::push_to_talk(true);
        sleep(Duration::from_millis(400)).await;
        tfar_voice::voice::push_to_talk(false);
        sleep(Duration::from_millis(100)).await;
        let mut frames = 0;
        while let Ok(e) = self.events.try_recv() {
            frames += u32::from(matches!(e, ClientEvent::Voice(_)));
        }
        assert!(frames == 0 || frames > 10, "{frames} frames: something is lost");
        frames > 0
    }
    /// Talks for half a second. Returns how loud it is in Anna's headphones.
    async fn talks(&mut self, keys: &[&str]) -> f32 {
        sleep(Duration::from_millis(250)).await;
        let targets = keys.iter().map(|k| Target::Channel(ChannelKey::new(*k).unwrap())).collect();
        self.client.start_transmission(TxId(0), targets, tfar_voice::plugin::TxMeta { nick: "Ben".into(), volume: 20 }.encode()).unwrap();
        sleep(Duration::from_millis(60)).await;
        let config = EncoderConfig::default();
        let mut encoder = VoiceEncoder::new(config).unwrap();
        let mut phase = 0.0f32;
        let mut loudest = f32::MIN;
        let every = Duration::from_millis(u64::from(config.frame_samples() as u32 * 1000 / 48_000));
        let mut clock = tokio::time::interval(every);
        for _ in 0..(600 / every.as_millis()) {
            clock.tick().await;
            let frame: Vec<f32> = (0..config.frame_samples())
                .map(|_| {
                    phase = (phase + 300.0 / 48_000.0).fract();
                    (phase * std::f32::consts::TAU).sin() * 0.4
                })
                .collect();
            self.client.send_voice(TxId(0), self.seq, 0, encoder.encode(&frame).unwrap()).unwrap();
            self.seq += 1;
            loudest = loudest.max(fake::heard_db());
        }
        self.client.stop_transmission(TxId(0)).unwrap();
        sleep(Duration::from_millis(300)).await;
        loudest
    }
    async fn told(&mut self, what: impl Fn(&ToPlayer) -> bool) {
        loop {
            if let ClientEvent::Message(ServerMsg::App { data }) = timeout(WAIT, self.events.recv()).await.unwrap().unwrap()
                && what(&decode(&data).unwrap())
            {
                return;
            }
        }
    }
}

async fn until(anna: &Arc<Engine>, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let end = tokio::time::Instant::now() + WAIT;
    loop {
        let j = anna.json();
        if ok(&j) {
            return j;
        }
        assert!(tokio::time::Instant::now() < end, "{what}: {j:#}");
        sleep(Duration::from_millis(20)).await;
    }
}

fn state(j: &Value) -> (&str, &str) {
    (j["link"]["state"].as_str().unwrap(), j["link"]["code"].as_str().unwrap())
}

const LOUD: f32 = -30.0;
const QUIET: f32 = -80.0;

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)]
async fn a_whole_evening() {
    let dir = std::env::temp_dir().join(format!("tfar_voice_evening_{}", std::process::id()));
    // SAFETY: nothing else reads the environment yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("PROGRAMDATA", &dir);
    }
    let server = VoiceServer::start(dir.join("one"), free_port(), "Sunday", "geheim").await;
    let anna = Engine::load(Folder(dir.join("anna"))).unwrap();
    let click = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(ToString::to_string).collect();
        anna.click(&words).unwrap()
    };
    click(&["name", "Anna"]);
    for (what, value) in [("input", fake::TONE), ("output", fake::METER), ("push_to_talk", "true"), ("noise", "false"), ("gain", "false")] {
        click(&["set", what, value]);
    }
    anna.start();
    assert_eq!(state(&anna.json()), ("off", ""));

    // ---- before the game: the password, and a channel
    let address = format!("127.0.0.1:{}", server.port);
    click(&["add", &address]);
    until(&anna, "it asks for the password", |j| state(j) == ("stopped", "needs-password")).await;
    click(&["password", "falsch"]);
    until(&anna, "and again", |j| state(j) == ("stopped", "wrong-password")).await;
    click(&["password", "geheim"]);
    let j = until(&anna, "in", |j| j["people"][0]["name"] == "Anna").await;
    assert_eq!((j["servers"].as_array().unwrap().len(), j["servers"][0]["name"].as_str()), (1, Some("Sunday")));
    let saved = std::fs::read_to_string(dir.join("anna/settings.json")).unwrap_or_default();
    assert!(!saved.contains("geheim"), "the password itself is never written down");

    let ben_id = Identity::generate().0;
    let mut ben = Ben::enter(server.port, &ben_id, "geheim", None).await;
    until(&anna, "she sees Ben", |j| j["people"].as_array().unwrap().iter().any(|p| p["name"] == "Ben")).await;
    let (lobby, group) = (channel_key(1), channel_key(2));
    ben.listen(&[&lobby]);
    assert!(ben.hears_anna().await);
    assert!(ben.talks(&[&lobby]).await > LOUD);
    click(&["channel", "2"]);
    until(&anna, "she went", |j| j["people"].as_array().unwrap().iter().any(|p| p["name"] == "Anna" && p["channel"] == 2)).await;
    assert!(!ben.hears_anna().await);
    assert!(ben.talks(&[&lobby]).await < QUIET);
    ben.client.app(encode(&ToServer::Channel(2))).unwrap();
    ben.listen(&[&group]);
    assert!(ben.hears_anna().await);
    // The microphone key, and its sign for the others.
    anna.toggle_mute();
    assert!(!ben.hears_anna().await);
    ben.client.app(encode(&ToServer::MicOff(false))).unwrap();
    anna.toggle_mute();
    assert!(ben.hears_anna().await);

    // ---- the game starts: Arma tells who they are, without a password
    let mut arma = server.arma(7).await;
    let mut ben = {
        let pass = arma.pass(BEN).await.0;
        drop(ben);
        Ben::enter(server.port, &ben_id, "", Some(pass)).await
    };
    arma.vouch(&anna).await;
    let j = until(&anna, "linked to Steam", |j| j["you"]["uid"] == ANNA && j["you"]["game"] == 7).await;
    assert_eq!(state(&j), ("connected", ""));
    let news = anna.game_says("TFV\tpoll");
    assert!(news.starts_with("[true,true,false,\"side\",[") && news.contains("Connected to Sunday"), "{news}");
    assert_eq!(anna.game_says("TFV\tpoll"), "[true,true,false,\"side\",[]]", "once");
    let connection = j["you"]["id"].clone();

    // ---- the briefing, in parts because of the length: her side only
    let briefing = |uids: &str| {
        anna.game_says("TFV\tbriefing\tAnna\t1\t0\t76561190000000099,~");
        anna.game_says(&format!("TFV\tbriefing\tAnna\t0\t1\t{uids}~"));
    };
    let to_anna = format!("v:{ANNA}");
    let to_ben = format!("v:{BEN}");
    briefing(BEN);
    ben.told(|m| matches!(m, ToPlayer::Presence { nick, uid, .. } if nick == "Anna" && uid == ANNA)).await;
    until(&anna, "briefing", |j| j["place"] == "briefing").await;
    ben.listen(&[&to_anna, &group]);
    assert!(ben.hears_anna().await);
    assert!(ben.talks(&[&to_ben]).await > LOUD);
    briefing(BEN);
    assert!(ben.talks(&[&group]).await < QUIET, "she isn't in the channel now");
    briefing("76561190000000098");
    sleep(Duration::from_millis(200)).await;
    assert!(ben.talks(&[&to_ben]).await < QUIET, "Ben changed sides");

    // ---- the mission: TFAR decides
    let tfar = |distance: i32| {
        for m in [
            "DFRAME~".to_string(),
            "FREQ\t[\"43.1|7|0|r1\"]\t[]\ttrue\t20\tAnna\t0\t7\t1\t1\t20~".into(),
            "POS\tAnna\t[0,0,10]\t[0,1,0]\ttrue\ttrue\ttrue\tfalse\tno\t0\t1\t0\tfalse\tfalse~".into(),
            format!("POS\tBen\t[0,{distance},10]\t[0,1,0]\ttrue\ttrue\ttrue\tfalse\tno\t0\t1\t0\tfalse\tfalse~"),
        ] {
            anna.game_says(&m);
        }
    };
    tfar(5);
    until(&anna, "mission", |j| j["place"] == "mission").await;
    ben.client.app(encode(&ToServer::Presence { nick: "Ben".into(), volume: 20 })).unwrap();
    tfar(5);
    assert!(ben.talks(&[&to_ben]).await > LOUD, "five metres away");
    tfar(500);
    assert!(ben.talks(&[&to_ben]).await < QUIET, "five hundred metres away");
    // The radio, on the frequency of this Arma server only.
    ben.listen(&["f:7:43.1"]);
    tfar(500);
    assert!(!ben.hears_anna().await, "she isn't on the radio");
    while ben.events.try_recv().is_ok() {}
    tfar(500);
    anna.game_says("TANGENT\tPRESSED\t43.1\t5000\tdigital~");
    sleep(Duration::from_millis(400)).await;
    anna.game_says("TANGENT\tRELEASED\t43.1\t5000\tdigital~");
    let mut frames = 0;
    while let Ok(e) = ben.events.try_recv() {
        frames += u32::from(matches!(e, ClientEvent::Voice(_)));
    }
    assert!(frames > 10, "{frames}");

    // ---- an admin calls everyone into the channels, in the middle of the mission
    server.click("only", "true", "");
    until(&anna, "channels", |j| j["place"] == "channel" && j["playing"] == true).await;
    ben.client.app(encode(&ToServer::Channel(2))).unwrap();
    ben.listen(&[&group]);
    tfar(500);
    assert!(ben.hears_anna().await);
    server.click("only", "false", "");
    tfar(500);
    until(&anna, "back to the mission", |j| j["place"] == "mission").await;

    // ---- the mission is over: everybody in the lobby, on the same connection
    server.click("after", "1", "");
    anna.game_says("MISSIONEND~");
    let j = until(&anna, "the lobby", |j| {
        j["place"] == "channel" && j["people"].as_array().unwrap().iter().any(|p| p["name"] == "Anna" && p["channel"] == 1)
    })
    .await;
    assert_eq!(j["you"]["id"], connection, "never reconnected");
    ben.client.app(encode(&ToServer::Channel(1))).unwrap();
    ben.listen(&[&lobby]);
    assert!(ben.hears_anna().await);
    assert!(ben.talks(&[&lobby]).await > LOUD);

    // ---- the voice server restarts, and she comes back by herself
    drop(ben);
    let (folder, port) = (dir.join("one"), server.port);
    server.stop().await;
    until(&anna, "lost", |j| state(j).0 == "waiting").await;
    let server = VoiceServer::start(folder, port, "Sunday", "neu").await;
    let j = until(&anna, "back", |j| state(j).0 == "connected" && j["you"]["uid"] == ANNA).await;
    assert_eq!(j["people"][0]["channel"], 1, "in the same channel, and without the new password");

    // ---- a second voice server, and Arma brings her back to the first
    let other = VoiceServer::start(dir.join("two"), free_port(), "Wednesday", "zwei").await;
    let address = format!("127.0.0.1:{}", other.port);
    click(&["add", &address, "zwei"]);
    let j = until(&anna, "on the other one", |j| j["link"]["server"] == "Wednesday" && state(j).0 == "connected").await;
    assert!(j["you"]["uid"].is_null(), "that one doesn't know her");
    let mut arma = server.arma(8).await;
    arma.vouch(&anna).await;
    let j = until(&anna, "switched", |j| j["link"]["server"] == "Sunday" && j["you"]["game"] == 8).await;
    assert_eq!((j["servers"].as_array().unwrap().len(), &j["current"]), (2, &Value::from(0)));

    // ---- kicked: she can come back, but not by herself; banned: she can't
    server.click("kick", ANNA, "test");
    let j = until(&anna, "kicked", |j| state(j) == ("stopped", "kicked")).await;
    assert_eq!(j["link"]["text"], "You were kicked from this voice server: test");
    sleep(Duration::from_millis(1500)).await;
    assert_eq!(state(&anna.json()), ("stopped", "kicked"));
    click(&["connect", "0"]);
    until(&anna, "back again", |j| state(j).0 == "connected").await;
    server.click("ban", ANNA, "");
    until(&anna, "banned", |j| state(j) == ("stopped", "banned")).await;
    click(&["connect", "0"]);
    until(&anna, "still", |j| state(j) == ("stopped", "banned")).await;
    click(&["connect", "1"]);
    until(&anna, "but only there", |j| j["link"]["server"] == "Wednesday" && state(j).0 == "connected").await;

    // ---- the voice server was set up anew: not trusted blindly
    let port = other.port;
    other.stop().await;
    let other = VoiceServer::start(dir.join("three"), port, "Wednesday", "zwei").await;
    until(&anna, "suspicious", |j| state(j) == ("stopped", "other-server")).await;
    click(&["trust"]);
    until(&anna, "the password again", |j| state(j) == ("stopped", "needs-password")).await;
    click(&["password", "zwei"]);
    until(&anna, "fine", |j| state(j).0 == "connected").await;

    click(&["remove", "1"]);
    assert_eq!(anna.json()["servers"].as_array().unwrap().len(), 1);
    anna.disconnect();
    server.stop().await;
    other.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
