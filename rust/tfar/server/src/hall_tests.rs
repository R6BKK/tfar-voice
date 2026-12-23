use tfar_voice_link::login::{Identity, password_proof};

use super::*;

const ANNA: &str = "76561190000000001";
const BEN: &str = "76561190000000002";
const CARL: &str = "76561190000000003";

struct Test {
    hall: Hall,
    next: u32,
}

/// A player's program.
struct Program {
    id: Identity,
    name: &'static str,
}

fn program(name: &'static str) -> Program {
    Program { id: Identity::generate().0, name }
}

impl Program {
    fn login(&self, password: Option<&str>, pass: Option<&str>) -> Vec<u8> {
        let l = Login {
            version: "2".into(),
            name: self.name.into(),
            key: [0; 32],
            signature: Vec::new(),
            password: password.map(|p| password_proof(&password_key(p, &[9; 32]), &[5; 32])),
            pass: pass.map(str::to_string),
            channel: None,
        };
        encode(&self.id.sign(l, &[5; 32]))
    }
    fn who(&self) -> String {
        decode::<Login>(&self.login(None, None)).unwrap().id()
    }
}

/// Which messages went to that peer.
fn to(peer: PeerId, out: &[Effect]) -> Vec<ToPlayer> {
    out.iter()
        .filter_map(|e| match e {
            Effect::Send { to, data } if to.contains(&peer) => decode(data),
            _ => None,
        })
        .collect()
}

fn kicked(peer: PeerId, out: &[Effect]) -> Option<&str> {
    out.iter().find_map(|e| match e {
        Effect::Kick { peer: p, reason } if *p == peer => Some(reason.as_str()),
        _ => None,
    })
}

impl Test {
    fn new() -> Self {
        Self { hall: Hall::new(Data::default(), [9; 32]), next: 1 }
    }
    fn try_in(&mut self, p: &Program, password: Option<&str>, pass: Option<&str>) -> Result<(PeerId, String, Vec<Effect>), String> {
        let peer = PeerId(self.next);
        self.next += 1;
        let from = "203.0.113.7:5000".parse().unwrap();
        let who = self.hall.login(peer, &p.login(password, pass), &[5; 32], from)?;
        Ok((peer, who, self.hall.joined(peer)))
    }
    fn game(&self, link: u64, id: u64) {
        let hello = FromGame::Hello { id, name: format!("Arma {id}"), address: "203.0.113.10".into() };
        self.hall.game_message(link, &encode(&hello));
    }
    fn pass(&self, link: u64, uid: &str) -> Result<String, String> {
        let out = self.hall.game_message(link, &encode(&FromGame::Pass { uid: uid.into() }));
        match &out[..] {
            [Effect::SendGame { game, data }] if *game == link => match decode(data).unwrap() {
                ToGame::Pass { uid: u, pass, address, fingerprint } => {
                    assert_eq!((u.as_str(), address.as_str(), fingerprint.len()), (uid, "203.0.113.10:9987", 64));
                    Ok(pass)
                }
                ToGame::Refused { reason, .. } => Err(reason),
                ToGame::DeadHear(_) => panic!(),
            },
            o => panic!("{o:?}"),
        }
    }
    /// In through Arma server 1.
    fn player(&mut self, p: &Program, uid: &str) -> PeerId {
        self.game(100, 1);
        let pass = self.pass(100, uid).unwrap();
        let (peer, who, _) = self.try_in(p, None, Some(&pass)).unwrap();
        assert_eq!(who, uid);
        peer
    }
    fn say(&self, peer: PeerId, msg: &ToServer) -> Vec<Effect> {
        self.hall.message(peer, &encode(msg))
    }
    fn act(&self, action: &str, a: &str, b: &str) -> Vec<Effect> {
        let (result, out) = self.hall.act(action, a, b);
        result.unwrap_or_else(|e| panic!("{action} {a} {b}: {e}"));
        out
    }
    fn admin_act(&self, admin: PeerId, action: &str, a: &str, b: &str) -> (Result<String, String>, Vec<Effect>) {
        let out = self.say(admin, &ToServer::Admin { action: action.into(), a: a.into(), b: b.into() });
        let answer = to(admin, &out).into_iter().find_map(|m| match m {
            ToPlayer::Answer { ok, text } => Some(if ok { Ok(text) } else { Err(text) }),
            _ => None,
        });
        (answer.unwrap_or_else(|| Err("no answer".into())), out)
    }
    fn channel(&self, peer: PeerId) -> u32 {
        self.hall.lock().live[&peer].person.channel
    }
    /// (may talk, may listen) in a channel, as the voice server would decide.
    fn may(&self, peer: PeerId, channel: u32) -> (bool, bool) {
        self.may_key(peer, &channel_key(channel))
    }
    fn may_key(&self, peer: PeerId, key: &str) -> (bool, bool) {
        let s = self.hall.lock();
        let Some(Effect::Rules { rules, .. }) = s.permissions(peer) else { panic!() };
        let Effect::Rules { rules: global, .. } = &self.hall.first_effects()[0] else { panic!() };
        let key = acre2_voice_proto::ChannelKey::new(key).unwrap();
        let ask = |a| acre2_voice_server::rules::allowed(&rules, global, &key, a);
        (ask(acre2_voice_server::rules::Access::Tx), ask(acre2_voice_server::rules::Access::Rx))
    }
}

