//! The Arma server's side: finds the voice server program (or starts it), tells it who plays,
//! and gets passes for the players.
//!
//! Callbacks: link [text], pass [uid, pass, address, fingerprint], refused [uid, reason],
//! deadhear [true|false].

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use acre2_voice_client::{Authority, AuthorityEvent, parse_fingerprint};
use tfar_voice_link::files::Announcement;
use tfar_voice_link::{FromGame, GamePlayer, ToGame, decode, encode, is_uid};

use crate::args::Args;
use crate::callback::{emit, q};
use crate::runtime;

const RETRY: Duration = Duration::from_secs(5);
const PROGRAM: &str = "TFAR Voice Server.exe";
/// For a voice server on another computer: the line its admin panel shows.
const LINK_FILE: &str = "tfar_voice_link.txt";

#[derive(Default)]
struct Link {
    /// The port the admin wants, once the link was started.
    port: Option<u16>,
    hello: Option<FromGame>,
    state: Option<FromGame>,
    voice: Option<Arc<Authority>>,
    /// Players who asked for a pass while there was no link.
    waiting: BTreeSet<String>,
}

static LINK: LazyLock<Mutex<Link>> = LazyLock::new(Mutex::default);

fn link() -> MutexGuard<'static, Link> {
    LINK.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn command(function: &str, a: &Args) -> Result<String, String> {
    match function {
        "link:start" => start(a.f32(0)? as u16, a.str(1)?, a.str(2)?),
        "link:state" => state(a),
        "link:pass" => pass(a.str(0)?),
        f => Err(format!("unknown command {f}")),
    }
}

/// link:start [port, public address, name of the Arma server]
fn start(port: u16, address: String, name: String) -> Result<String, String> {
    static ID: LazyLock<u64> = LazyLock::new(|| {
        let mut b = [0u8; 8];
        getrandom::fill(&mut b).expect("random numbers");
        u64::from_le_bytes(b).max(1)
    });
    let hello = FromGame::Hello { id: *ID, name, address };
    let mut l = link();
    let before = l.port.replace(port);
    let first = before.is_none();
    if before.is_some_and(|p| p != port)
        && let Some(v) = l.voice.take()
    {
        // Maybe another voice server is meant now.
        v.close();
    }
    if l.hello.as_ref() != Some(&hello) {
        if let Some(v) = &l.voice {
            let _ = v.app(encode(&hello));
        }
        l.hello = Some(hello);
    }
    drop(l);
    if first {
        runtime::get().spawn(keep_linked());
    }
    Ok("ok".into())
}

/// link:state [mission, briefing, deadHear, uid, name, side, group, state, …]
fn state(a: &Args) -> Result<String, String> {
    let mut players = Vec::new();
    for i in (3..a.0.len()).step_by(5) {
        let (uid, name) = (a.str(i)?, a.str(i + 1)?);
        players.push(GamePlayer { uid, name, side: a.str(i + 2)?, group: a.str(i + 3)?, state: a.str(i + 4)? });
    }
    let state = FromGame::State { mission: a.str(0)?, briefing: a.bool(1)?, dead_hear: a.bool(2)?, players };
    let mut l = link();
    if let Some(v) = &l.voice {
        let _ = v.app(encode(&state));
    }
    l.state = Some(state);
    Ok("ok".into())
}

/// link:pass [uid]: the callback follows, as soon as there is a voice server.
fn pass(uid: String) -> Result<String, String> {
    if !is_uid(&uid) {
        return Err(format!("{uid} is not a Steam ID"));
    }
    let mut l = link();
    match &l.voice {
        Some(v) => v.app(encode(&FromGame::Pass { uid })).map_err(|e| e.to_string())?,
        None => {
            l.waiting.insert(uid);
        }
    }
    Ok("ok".into())
}

/// Which voice server on this computer is meant.
fn choose(port: u16, mut all: Vec<Announcement>) -> Result<Option<Announcement>, String> {
    if let Some(i) = all.iter().position(|a| a.port == port) {
        return Ok(Some(all.swap_remove(i)));
    }
    if all.len() > 1 {
        let ports: Vec<String> = all.iter().map(|a| a.port.to_string()).collect();
        return Err(format!(
            "there are voice servers on the ports {}, but none on {port}. Set the UDP port in Addon Options to the right one",
            ports.join(", ")
        ));
    }
    Ok(all.pop())
}

/// The line from another computer's admin panel, if there is one.
fn elsewhere() -> Option<(String, Announcement)> {
    let line = std::env::var("TFAR_VOICE_LINK").ok();
    let line = line.or_else(|| std::fs::read_to_string(runtime::folder().join(LINK_FILE)).ok())?;
    let found = Announcement::from_line(&line);
    if found.is_none() {
        tracing::warn!("{LINK_FILE} doesn't hold a valid line");
    }
    found
}

