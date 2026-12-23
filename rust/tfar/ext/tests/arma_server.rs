//! The Arma server's DLL and the voice server program: finding each other, passes, news.

use std::ffi::{CStr, c_char, c_int};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tfar_voice::args::Args;
use tfar_voice::{callback, command};
use tfar_voice_link::files::Announcement;
use tfar_voice_server::run::Program;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

const ANNA: &str = "76561190000000001";
const BEN: &str = "76561190000000002";

static CALLS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

unsafe extern "system" fn on_callback(_: *const c_char, f: *const c_char, d: *const c_char) -> c_int {
    let s = |p| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    CALLS.lock().unwrap().push((s(f), s(d)));
    0
}

/// The next callback of that name whose text contains this.
async fn hears(func: &str, part: &str) -> String {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        {
            let mut calls = CALLS.lock().unwrap();
            if let Some(i) = calls.iter().position(|(f, d)| f == func && d.contains(part)) {
                return calls.drain(..=i).next_back().unwrap().1;
            }
        }
        assert!(Instant::now() < end, "no {func} with {part}: {:?}", CALLS.lock().unwrap());
        sleep(Duration::from_millis(20)).await;
    }
}

/// As Arma passes them: texts in quotes, the rest as it is.
fn call(function: &str, args: &[&str]) {
    let quoted = |a: &&str| if a.parse::<f32>().is_ok() || matches!(*a, "true" | "false") { (*a).to_string() } else { format!("\"{a}\"") };
    let args: Vec<String> = args.iter().map(quoted).collect();
    command(function, &Args(args)).unwrap();
}

struct Running {
    program: Arc<Program>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Running {
    async fn start(folder: PathBuf, port: u16) -> Self {
        let program = Program::load(folder, "127.0.0.1".parse().unwrap()).unwrap();
        program.hall().act("network", "", &port.to_string()).0.unwrap();
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(program.clone().run(stopped));
        while Announcement::find(port).is_none() {
            sleep(Duration::from_millis(10)).await;
        }
        Self { program, stop, task }
    }
    async fn stop(self) {
        let _ = self.stop.send(true);
        self.task.await.unwrap();
    }
    async fn shows(&self, what: &str, ok: impl Fn(&serde_json::Value) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let j = self.program.hall().json(true);
            if ok(&j) {
                return;
            }
            assert!(Instant::now() < end, "{what}: {j:#}");
            sleep(Duration::from_millis(20)).await;
        }
    }
}

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_arma_server_finds_its_voice_server() {
    let dir = std::env::temp_dir().join(format!("tfar_voice_arma_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: nothing else reads the environment yet.
    unsafe {
        std::env::set_var("PROGRAMDATA", &dir);
        std::env::set_var("LOCALAPPDATA", &dir);
    }
    callback::register(on_callback);

    // The Arma server starts before the voice server, and somebody is quick.
    call("link:start", &["9987", "", ""]);
    let said = hears("link", "no voice server").await;
    assert!(said.contains("TFAR Voice Server.exe isn't in the mod's folder"), "{said}");
    call("link:pass", &[ANNA]);
    call("link:start", &["9987", "voice.example.org", "Sunday op"]);
    call("link:state", &["Op \"\"X\"\"", "true", "true", ANNA, "Anna", "WEST", "A 1-1", "alive"]);

    // Another port than the default doesn't matter while there is only one.
    let (first, second) = (free_port(), free_port());
    let one = Running::start(dir.join("one"), first).await;
    hears("link", &format!("connected to the voice server at 127.0.0.1:{first}")).await;
    let pass = hears("pass", ANNA).await;
    let parts: Vec<&str> = pass.split('"').collect();
    assert_eq!((parts[3].len(), parts[5], parts[7].len()), (64, format!("voice.example.org:{first}").as_str(), 64), "{pass}");
    one.shows("the mission", |j| j["games"][0]["mission"] == "Op \"X\"" && j["games"][0]["name"] == "Sunday op").await;
    one.shows("Anna, without voice", |j| j["people"][0]["name"] == "Anna" && j["people"][0]["game"]["side"] == "WEST").await;

    // The panel changes something in Arma.
    use tfar_voice_link::web::Site;
    let click = |r: &Running, words: &[&str]| {
        r.program.panel().run(&words.iter().map(ToString::to_string).collect::<Vec<_>>()).unwrap();
    };
    click(&one, &["deadhear", "false"]);
    assert_eq!(hears("deadhear", "").await, "[false]");
    click(&one, &["ban", BEN, "why \"not\""]);
    call("link:pass", &[BEN]);
    assert_eq!(hears("refused", BEN).await, format!("[\"{BEN}\",\"banned: why \"\"not\"\"\"]"));
    assert!(command("link:pass", &Args(vec!["\"123\"".into()])).is_err());

    // The voice server restarts: linked again, with everything it needs to know.
    one.stop().await;
    hears("link", "lost the connection").await;
    call("link:pass", &[ANNA]);
    let one = Running::start(dir.join("one"), first).await;
    hears("link", "connected").await;
    hears("pass", ANNA).await;
    one.shows("the mission again", |j| j["games"][0]["running"] == true).await;

    // A second voice server: the admin says which one is meant.
    let two = Running::start(dir.join("two"), second).await;
    call("link:start", &[&second.to_string(), "", "Sunday op"]);
    hears("link", &format!("connected to the voice server at 127.0.0.1:{second}")).await;
    two.shows("here now", |j| j["games"][0]["connected"] == true).await;
    one.shows("not there any more", |j| j["games"][0]["connected"] == false).await;
    call("link:start", &["1", "", "Sunday op"]);
    let said = hears("link", "there are voice servers on the ports").await;
    assert!(said.contains(&first.to_string()) && said.contains(&second.to_string()), "{said}");

    one.stop().await;
    two.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