fn code(r: Result<(PeerId, String, Vec<Effect>), String>) -> String {
    refusal::split(&r.err().expect("refused")).0.to_string()
}

#[test]
fn strangers_need_the_password() {
    let mut t = Test::new();
    let stranger = program("Eve");
    assert_eq!(code(t.try_in(&stranger, None, None)), refusal::OTHER, "no password set: nobody unknown");
    assert_eq!(code(t.try_in(&stranger, Some(""), None)), refusal::OTHER);
    t.act("password", " geheim ", "");
    assert_eq!(code(t.try_in(&stranger, None, None)), refusal::NEEDS_PASSWORD);
    let (peer, who, out) = t.try_in(&stranger, Some("geheim"), None).unwrap();
    assert_eq!(who, stranger.who());
    let ToPlayer::Welcome { you, channels, people, .. } = &to(peer, &out)[0] else { panic!() };
    assert_eq!((you.id, you.uid.clone(), you.admin, channels.len(), people.len()), (peer.0, None, false, 3, 1));

    // The password is asked for again after a change: that is how to get rid of strangers.
    t.act("password", "neu", "");
    assert_eq!(code(t.try_in(&stranger, Some("geheim"), None)), refusal::WRONG_PASSWORD);
    for _ in 0..3 {
        assert_eq!(code(t.try_in(&stranger, Some("guess"), None)), refusal::WRONG_PASSWORD);
    }
    assert_eq!(code(t.try_in(&stranger, Some("guess"), None)), refusal::WRONG_PASSWORD);
    assert_eq!(code(t.try_in(&stranger, Some("neu"), None)), refusal::OTHER, "too many wrong ones: a break");
    t.hall.lock().wrong.values_mut().for_each(|w| w.1 = Instant::now().checked_sub(BREAK).unwrap());
    assert!(t.try_in(&stranger, Some("neu"), None).is_ok());
}

#[test]
fn a_forged_login_is_refused() {
    let t = Test::new();
    t.act("password", "x", "");
    let mut l: Login = decode(&program("Eve").login(Some("x"), None)).unwrap();
    l.key = decode::<Login>(&program("Anna").login(None, None)).unwrap().key;
    let from = "203.0.113.7:5000".parse().unwrap();
    assert!(t.hall.login(PeerId(1), &encode(&l), &[5; 32], from).is_err());
    assert!(t.hall.login(PeerId(1), &program("Eve").login(Some("x"), None), &[6; 32], from).is_err(), "from another connection");
    assert!(t.hall.login(PeerId(1), b"nonsense", &[5; 32], from).is_err());
}

