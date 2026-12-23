//! TFAR Voice's server program. Runs next to the Arma server, or anywhere else, all the time.
//!
//! --background      don't open the page
//! --instance NAME   another voice server on this computer, with its own ports and settings
//! --bind IP         listen on one address only (or TFAR_VOICE_BIND)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tfar_voice_link::files;
use tfar_voice_server::run::{MAIN, Program};
use tokio::sync::watch;

const NAME: &str = "TFAR Voice Server";

struct Options {
    background: bool,
    instance: String,
    bind: IpAddr,
}

fn options() -> Result<Options, String> {
    let bind = std::env::var("TFAR_VOICE_BIND").ok().and_then(|b| b.parse().ok());
    let mut o = Options { background: false, instance: MAIN.into(), bind: bind.unwrap_or(Ipv4Addr::UNSPECIFIED.into()) };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--background" => o.background = true,
            "--instance" => {
                o.instance = value()?.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(40).collect();
            }
            "--bind" => o.bind = value()?.parse().map_err(|_| "--bind needs an IP address")?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if o.instance.trim().is_empty() {
        o.instance = MAIN.into();
    }
    Ok(o)
}

fn start_logging(folder: &Path) {
    let _ = std::fs::create_dir_all(folder);
    let _ = std::fs::rename(folder.join("log.txt"), folder.join("log.old.txt"));
    let Ok(file) = std::fs::File::create(folder.join("log.txt")) else { return };
    let filter = std::env::var("TFAR_VOICE_LOG").unwrap_or_else(|_| "info".into());
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .try_init();
}

fn main() {
    let result = options().and_then(|o| {
        let folder = files::server_folder(&o.instance);
        start(&o, folder)
    });
    if let Err(e) = result {
        tracing::error!(error = %e, "the voice server program can't start");
        #[cfg(windows)]
        tfar_voice_link::desktop::show_error(NAME, &format!("{NAME} can't start.\n\n{e}"));
        #[cfg(not(windows))]
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn start(o: &Options, folder: PathBuf) -> Result<(), String> {
    use tfar_voice_link::{desktop, web::Site};

    let Some(_running) = desktop::only_one(&folder) else {
        // It runs already: show its page.
        if let Some(data) = files::load::<tfar_voice_server::data::Data>(&folder.join("server.json"))? {
            desktop::open_window(&page(data.panel_port));
        }
        return Ok(());
    };
    start_logging(&folder);
    let (runtime, program) = load(o, folder)?;
    program.set_computer(Box::new(ThisComputer { instance: o.instance.clone() }));
    let port = program.open_panel(runtime.handle())?;
    let (stop, stopped) = watch::channel(false);
    let running = runtime.spawn(program.clone().run(stopped));
    desktop::sharpen_windows("TFAR Voice Server", program.panel().colour());
    if !o.background {
        desktop::open_window(&page(port));
    }

    let quit: Arc<Mutex<Option<desktop::Handle>>> = Arc::default();
    let quit_from_menu = quit.clone();
    let items: Vec<desktop::Item> = vec![
        Some(("Open the admin panel", Box::new(move || desktop::open_window(&page(port))))),
        None,
        Some(("Quit: ends voice for everyone", Box::new(move || {
            if let Some(h) = quit_from_menu.lock().ok().and_then(|h| *h) {
                h.quit();
            }
        }))),
    ];
    let title = if o.instance == MAIN { NAME.to_string() } else { format!("{NAME} ({})", o.instance) };
    let watched = program.clone();
    let look = move || {
        let on = watched.is_running();
        let colour = if on { [28, 95, 140] } else { [176, 40, 31] };
        desktop::Look { colour, crossed: !on, tip: format!("{title}: {}", if on { "running" } else { "not running" }) }
    };
    desktop::tray(items, look(), move |handle| {
        if let Ok(mut h) = quit.lock() {
            *h = Some(handle);
        }
        std::thread::spawn(move || {
            loop {
                handle.show(look());
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
    });
    let _ = stop.send(true);
    let ended = runtime.block_on(running).map_err(|e| e.to_string());
    tfar_voice_link::web::goodbye();
    ended
}

#[cfg(not(windows))]
fn start(o: &Options, folder: PathBuf) -> Result<(), String> {
    start_logging(&folder);
    let (runtime, program) = load(o, folder)?;
    let port = program.open_panel(runtime.handle())?;
    println!("admin panel: {}", page(port));
    let (stop, stopped) = watch::channel(false);
    runtime.block_on(async {
        let running = tokio::spawn(program.run(stopped));
        let _ = tokio::signal::ctrl_c().await;
        let _ = stop.send(true);
        let _ = running.await;
    });
    Ok(())
}

fn load(o: &Options, folder: PathBuf) -> Result<(tokio::runtime::Runtime, Arc<Program>), String> {
    tracing::info!(version = env!("CARGO_PKG_VERSION"), instance = %o.instance, "the voice server program starts");
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    let program = {
        let _inside = runtime.enter();
        Program::load(folder, o.bind)?
    };
    Ok((runtime, program))
}

fn page(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

#[cfg(windows)]
struct ThisComputer {
    instance: String,
}

#[cfg(windows)]
impl ThisComputer {
    fn name(&self) -> String {
        if self.instance == MAIN { NAME.into() } else { format!("{NAME} {}", self.instance) }
    }
    fn args(&self) -> String {
        if self.instance == MAIN { String::new() } else { format!(" --instance \"{}\"", self.instance) }
    }
}

#[cfg(windows)]
impl tfar_voice_server::run::Computer for ThisComputer {
    fn starts_with_windows(&self) -> bool {
        tfar_voice_link::desktop::starts_with_windows(&self.name(), &self.args())
    }
    fn start_with_windows(&self, on: bool) -> Result<(), String> {
        tfar_voice_link::desktop::start_with_windows(&self.name(), &self.args(), on)
    }
    fn another(&self) -> Result<(), String> {
        let new = (2..100).map(|n| n.to_string()).find(|n| !files::server_folder(n).exists());
        tfar_voice_link::desktop::start_again(&["--instance", &new.ok_or("there are too many already")?])
    }
}
