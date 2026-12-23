//! The server program over real connections: players' programs, an Arma server, and the page.

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use acre2_voice_client::{Authority, AuthorityEvent, Client, ClientEvent, Error, parse_fingerprint};
use acre2_voice_proto::{ChannelKey, ServerMsg, Target, TxId};
use tfar_voice_link::files::Announcement;
use tfar_voice_link::login::{Identity, Login, password_key, password_proof};
use tfar_voice_link::{FromGame, ToGame, ToPlayer, ToServer, channel_key, decode, encode, refusal};
use tfar_voice_server::run::Program;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, timeout};

const ANNA: &str = "76561190000000001";
const WAIT: Duration = Duration::from_secs(5);

struct Player {
    client: Client,
    events: mpsc::Receiver<ClientEvent>,
}

/// The access the server program would ask for.
async fn enter(port: u16, id: &Identity, name: &str, password: &str, pass: Option<String>) -> Result<Player, Error> {
    let (client, events) = Client::login(&format!("127.0.0.1:{port}"), None, |c| {
        let login = Login {
            version: "2".into(),
            name: name.into(),
            key: [0; 32],
            signature: Vec::new(),
            password: Some(password_proof(&password_key(password, &c.fingerprint), &c.binding)),
            pass,
            channel: None,
        };
        encode(&id.sign(login, &c.binding))
    })
    .await?;
    Ok(Player { client, events })
}

impl Player {
    async fn next(&mut self) -> ToPlayer {
        loop {
            match timeout(WAIT, self.events.recv()).await.expect("in time").expect("still connected") {
                ClientEvent::Message(ServerMsg::App { data }) => return decode(&data).unwrap(),
                ClientEvent::Closed { reason } => panic!("closed: {reason}"),
                _ => {}
            }
        }
    }
    async fn until(&mut self, what: impl Fn(&ToPlayer) -> bool) -> ToPlayer {
        loop {
            let m = self.next().await;
            if what(&m) {
                return m;
            }
        }
    }
    async fn closed(&mut self) -> String {
        loop {
            if let ClientEvent::Closed { reason } = timeout(WAIT, self.events.recv()).await.unwrap().unwrap() {
                return reason;
            }
        }
    }
    fn say(&self, msg: &ToServer) {
        self.client.app(encode(msg)).unwrap();
    }
    fn listen(&self, channel: u32) {
        self.client.set_subscriptions(vec![ChannelKey::new(channel_key(channel)).unwrap()]).unwrap();
    }
    /// Talks for a moment.
    async fn talk(&self, channel: u32) {
        self.client.start_transmission(TxId(0), vec![Target::Channel(ChannelKey::new(channel_key(channel)).unwrap())], vec![]).unwrap();
        sleep(Duration::from_millis(100)).await;
        for seq in 0..5 {
            self.client.send_voice(TxId(0), seq, 0, vec![1u8; 40].into()).unwrap();
            sleep(Duration::from_millis(20)).await;
        }
        self.client.stop_transmission(TxId(0)).unwrap();
    }
    async fn hears_something(&mut self) -> bool {
        timeout(Duration::from_millis(500), async {
            loop {
                if matches!(self.events.recv().await, Some(ClientEvent::Voice(_)) | None) {
                    return;
                }
            }
        })
        .await
        .is_ok()
    }
}

/// Whether the listener gets anything of what the speaker says now.
async fn heard(speaker: &Player, channel: u32, listener: &mut Player) -> bool {
    sleep(Duration::from_millis(100)).await;
    while listener.events.try_recv().is_ok() {}
    speaker.talk(channel).await;
    listener.hears_something().await
}