#[test]
fn arma_links_a_program_to_its_steam_account() {
    let mut t = Test::new();
    let (anna, eve) = (program("Anna"), program("Eve"));
    t.game(100, 1);
    let pass = t.pass(100, ANNA).unwrap();
    let (peer, who, _) = t.try_in(&anna, None, Some(&pass)).unwrap();
    assert_eq!(who, ANNA);
    assert!(t.try_in(&eve, None, Some(&pass)).is_err(), "a pass works once");
    t.hall.left(peer);
    assert_eq!(t.try_in(&anna, None, None).unwrap().1, ANNA, "remembered, without a password");

    let old = t.pass(100, BEN).unwrap();
    t.hall.lock().passes.values_mut().for_each(|p| p.made = Instant::now().checked_sub(PASS_LIFE).unwrap());
    assert!(t.try_in(&eve, None, Some(&old)).is_err(), "too old");

    // Another Steam account in the same program, e.g. a brother on the same computer.
    let pass = t.pass(100, CARL).unwrap();
    assert_eq!(t.try_in(&anna, None, Some(&pass)).unwrap().1, CARL);
    // Remembered over a restart of the server.
    t.hall = Hall::new(serde_json::from_str(&serde_json::to_string(&t.hall.data()).unwrap()).unwrap(), [9; 32]);
    assert_eq!(t.try_in(&anna, None, None).unwrap().1, CARL);
}

#[test]
fn kicks_and_bans() {
    let mut t = Test::new();
    let (anna, eve) = (program("Anna"), program("Eve"));
    let a = t.player(&anna, ANNA);
    let out = t.act("kick", ANNA, "too loud");
    assert_eq!(kicked(a, &out), Some("kicked|You were kicked from this voice server: too loud"));
    t.hall.left(a);
    let (a, ..) = t.try_in(&anna, None, None).expect("a kick isn't a ban");

    let out = t.act("ban", ANNA, "");
    assert!(kicked(a, &out).unwrap().starts_with("banned|"));
    t.hall.left(a);
    assert_eq!(code(t.try_in(&anna, None, None)), refusal::BANNED);
    assert!(t.pass(100, ANNA).unwrap_err().contains("banned"), "not through Arma either");
    t.act("password", "x", "");
    assert_eq!(code(t.try_in(&anna, Some("x"), None)), refusal::BANNED);
    // A new program doesn't help, once Arma tells who it is.
    let again = program("Not Anna");
    let (g, ..) = t.try_in(&again, Some("x"), None).unwrap();
    assert!(t.pass(100, ANNA).is_err());
    t.hall.left(g);

    // Someone without a Steam ID is banned by their program.
    let (e, who, _) = t.try_in(&eve, Some("x"), None).unwrap();
    let out = t.act("ban", &who, "spam\r\nspam");
    assert_eq!(kicked(e, &out), Some("banned|You are banned from this voice server: spam  spam"));
    t.hall.left(e);
    assert_eq!(code(t.try_in(&eve, Some("x"), None)), refusal::BANNED);
    t.act("unban", &who, "");
    assert!(t.try_in(&eve, Some("x"), None).is_ok());
    t.act("unban", ANNA, "");
    assert!(t.pass(100, ANNA).is_ok() && t.try_in(&anna, None, None).is_ok());

    // Someone who isn't here can be banned as well, but not a typing error.
    t.act("ban", BEN, "");
    assert!(t.pass(100, BEN).is_err());
    assert!(t.hall.act("ban", "765", "").0.is_err());
    assert!(t.hall.act("kick", BEN, "").0.is_err());
}

