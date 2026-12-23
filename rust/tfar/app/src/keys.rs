//! The keys for talking and muting. They work in any window, also in the game.
#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use tfar_voice::voice;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW};

use crate::engine::Engine;

const ESCAPE: u16 = 0x1b;
const DELETE: u16 = 0x2e;
/// Left and right mouse button, and the codes that mean "left or right" of a key pair.
const NOT_KEYS: [u16; 6] = [0x01, 0x02, 0x10, 0x11, 0x12, 0x03];

fn is_down(code: u16) -> bool {
    // SAFETY: takes any number.
    code != 0 && unsafe { GetAsyncKeyState(i32::from(code)) } < 0
}

#[must_use]
pub fn name(code: u16) -> String {
    match code {
        0 => return String::new(),
        0x04 => return "Middle mouse button".into(),
        0x05 => return "Mouse button 4".into(),
        0x06 => return "Mouse button 5".into(),
        _ => {}
    }
    let mut text = [0u16; 64];
    // SAFETY: the buffer is as long as said.
    let length = unsafe {
        let scan = MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC_EX);
        let extended = scan & 0xff00 != 0;
        GetKeyNameTextW((((scan & 0xff) << 16) | (u32::from(extended) << 24)) as i32, text.as_mut_ptr(), text.len() as i32)
    };
    if length > 0 { String::from_utf16_lossy(&text[..length as usize]) } else { format!("Key {code}") }
}

const NOTHING: u8 = 0;
const TALK: u8 = 1;
const MUTE: u8 = 2;

/// Watches the keys, and waits for a new one when the page asks for it.
#[derive(Debug, Default)]
pub struct Keys {
    waiting_for: AtomicU8,
}

impl Keys {
    /// The next key pressed becomes that key. Escape leaves it, Delete removes it.
    pub fn choose(&self, which: &str) {
        self.waiting_for.store(if which == "talk" { TALK } else { MUTE }, Ordering::Relaxed);
    }

    #[must_use]
    pub fn waiting_for(&self) -> &'static str {
        match self.waiting_for.load(Ordering::Relaxed) {
            TALK => "talk",
            MUTE => "mute",
            _ => "",
        }
    }

    pub fn watch(self: Arc<Self>, engine: Arc<Engine>) {
        std::thread::Builder::new()
            .name("tfar-voice-keys".into())
            .spawn(move || {
                let (mut talking, mut mute_down, mut armed) = (false, false, false);
                loop {
                    std::thread::sleep(Duration::from_millis(10));
                    if !self.waiting_for().is_empty() {
                        let pressed = (1..=254u16).filter(|c| !NOT_KEYS.contains(c)).find(|c| is_down(*c));
                        // Not the key that was still down when they clicked.
                        armed |= pressed.is_none();
                        if let Some(code) = pressed.filter(|_| armed) {
                            armed = false;
                            match code {
                                ESCAPE => {}
                                DELETE => engine.set_key(self.waiting_for(), 0),
                                c => engine.set_key(self.waiting_for(), c),
                            }
                            self.waiting_for.store(NOTHING, Ordering::Relaxed);
                            mute_down = true;
                        }
                        continue;
                    }
                    let (talk, mute) = engine.keys();
                    if talk != 0 && is_down(talk) != talking {
                        talking = !talking;
                        voice::push_to_talk(talking);
                    }
                    let down = is_down(mute);
                    if down && !mute_down {
                        engine.toggle_mute();
                    }
                    mute_down = down;
                }
            })
            .expect("spawning a thread");
    }
}
