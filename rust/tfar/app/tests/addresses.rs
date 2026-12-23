//! In the same house as the server: its public address doesn't answer from there, so the
//! program goes on to the one in the house, even if the game brings another pass meanwhile.

use std::time::{Duration, Instant};

use acre2_voice_client::audio::fake;
use acre2_voice_client::{Authority, AuthorityEvent, parse_fingerprint};
use tfar_voice_app::engine::Engine;
use tfar_voice_app::settings::Folder;
use tfar_voice_link::files::Announcement;
use tfar_voice_link::{FromGame, ToGame, decode, encode};
use tfar_voice_server::run::Program;
use tokio::sync::watch;
use tokio::time::sleep;

const ANNA: &str = "76561190000000001";

#[tokio::test(flavor = "multi_thread")]
async fn the_second_address() {
    let dir = std::env::temp_dir().join(format!("tfar_voice_second_address_{}", std::process::id()));
    // SAFETY: nothing else reads the environment yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("PROGRAMDATA", &dir);
    }
    // Takes everything and never answers.
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let program = Program::load(dir.join("server"), "127.0.0.1".parse().unwrap()).unwrap();
    program.hall().act("network", "127.0.0.1", &port.to_string()).0.unwrap();
    let (stop, stopped) = watch::channel(false);
    let running = tokio::spawn(program.clone().run(stopped));
    while Announcement::find(port).is_none() {
        sleep(Duration::from_millis(10)).await;
    }
    let a = Announcement::find(port).unwrap();
    let real = format!("127.0.0.1:{port}");
    let (arma, mut news) = Authority::connect(&real, parse_fingerprint(&a.fingerprint), &a.secret).await.unwrap();
    arma.app(encode(&FromGame::Hello { id: 7, name: "Arma".into(), address: String::new() })).unwrap();

    let anna = Engine::load(Folder(dir.join("anna"))).unwrap();
    for (what, value) in [("input", fake::TONE), ("output", fake::METER)] {
        anna.click(&["set".into(), what.into(), value.into()]).unwrap();
    }
    anna.start();
    anna.game_says(&format!("TFV\tjoin\t{ANNA}\t{}~", env!("CARGO_PKG_VERSION")));
    let start = Instant::now();
    for wait in [6, 0] {
        arma.app(encode(&FromGame::Pass { uid: ANNA.into() })).unwrap();
        let pass = loop {
            if let AuthorityEvent::App { data } = news.recv().await.unwrap()
                && let ToGame::Pass { pass, .. } = decode(&data).unwrap()
            {
                break pass;
            }
        };
        let both = format!("{},{real}", silent.local_addr().unwrap());
        anna.game_says(&format!("TFV\tpass\t{ANNA}\t{both}\t{}\t{pass}~", a.fingerprint));
        sleep(Duration::from_secs(wait)).await;
        assert_eq!(anna.json()["link"]["state"], "connecting");
    }
    while anna.json()["link"]["state"] != "connected" {
        assert!(start.elapsed() < Duration::from_secs(14), "{:#}", anna.json()["link"]);
        sleep(Duration::from_millis(50)).await;
    }
    while anna.json()["you"]["uid"] != ANNA {
        assert!(start.elapsed() < Duration::from_secs(15), "the pass counts there too");
        sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(anna.json()["servers"][0]["address"], real, "it is remembered");
    anna.disconnect();
    let _ = stop.send(true);
    running.await.unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