#[test]
fn everyone_is_heard_in_their_own_channel_only() {
    let mut t = Test::new();
    let (a, b) = (t.player(&program("Anna"), ANNA), t.player(&program("Ben"), BEN));
    assert_eq!((t.may(a, 1), t.may(a, 2)), ((true, true), (false, false)));
    let out = t.say(a, &ToServer::Channel(2));
    assert_eq!((t.may(a, 1), t.may(a, 2)), ((false, false), (true, true)));
    assert!(matches!(&to(b, &out)[..], [ToPlayer::Person(p)] if p.channel == 2 && p.name == "Anna"));
    assert!(t.say(a, &ToServer::Channel(99)).is_empty());
    assert_eq!(t.channel(a), 2);

    t.act("mute", ANNA, "");
    assert_eq!((t.may(a, 1), t.may(a, 2)), ((false, false), (false, true)), "muted people still listen");
    t.act("unmute", ANNA, "");
    assert_eq!(t.may(a, 2), (true, true));

    t.act("channel-add", "  Zeus  ", "");
    let zeus = t.hall.data().channels[3].clone();
    assert_eq!((zeus.id, zeus.name.as_str()), (4, "Zeus"));
    t.act("channel-up", "4", "");
    t.act("channel-name", "4", "Game masters");
    let names: Vec<String> = t.hall.data().channels.iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, ["Lobby", "Group 1", "Game masters", "Group 2"]);
    t.act("move", ANNA, "4");
    assert_eq!(t.may(a, 4), (true, true));
    t.act("channel-remove", "4", "");
    assert_eq!(t.channel(a), 1, "nobody is left in a channel that is gone");
    t.act("channel-remove", "2", "");
    t.act("channel-remove", "3", "");
    assert!(t.hall.act("channel-remove", "1", "").0.is_err());
    t.act("channel-add", "New", "");
    assert_eq!(t.hall.data().channels[1].id, 5, "a number is never used twice");
}

#[test]
fn nobody_listens_to_a_mission_from_outside() {
    let mut t = Test::new();
    let (a, b) = (t.player(&program("Anna"), ANNA), t.player(&program("Ben"), BEN));
    let (mine, his) = (format!("v:{ANNA}"), format!("v:{BEN}"));
    let all = |t: &Test, p| [t.may_key(p, &mine), t.may_key(p, &his), t.may_key(p, "f:1:43.1"), t.may_key(p, "f:2:43.1"), t.may_key(p, "x")];
    let (yes, no, hear) = ((true, true), (false, false), (false, true));
    assert_eq!(all(&t, a), [yes, hear, yes, no, no], "her own voice, the others', and her Arma server's radio");
    t.act("mute", ANNA, "");
    assert_eq!(all(&t, a), [hear, hear, hear, no, no]);
    assert_eq!(all(&t, b), [hear, yes, yes, no, no]);

    // With the password only, or known but not on an Arma server.
    t.act("password", "x", "");
    let (eve, ..) = t.try_in(&program("Eve"), Some("x"), None).unwrap();
    assert_eq!(all(&t, eve), [no; 5]);
    let carl = program("Carl");
    let c = t.player(&carl, CARL);
    t.hall.left(c);
    let (c, ..) = t.try_in(&carl, None, None).unwrap();
    assert_eq!(all(&t, c), [no; 5]);
    // The voice server hears of it at once when he joins, and when the Arma server is gone.
    let rules_of = |out: &[Effect], who: &str| out.iter().any(|e| matches!(e, Effect::Rules { external_id: Some(w), .. } if w == who));
    let pass = t.pass(100, CARL).unwrap();
    assert!(rules_of(&t.say(c, &ToServer::Pass(pass)), CARL));
    assert_eq!(all(&t, c)[1], hear);
    t.hall.game_left(100);
    t.hall.lock().games.get_mut(&1).unwrap().lost = Some(Instant::now().checked_sub(GAME_LINGERS * 2).unwrap());
    let out = t.hall.tick();
    assert!(rules_of(&out, CARL) && rules_of(&out, ANNA));
    assert_eq!(all(&t, c), [no; 5]);
    assert!(t.say(a, &ToServer::Presence { nick: "x".repeat(300), volume: 1 }).is_empty());
}