fn http(port: u16, key: &str, line: &str, body: &str) -> String {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "{line} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Key: {key}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread")]
async fn around_the_clock() {
    let dir = std::env::temp_dir().join(format!("tfar_voice_server_{}", std::process::id()));
    // SAFETY: nothing else reads the environment yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("PROGRAMDATA", &dir);
    }
    let (first, second) = (free_port(), free_port());
    let folder = dir.join("one");
    let load = || Program::load(folder.clone(), "127.0.0.1".parse().unwrap()).unwrap();
    let start = |p: &Arc<Program>| {
        let (stop, stopped) = watch::channel(false);
        (stop, tokio::spawn(p.clone().run(stopped)))
    };
    let program = load();
    assert_eq!(program.hall().act("network", "127.0.0.1", &first.to_string()).0.as_deref(), Ok(&*format!("Players reach this server at 127.0.0.1:{first}")));
    program.hall().act("password", "geheim", "").0.unwrap();
    let (stop, running) = start(&program);
    let panel = program.open_panel(&tokio::runtime::Handle::current()).unwrap();
    let page = http(panel, "", "GET /", "");
    let key = page.split("const KEY = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let click = |words: &str| {
        let a = http(panel, &key, "POST /api/do", words);
        assert!(a.starts_with("HTTP/1.1 200"), "{words}: {a}");
    };
    let found = timeout(WAIT, async {
        loop {
            if let Some(a) = Announcement::find(first) {
                return a;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("an Arma server on this computer finds it");

    // ---- players before the game
    let ids = [Identity::generate().0, Identity::generate().0, Identity::generate().0];
    let Err(Error::Rejected(reason)) = enter(first, &ids[0], "Anna", "falsch", None).await else { panic!() };
    assert_eq!(refusal::split(&reason).0, refusal::WRONG_PASSWORD);
    let mut anna = enter(first, &ids[0], "Anna", "geheim", None).await.unwrap();
    let mut ben = enter(first, &ids[1], "Ben", "geheim", None).await.unwrap();
    assert_eq!(anna.client.fingerprint(), parse_fingerprint(&found.fingerprint).unwrap());
    let ToPlayer::Welcome { people, .. } = ben.next().await else { panic!() };
    assert_eq!(people.len(), 2);
    anna.until(|m| matches!(m, ToPlayer::Person(p) if p.name == "Ben")).await;
    anna.listen(1);
    ben.listen(1);
    assert!(heard(&anna, 1, &mut ben).await, "both in the lobby, without any Arma server");
    ben.say(&ToServer::Channel(2));
    ben.listen(1);
    assert!(!heard(&anna, 1, &mut ben).await, "he left, and listening in doesn't work");
    assert!(!heard(&ben, 1, &mut anna).await, "nor does talking into it");

    // ---- an Arma server vouches for Anna
    let fp = parse_fingerprint(&found.fingerprint);
    assert!(Authority::connect(&format!("127.0.0.1:{first}"), fp, "wrong secret").await.is_err());
    let (arma, mut news) = Authority::connect(&format!("127.0.0.1:{first}"), fp, &found.secret).await.unwrap();
    arma.app(encode(&FromGame::Hello { id: 7, name: "Sunday op".into(), address: String::new() })).unwrap();
    arma.app(encode(&FromGame::Pass { uid: ANNA.into() })).unwrap();
    let pass = loop {
        if let AuthorityEvent::App { data } = timeout(WAIT, news.recv()).await.unwrap().unwrap() {
            let ToGame::Pass { uid, pass, address, .. } = decode(&data).unwrap() else { panic!() };
            assert_eq!((uid.as_str(), address), (ANNA, format!("127.0.0.1:{first}")));
            break pass;
        }
    };
    drop(anna);
    let mut anna = enter(first, &ids[0], "Anna", "", Some(pass)).await.unwrap();
    assert_eq!(anna.client.external_id(), ANNA);
    ben.until(|m| matches!(m, ToPlayer::Person(p) if p.uid.as_deref() == Some(ANNA))).await;

    // ---- the page: mute, kick, ban
    anna.listen(2);
    ben.listen(2);
    click(&format!("[\"move\",\"{ANNA}\",\"2\"]"));
    anna.until(|m| matches!(m, ToPlayer::Person(p) if p.uid.is_some() && p.channel == 2)).await;
    assert!(heard(&anna, 2, &mut ben).await);
    click(&format!("[\"mute\",\"{ANNA}\"]"));
    assert!(!heard(&anna, 2, &mut ben).await, "muted");
    assert!(heard(&ben, 2, &mut anna).await, "but still hears the others");
    click(&format!("[\"unmute\",\"{ANNA}\"]"));
    assert!(heard(&anna, 2, &mut ben).await);
    click(&format!("[\"ban\",\"{ANNA}\",\"bye\"]"));
    assert_eq!(anna.closed().await, "banned|You are banned from this voice server: bye");
    let Err(Error::Rejected(reason)) = enter(first, &ids[0], "Anna", "geheim", None).await else { panic!() };
    assert_eq!(refusal::split(&reason).0, refusal::BANNED);
    click(&format!("[\"unban\",\"{ANNA}\"]"));

    // ---- another port, while people are connected
    click(&format!("[\"network\",\"127.0.0.1\",\"{second}\"]"));
    ben.closed().await;
    timeout(WAIT, async {
        while Announcement::find(second).is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("running on the new port");
    assert_eq!(Announcement::find(first), None);
    let ben = enter(second, &ids[1], "Ben", "geheim", None).await.unwrap();

    // ---- a second voice server on this computer can't take the port, says so, and gets its own
    let other = Program::load(dir.join("two"), "127.0.0.1".parse().unwrap()).unwrap();
    other.hall().act("network", "127.0.0.1", &second.to_string()).0.unwrap();
    let (stop_other, other_running) = start(&other);
    let error = timeout(WAIT, async {
        loop {
            let e = other.hall().json(false)["error"].as_str().unwrap().to_string();
            if e.contains("used") {
                return e;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(error, format!("UDP port {second} is used by another program"));
    let third = free_port();
    other.hall().act("network", "127.0.0.1", &third.to_string()).0.unwrap();
    timeout(WAIT, async {
        while Announcement::find(third).is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("both run");
    assert!(Announcement::find(second).is_some());
    let other_panel = other.open_panel(&tokio::runtime::Handle::current()).unwrap();
    assert_ne!(other_panel, panel);
    let Err(Error::Rejected(reason)) = enter(third, &ids[0], "Anna", "geheim", None).await else { panic!() };
    assert_eq!(refusal::split(&reason).0, refusal::OTHER, "the other server knows nobody and has no password");
    let _ = stop_other.send(true);
    other_running.await.unwrap();

    // ---- everything is still there after a restart of the program
    drop(ben);
    let _ = stop.send(true);
    running.await.unwrap();
    assert_eq!(Announcement::find(second), None);
    let program = load();
    let (stop, running) = start(&program);
    timeout(WAIT, async {
        while Announcement::find(second).is_none() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let anna = enter(second, &ids[0], "Anna", "", None).await.expect("known without a password");
    assert_eq!(anna.client.external_id(), ANNA);
    assert_eq!(anna.client.fingerprint(), parse_fingerprint(&found.fingerprint).unwrap(), "the same server for the players");
    drop(anna);
    let _ = stop.send(true);
    running.await.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
