//! TFAR Voice for players. Lives next to the clock; its window is a page on this computer.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    program::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("TFAR Voice needs Windows, like Arma 3.");
}

#[cfg(windows)]
mod program {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::json;
    use tfar_voice::{plugin, runtime, voice};
    use tfar_voice_app::bridge::{self, Bridge, Game};
    use tfar_voice_app::engine::Engine;
    use tfar_voice_app::keys::{self, Keys};
    use tfar_voice_app::settings::Folder;
    use tfar_voice_link::desktop::{self, Look};
    use tfar_voice_link::files;
    use tfar_voice_link::web::{self, Site};

    const NAME: &str = "TFAR Voice";
    const PORT_FILE: &str = "port";

    struct Page {
        engine: Arc<Engine>,
        keys: Arc<Keys>,
        /// When the page last asked for the microphone's level.
        level_asked: Mutex<Option<Instant>>,
    }

    impl Site for Page {
        fn page(&self) -> &'static str {
            include_str!("page.html")
        }

        fn colour(&self) -> [u8; 3] {
            [44, 122, 72]
        }

        fn get(&self, what: &str) -> Option<String> {
            Some(match what {
                "state" => {
                    let mut state = self.engine.json();
                    let (talk, mute) = self.engine.keys();
                    state["keys"] = json!({"talk": keys::name(talk), "mute": keys::name(mute)});
                    state["waiting"] = self.keys.waiting_for().into();
                    state["autostart"] = desktop::starts_with_windows(NAME, "").into();
                    state.to_string()
                }
                "devices" => {
                    let d = voice::audio_devices();
                    let list = |v: &[acre2_voice_client::audio::AudioDevice]| {
                        v.iter().map(|d| json!({"id": d.id, "name": d.name})).collect::<Vec<_>>()
                    };
                    let name = |d: &Option<acre2_voice_client::audio::AudioDevice>| d.as_ref().map(|d| d.name.clone());
                    json!({"inputs": list(&d.inputs), "outputs": list(&d.outputs),
                           "input": name(&d.default_input), "output": name(&d.default_output)})
                    .to_string()
                }
                "level" => {
                    *self.level_asked.lock().ok()? = Some(Instant::now());
                    voice::listen_to_microphone(true);
                    format!("{:.1}", voice::level())
                }
                _ => return None,
            })
        }

        fn run(&self, words: &[String]) -> Result<String, String> {
            let word = |i: usize| words.get(i).map_or("", String::as_str);
            match word(0) {
                "key" => {
                    self.keys.choose(word(1));
                    Ok(String::new())
                }
                "autostart" => desktop::start_with_windows(NAME, "", word(1) == "true").map(|()| String::new()),
                _ => self.engine.click(words),
            }
        }
    }

    impl Page {
        /// Closes the microphone again when nobody looks at its level any more.
        fn rest(&self) {
            if let Ok(mut asked) = self.level_asked.lock()
                && asked.is_some_and(|t| t.elapsed() > Duration::from_secs(2))
            {
                *asked = None;
                voice::listen_to_microphone(false);
            }
        }
    }

    /// The game, through TFAR's bridge.
    struct Arma(Arc<Engine>);

    impl Game for Arma {
        fn say(&mut self, text: &str) -> String {
            self.0.game_says(text)
        }
        fn needs_config(&self) -> bool {
            plugin::state().needs_refresh
        }
        fn taken(&mut self, by_another: bool) {
            self.0.bridge_taken(by_another);
        }
    }

    fn look(engine: &Engine) -> Look {
        let (connected, muted) = (engine.is_connected(), engine.is_muted());
        let colour = match (connected, muted) {
            (_, true) => [176, 40, 31],
            (true, false) => [44, 122, 72],
            (false, false) => [110, 118, 112],
        };
        let tip = match (connected, muted) {
            (true, true) => "TFAR Voice: microphone off",
            (true, false) => "TFAR Voice: connected",
            (false, _) => "TFAR Voice: not connected",
        };
        Look { colour, crossed: muted, tip: tip.into() }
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

    pub fn main() {
        let background = std::env::args().any(|a| a == "--background");
        // Another folder is another person, e.g. for tests.
        let folder = std::env::var_os("TFAR_VOICE_FOLDER").map_or_else(files::player_folder, Into::into);
        let Some(_running) = desktop::only_one(&folder) else {
            if let Ok(port) = std::fs::read_to_string(folder.join(PORT_FILE)) {
                desktop::open_window(&format!("http://127.0.0.1:{}/", port.trim()));
            }
            return;
        };
        start_logging(&folder);
        tracing::info!(version = env!("CARGO_PKG_VERSION"), "TFAR Voice starts");
        if let Err(e) = run(&folder, background) {
            tracing::error!(error = %e, "TFAR Voice can't start");
            desktop::show_error(NAME, &format!("TFAR Voice can't start.\n\n{e}"));
        }
    }

    fn run(folder: &Path, background: bool) -> Result<(), String> {
        let engine = Engine::load(Folder(folder.to_path_buf()))?;
        let keys = Arc::new(Keys::default());
        let page = Arc::new(Page { engine: engine.clone(), keys: keys.clone(), level_asked: Mutex::new(None) });
        let mut ports: Vec<u16> = (9989..=9999).collect();
        ports.push(0);
        let port = web::serve(runtime::get().handle(), &ports, page.clone()).map_err(|e| e.to_string())?;
        let _ = files::write(&folder.join(PORT_FILE), port.to_string().as_bytes());
        let url = format!("http://127.0.0.1:{port}/");

        let stop = Arc::new(AtomicBool::new(false));
        if bridge::is_administrator() {
            engine.warn("TFAR Voice runs as administrator, so Arma can't reach it. Start it normally");
        }
        let name = std::env::var("TFAR_VOICE_BRIDGE").unwrap_or_else(|_| bridge::NAME.into());
        let link = Bridge::open(&name).map_err(|e| format!("The connection to Arma: {e}"))?;
        let (stopping, mut arma) = (stop.clone(), Arma(engine.clone()));
        let serving = std::thread::Builder::new()
            .name("tfar-voice-bridge".into())
            .spawn(move || link.serve(&mut arma, &stopping))
            .map_err(|e| e.to_string())?;

        engine.start();
        keys.watch(engine.clone());
        desktop::sharpen_windows("TFAR Voice", page.colour());
        if !background {
            desktop::open_window(&url);
        }
        let (show, mute) = (url.clone(), engine.clone());
        let quit: Arc<Mutex<Option<desktop::Handle>>> = Arc::default();
        let quit_from_menu = quit.clone();
        let items: Vec<desktop::Item> = vec![
            Some(("Open TFAR Voice", Box::new(move || desktop::open_window(&show)))),
            Some(("Microphone off or on", Box::new(move || mute.toggle_mute()))),
            None,
            Some(("Quit", Box::new(move || {
                if let Some(h) = quit_from_menu.lock().ok().and_then(|h| *h) {
                    h.quit();
                }
            }))),
        ];
        let watched = engine.clone();
        desktop::tray(items, look(&engine), move |handle| {
            if let Ok(mut h) = quit.lock() {
                *h = Some(handle);
            }
            std::thread::spawn(move || {
                loop {
                    handle.show(look(&watched));
                    page.rest();
                    std::thread::sleep(Duration::from_millis(300));
                }
            });
        });
        stop.store(true, Ordering::Relaxed);
        let _ = serving.join();
        engine.disconnect();
        engine.save_now();
        web::goodbye();
        tracing::info!("TFAR Voice ends");
        Ok(())
    }
}