#[test]
fn where_players_reach_the_server() {
    let ip = |s: &str| Some(s.parse().unwrap());
    let t = Test::new();
    // An Arma server whose admin set nothing.
    let hello = FromGame::Hello { id: 1, name: "Arma".into(), address: String::new() };
    t.hall.game_message(100, &encode(&hello));
    let given = || match &t.hall.game_message(100, &encode(&FromGame::Pass { uid: ANNA.into() }))[..] {
        [Effect::SendGame { data, .. }] => match decode(data).unwrap() {
            ToGame::Pass { address, .. } => address,
            o => panic!("{o:?}"),
        },
        o => panic!("{o:?}"),
    };
    let panel = || {
        let j = t.hall.json(true);
        (j["reachable"].as_str().unwrap().to_string(), j["by_itself"] == true)
    };
    assert!(t.hall.wants_address() && given().is_empty());
    assert_eq!(panel(), (String::new(), true));

    // Behind a router, the address in the house comes second.
    t.hall.found(Found { public: ip("5.6.7.8"), local: ip("192.168.1.20") });
    assert_eq!(given(), "5.6.7.8:9987,192.168.1.20:9987");
    assert_eq!((panel(), t.hall.host()), (("5.6.7.8:9987".into(), true), "5.6.7.8".into()));
    // No answer changes nothing, another answer does, and the log says so once each.
    t.hall.found(Found { public: None, local: ip("192.168.1.20") });
    assert_eq!(panel().0, "5.6.7.8:9987");
    t.hall.found(Found { public: ip("5.6.7.9"), local: ip("192.168.1.20") });
    t.hall.found(Found { public: ip("5.6.7.9"), local: ip("192.168.1.20") });
    assert_eq!(panel().0, "5.6.7.9:9987");
    let log = t.hall.json(true)["log"].to_string();
    assert_eq!((log.matches("5.6.7.8").count(), log.matches("5.6.7.9").count()), (1, 1), "{log}");

    // What somebody typed in wins, and an emptied field brings the other one back.
    t.act("network", "voice.example.org", "1234");
    assert!(!t.hall.wants_address());
    assert_eq!((panel(), given()), (("voice.example.org:1234".into(), false), "voice.example.org:1234,192.168.1.20:1234".into()));
    t.act("network", "", "9987");
    assert_eq!(panel(), ("5.6.7.9:9987".into(), true));
    // So does what an Arma server's admin set.
    t.game(200, 2);
    assert_eq!(panel(), ("203.0.113.10:9987".into(), false));

    // The public address on the server's own network card.
    t.hall.game_left(200);
    let t = Test::new();
    t.hall.found(Found { public: ip("5.6.7.8"), local: None });
    t.hall.game_message(100, &encode(&hello));
    assert_eq!(t.hall.json(true)["reachable"], "5.6.7.8:9987");
}

#[test]
fn before_and_after_a_mission() {
    let mut t = Test::new();
    let (a, b) = (t.player(&program("Anna"), ANNA), t.player(&program("Ben"), BEN));
    t.say(a, &ToServer::Channel(2));
    let out = t.say(a, &ToServer::Playing { on: true, ended: false });
    assert!(matches!(&to(b, &out)[..], [ToPlayer::Person(p)] if p.playing));
    t.act("gather", "3", "");
    assert_eq!((t.channel(a), t.channel(b)), (2, 3), "whoever plays is left alone");
    t.say(a, &ToServer::Playing { on: false, ended: true });
    assert_eq!(t.channel(a), 2, "back in their own channel");

    t.act("after", "1", "");
    t.say(a, &ToServer::Playing { on: true, ended: false });
    t.say(a, &ToServer::Playing { on: false, ended: false });
    assert_eq!(t.channel(a), 2, "Arma crashed: that isn't the end of the mission");
    t.say(a, &ToServer::Playing { on: true, ended: false });
    t.say(a, &ToServer::Playing { on: false, ended: true });
    assert_eq!(t.channel(a), 1, "everyone meets there");
    t.act("channel-remove", "1", "");
    assert_eq!(t.hall.data().after, None);

    t.say(a, &ToServer::Playing { on: true, ended: false });
    let out = t.act("only", "true", "");
    assert!(matches!(&to(a, &out)[..], [ToPlayer::Rules(r)] if r.channels_only));
    t.act("gather", "3", "");
    assert_eq!(t.channel(a), 3, "now also whoever plays");
}