#[cfg(windows)]
fn my_folder() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };
    let mut module: HMODULE = std::ptr::null_mut();
    let mut name = vec![0u16; 32_768];
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: the address is in this module, and the buffer is as long as said.
    let length = unsafe {
        if GetModuleHandleExW(flags, my_folder as *const () as *const u16, &raw mut module) == 0 {
            return None;
        }
        GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32)
    };
    let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..length as usize]));
    path.parent().map(PathBuf::from)
}

#[cfg(not(windows))]
fn my_folder() -> Option<PathBuf> {
    None
}

/// Starts the voice server program from the mod's folder. It keeps running without Arma.
fn start_program() -> Result<(), String> {
    let path = my_folder().map(|f| f.join(PROGRAM)).filter(|p| p.is_file());
    let path = path.ok_or_else(|| format!("no voice server is running here, and {PROGRAM} isn't in the mod's folder"))?;
    let mut command = std::process::Command::new(&path);
    command.arg("--background");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        // Tools that start Arma servers may end everything that belongs to them.
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        if command.spawn().is_ok() {
            return Ok(());
        }
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn().map(drop).map_err(|e| format!("{}: {e}", path.display()))
}

type Voice = (Authority, tokio::sync::mpsc::Receiver<AuthorityEvent>, String);

/// None: there is no voice server on this computer.
async fn try_link() -> Result<Option<Voice>, String> {
    let port = link().port.unwrap_or(9987);
    let (host, target) = match elsewhere() {
        Some((host, a)) => (host, Some(a)),
        None => ("127.0.0.1".to_string(), choose(port, Announcement::all())?),
    };
    let Some(target) = target else { return Ok(None) };
    let address = format!("{host}:{}", target.port);
    let (voice, events) = Authority::connect(&address, parse_fingerprint(&target.fingerprint), &target.secret)
        .await
        .map_err(|e| format!("no connection to the voice server at {address}: {e}"))?;
    Ok(Some((voice, events, address)))
}

/// Says something to the server's log, but not the same every few seconds.
fn say(told: &mut String, text: String) {
    if text != *told {
        tracing::info!("{text}");
        emit("link", &format!("[{}]", q(&text)));
        *told = text;
    }
}

async fn keep_linked() {
    let mut told = String::new();
    let mut started = false;
    loop {
        let problem = match try_link().await {
            Ok(Some((voice, events, address))) => {
                say(&mut told, format!("connected to the voice server at {address}"));
                talk(voice, events).await;
                say(&mut told, "lost the connection to the voice server, trying again".into());
                started = false;
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            Ok(None) => "no voice server is running on this computer".to_string(),
            Err(e) => e,
        };
        if !started && elsewhere().is_none() {
            // There is none, or only what a crashed one left behind.
            started = true;
            match start_program() {
                Ok(()) => {
                    say(&mut told, "started the voice server program".into());
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                Err(e) => say(&mut told, format!("{problem}; {e}")),
            }
        } else {
            say(&mut told, problem);
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Everything while the link stands.
async fn talk(voice: Authority, mut events: tokio::sync::mpsc::Receiver<AuthorityEvent>) {
    let voice = Arc::new(voice);
    let first: Vec<FromGame> = {
        let mut l = link();
        l.voice = Some(voice.clone());
        let passes = std::mem::take(&mut l.waiting).into_iter().map(|uid| FromGame::Pass { uid });
        l.hello.clone().into_iter().chain(l.state.clone()).chain(passes).collect()
    };
    for msg in first {
        let _ = voice.app(encode(&msg));
    }
    while let Some(ev) = events.recv().await {
        match ev {
            AuthorityEvent::App { data } => match decode::<ToGame>(&data) {
                Some(ToGame::Pass { uid, pass, address, fingerprint }) => {
                    emit("pass", &format!("[{},{},{},{}]", q(&uid), q(&pass), q(&address), q(&fingerprint)));
                }
                Some(ToGame::Refused { uid, reason }) => emit("refused", &format!("[{},{}]", q(&uid), q(&reason))),
                Some(ToGame::DeadHear(on)) => emit("deadhear", &format!("[{on}]")),
                None => {}
            },
            AuthorityEvent::Closed { reason } => {
                tracing::info!(%reason, "link closed");
                break;
            }
            _ => {}
        }
    }
    link().voice = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_one_of_several_voice_servers() {
        let a = |port| Announcement { port, fingerprint: String::new(), secret: String::new() };
        assert_eq!(choose(9987, vec![]), Ok(None));
        assert_eq!(choose(9987, vec![a(1), a(9987)]), Ok(Some(a(9987))));
        assert_eq!(choose(9987, vec![a(5000)]), Ok(Some(a(5000))), "there is only one, so that is meant");
        assert!(choose(9987, vec![a(1), a(2)]).unwrap_err().contains("1, 2"));
    }
}