#[test]
fn what_admins_may_do() {
    let mut t = Test::new();
    let (a, b, c) = (t.player(&program("Anna"), ANNA), t.player(&program("Ben"), BEN), t.player(&program("Carl"), CARL));
    assert_eq!(t.admin_act(a, "mute", BEN, ""), (Err("no answer".into()), Vec::new()), "not an admin");
    let out = t.act("promote", ANNA, "");
    assert!(to(a, &out).iter().any(|m| matches!(m, ToPlayer::You(y) if y.admin)));
    assert!(to(b, &out).iter().any(|m| matches!(m, ToPlayer::Person(p) if p.admin && p.name == "Anna")));
    t.act("promote", CARL, "");

    for (action, x, y) in [
        ("promote", BEN, ""), ("demote", CARL, ""), ("name", "x", ""), ("password", "x", ""), ("network", "x", "1"), ("restart", "", ""),
        ("channel-add", "x", ""), ("channel-name", "1", "x"), ("channel-up", "2", ""), ("channel-remove", "2", ""),
    ] {
        assert!(t.admin_act(a, action, x, y).0.is_err(), "{action} is for the super admin");
    }
    for action in ["mute", "kick", "ban", "move"] {
        assert!(t.admin_act(a, action, CARL, "2").0.is_err(), "{action}: admins leave each other alone");
    }
    for (action, x, y) in [
        ("mute", BEN, ""), ("unmute", BEN, ""), ("move", BEN, "2"), ("move", ANNA, "2"), ("gather", "1", ""), ("briefing", "squad", ""),
        ("quality", "3", ""), ("only", "true", ""), ("only", "false", ""), ("after", "2", ""), ("after", "", ""), ("deadhear", "false", ""),
    ] {
        t.admin_act(a, action, x, y).0.unwrap_or_else(|e| panic!("{action}: {e}"));
    }
    // What the super admin does, admins can't undo.
    t.act("mute", BEN, "");
    assert!(t.admin_act(a, "unmute", BEN, "").0.is_err());
    t.admin_act(a, "mute", BEN, "").0.unwrap();
    assert!(t.admin_act(a, "unmute", BEN, "").0.is_err(), "muting again must not take the lock over");
    t.act("ban", BEN, "");
    assert!(t.admin_act(a, "unban", BEN, "").0.is_err());
    t.act("unban", BEN, "");
    let (answer, out) = t.admin_act(a, "ban", BEN, "reason");
    assert_eq!(answer.unwrap(), "Ben is banned: reason");
    assert!(kicked(b, &out).is_some());
    assert!(to(c, &out).iter().any(|m| matches!(m, ToPlayer::Bans(l) if l[0].by == "Anna" && !l[0].by_super)));
    assert!(to(b, &out).iter().all(|m| !matches!(m, ToPlayer::Bans(_))), "only admins see the list");
    t.admin_act(c, "unban", BEN, "").0.unwrap();

    t.act("demote", ANNA, "");
    assert_eq!(t.admin_act(a, "mute", BEN, "").0, Err("no answer".into()), "at once");
    for (action, x, y) in [("quality", "4", ""), ("briefing", "x", ""), ("only", "1", ""), ("after", "9", ""), ("move", BEN, "x"),
        ("network", "bad host", "9987"), ("network", "ok", "0"), ("promote", "765", ""), ("nonsense", "", "")] {
        assert!(t.hall.act(action, x, y).0.is_err(), "{action} {x} {y}");
    }
}

#[test]
fn several_arma_servers_at_once() {
    let mut t = Test::new();
    let (a, b) = (t.player(&program("Anna"), ANNA), t.player(&program("Ben"), BEN));
    t.game(200, 2);
    let pass = t.pass(200, CARL).unwrap();
    let (c, ..) = t.try_in(&program("Carl"), None, Some(&pass)).unwrap();

    let out = t.say(a, &ToServer::Presence { nick: "Anna".into(), volume: 20 });
    assert!(matches!(&to(b, &out)[..], [ToPlayer::Presence { nick, uid, .. }] if nick == "Anna" && uid == ANNA));
    assert!(to(c, &out).is_empty(), "he plays elsewhere");
    let out = t.say(a, &ToServer::Game(vec![1, 2]));
    assert!(to(b, &out).len() == 1 && to(c, &out).is_empty());
    assert!(t.say(a, &ToServer::Game(vec![0; MAX_GAME_DATA + 1])).is_empty());

    // Carl changes servers, and is told who is there.
    let pass = t.pass(100, CARL).unwrap();
    let out = t.say(c, &ToServer::Pass(pass));
    assert!(matches!(&to(c, &out)[..], [ToPlayer::You(y), ToPlayer::Presence { nick, .. }] if y.game == Some(1) && nick == "Anna"));
    // Nobody can use a pass made for somebody else.
    let pass = t.pass(200, BEN).unwrap();
    assert!(t.say(c, &ToServer::Pass(pass)).is_empty());

    // The connection to the Arma server breaks: the mission goes on, and so does the radio.
    t.hall.game_left(100);
    assert!(t.hall.tick().is_empty());
    assert_eq!(to(b, &t.say(a, &ToServer::Game(vec![1]))).len(), 1);
    t.game(101, 1);
    t.hall.game_left(100);
    assert!(t.pass(101, ANNA).is_ok(), "back, on a new connection");
    // It is gone for good.
    t.hall.game_left(101);
    t.hall.lock().games.get_mut(&1).unwrap().lost = Some(Instant::now().checked_sub(GAME_LINGERS * 2).unwrap());
    let out = t.hall.tick();
    assert!(matches!(&to(a, &out)[..], [ToPlayer::You(y)] if y.game.is_none()));
    assert!(to(b, &t.say(a, &ToServer::Game(vec![1]))).is_empty());
}

#[test]
fn what_the_super_admin_sees() {
    let mut t = Test::new();
    let a = t.player(&program("Anna"), ANNA);
    let p = |uid: &str, name: &str, side: &str, state: &str| GamePlayer {
        uid: uid.into(), name: name.into(), side: side.into(), group: "A 1-1".into(), state: state.into(),
    };
    let state = |players| encode(&FromGame::State { mission: "Op \"X\"".into(), briefing: false, dead_hear: true, players });
    t.hall.game_message(100, &state(vec![p(ANNA, "Anna", "WEST", "alive"), p(BEN, "Ben <b>", "EAST", "alive")]));
    t.hall.game_message(100, &state(vec![p(ANNA, "Anna", "UNKNOWN", "dead"), p(BEN, "Ben <b>", "EAST", "alive")]));
    let j = t.hall.json(true);
    assert_eq!(j["games"][0]["mission"], "Op \"X\"");
    let people = j["people"].as_array().unwrap();
    assert_eq!(people.len(), 2);
    assert_eq!((&people[0]["game"]["side"], &people[0]["game"]["state"]), (&"WEST".into(), &"dead".into()), "the dead keep their side");
    assert_eq!(people[1]["name"], "Ben <b>");
    assert!(people[1]["person"].is_null(), "on the Arma server, but without voice");
    assert_eq!(j["reachable"], "203.0.113.10:9987", "what the Arma server's admin set");
    t.act("network", "voice.example.org", "9999");
    assert_eq!(t.hall.json(true)["reachable"], "voice.example.org:9999");
    assert!(t.hall.take_restart() && !t.hall.take_restart());
    t.act("network", "voice2.example.org", "9999");
    assert!(!t.hall.take_restart(), "only a new port needs one");
    let out = t.act("deadhear", "false", "");
    assert!(matches!(&out[..], [Effect::SendGame { game: 100, .. }]));
    assert_eq!(t.hall.json(true)["log"][0]["what"], "Dead players don't hear the living");
    t.hall.left(a);
    assert_eq!(t.hall.json(true)["people"].as_array().unwrap().len(), 2, "Anna is still on the Arma server");
    assert!(t.hall.unsaved().is_some() && t.hall.unsaved().is_none());
}
