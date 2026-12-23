//! TeamSpeak's end of TFAR's bridge. TFAR's own DLL in the game (task_force_radio_pipe) writes
//! into shared memory that TeamSpeak's plugin sets up, and waits for answers there. This takes
//! the plugin's place (ts/src/SharedMemoryHandler.cpp), so the game needs no other DLL.
//!
//! The game waits up to half a second for the mutex, on every message: hold it only to copy.
#![allow(unsafe_code)]

use std::io;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
};
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex, ResetEvent, SetEvent, WaitForSingleObject,
};

/// What TFAR's DLL looks for.
pub const NAME: &str = "Local\\TFARSHAMEM";

/// One text: its length, then the bytes.
const SLOT: usize = 2048;
const LONGEST: usize = SLOT - 4;
/// The DLL may write one more than its 300 when the queue is full.
const MESSAGES: usize = 301;
const HEADER: usize = 128;
const QUESTION: usize = HEADER;
const ANSWER: usize = HEADER + SLOT;
const QUEUE: usize = HEADER + 2 * SLOT;
const SIZE: usize = QUEUE + 300 * SLOT;

// The header, as Visual C++ lays it out.
const AT_SIZE: usize = 0;
const AT_COUNT: usize = 4;
const AT_GAME_TICK: usize = 8;
const AT_PLUGIN_TICK: usize = 16;
const AT_NEEDS_CONFIG: usize = 24;

/// The game stops waiting for an answer after a second. A later one would be taken for the
/// answer to its next question.
const TOO_LATE: i64 = 900 * TICKS_PER_MS;
const TICKS_PER_MS: i64 = 10_000;

/// 100 ns steps since 1970, like the game's.
fn now() -> i64 {
    let mut t = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: writes to t.
    unsafe { GetSystemTimePreciseAsFileTime(&raw mut t) };
    ((i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime)) - 116_444_736_000_000_000
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Whether we run with more rights than the game: then it may not touch what we set up.
#[must_use]
pub fn is_administrator() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size = 0;
    // SAFETY: the structure is as long as said, and the handle is closed again.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return false;
        }
        let length = size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(token, TokenElevation, (&raw mut elevation).cast(), length, &raw mut size);
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// What the program does with what the game says.
pub trait Game: Send {
    /// One message. The answer only matters if the game asked for one.
    fn say(&mut self, text: &str) -> String;
    /// TFAR should send its settings again.
    fn needs_config(&self) -> bool;
    /// Another program answers the game, most likely TeamSpeak. Or not any more.
    fn taken(&mut self, by_another: bool);
}

pub struct Bridge {
    request: HANDLE,
    response: HANDLE,
    mutex: HANDLE,
    map: HANDLE,
    view: *mut u8,
    /// The last time we wrote.
    mine: i64,
    /// The game's last sign of life, to notice the end of a mission.
    game: i64,
}

// SAFETY: the handles and the view belong to this object alone.
unsafe impl Send for Bridge {}

impl Bridge {
    pub fn open(name: &str) -> io::Result<Self> {
        let named = |suffix: &str| wide(&format!("{name}{suffix}"));
        let checked = |h: HANDLE| if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(h) };
        // SAFETY: the names live long enough, and every handle is checked and closed in drop.
        unsafe {
            let mut b = Self {
                request: ptr::null_mut(),
                response: ptr::null_mut(),
                mutex: ptr::null_mut(),
                map: ptr::null_mut(),
                view: ptr::null_mut(),
                mine: 0,
                game: 0,
            };
            b.request = checked(CreateEventW(ptr::null(), 1, 0, named("_EVTREQ").as_ptr()))?;
            b.response = checked(CreateEventW(ptr::null(), 1, 0, named("_EVTRESP").as_ptr()))?;
            b.mutex = checked(CreateMutexW(ptr::null(), 0, named("_MTX").as_ptr()))?;
            b.map = checked(CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                SIZE as u32,
                named("").as_ptr(),
            ))?;
            b.view = MapViewOfFile(b.map, FILE_MAP_ALL_ACCESS, 0, 0, SIZE).Value.cast();
            if b.view.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(b)
        }
    }

    // SAFETY of the three below: the offsets are constants within the view, aligned for their
    // type, and only used while we hold the mutex or for a single number.
    fn read<T: Copy>(&self, at: usize) -> T {
        unsafe { ptr::read_volatile(self.view.add(at).cast()) }
    }

    fn write<T: Copy>(&self, at: usize, value: T) {
        unsafe { ptr::write_volatile(self.view.add(at).cast(), value) }
    }

    /// Takes the text out of a slot.
    fn take(&self, at: usize) -> Option<Vec<u8>> {
        let length = self.read::<u32>(at) as usize;
        self.write(at, 0u32);
        if length == 0 || length > LONGEST {
            return None;
        }
        let mut text = vec![0u8; length];
        unsafe { ptr::copy_nonoverlapping(self.view.add(at + 4), text.as_mut_ptr(), length) };
        Some(text)
    }

    fn put(&self, at: usize, text: &[u8]) {
        let text = &text[..text.len().min(LONGEST)];
        unsafe { ptr::copy_nonoverlapping(text.as_ptr(), self.view.add(at + 4), text.len()) };
        self.write(at, text.len() as u32);
    }

    /// Runs `f` while holding the mutex. None if the game doesn't let go of it.
    fn locked<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        // SAFETY: our own handle.
        let got = unsafe { WaitForSingleObject(self.mutex, 200) };
        // Abandoned: the game died with it. It is ours then, like otherwise.
        if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
            return None;
        }
        let out = f(self);
        // SAFETY: we hold it.
        unsafe { ReleaseMutex(self.mutex) };
        Some(out)
    }

    /// Whether another program serves the game right now.
    fn is_taken(&self) -> bool {
        let before: i64 = self.read(AT_PLUGIN_TICK);
        std::thread::sleep(Duration::from_millis(250));
        self.read::<i64>(AT_PLUGIN_TICK) != before
    }

    /// Serves the game until told to stop.
    pub fn serve(mut self, game: &mut dyn Game, stop: &AtomicBool) {
        let mut taken = false;
        while !stop.load(Ordering::Relaxed) {
            if self.is_taken() {
                if !taken {
                    taken = true;
                    game.taken(true);
                }
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            if taken {
                taken = false;
                game.taken(false);
            }
            self.mine = 0;
            self.write(AT_SIZE, SIZE as u32);
            while !stop.load(Ordering::Relaxed) {
                if !self.round(game) {
                    break;
                }
            }
        }
    }

    /// Takes everything the game wrote and answers. False if somebody else does that as well.
    fn round(&mut self, game: &mut dyn Game) -> bool {
        // Without a game there is no hurry; a question wakes us up anyway.
        let idle = now() - self.game > 5000 * TICKS_PER_MS;
        // SAFETY: our own handle.
        unsafe {
            WaitForSingleObject(self.request, if idle { 50 } else { 5 });
            ResetEvent(self.request);
        }
        let needs_config = u8::from(game.needs_config());
        let Some((tick, question, messages, other)) = self.locked(|b| {
            let last: i64 = b.read(AT_PLUGIN_TICK);
            let other = b.mine != 0 && last != b.mine;
            b.mine = now();
            b.write(AT_PLUGIN_TICK, b.mine);
            b.write(AT_NEEDS_CONFIG, needs_config);
            let count = usize::from(b.read::<u16>(AT_COUNT)).min(MESSAGES);
            let messages: Vec<Vec<u8>> = (0..count).filter_map(|i| b.take(QUEUE + i * SLOT)).collect();
            b.write(AT_COUNT, 0u16);
            (b.read::<i64>(AT_GAME_TICK), b.take(QUESTION), messages, other)
        }) else {
            return true;
        };
        if other {
            return false;
        }

        for m in &messages {
            game.say(&String::from_utf8_lossy(m));
        }
        if let Some(q) = question {
            let answer = game.say(&String::from_utf8_lossy(&q));
            if tick == 0 || now() - tick < TOO_LATE {
                self.locked(|b| {
                    b.put(ANSWER, answer.as_bytes());
                    // SAFETY: our own handle.
                    unsafe { SetEvent(b.response) };
                });
            }
        }
        // TFAR's DLL ends a mission by forgetting the time, and may wipe the message about it.
        if tick == 0 && self.game != 0 {
            game.say("MISSIONEND~");
        }
        self.game = tick;
        true
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // SAFETY: each is ours, and not used after this.
        unsafe {
            if !self.view.is_null() {
                if self.mine != 0 {
                    // The game sees at once that nobody is there.
                    self.write(AT_PLUGIN_TICK, 0i64);
                }
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.view.cast() });
            }
            for h in [self.map, self.mutex, self.response, self.request] {
                if !h.is_null() {
                    CloseHandle(h);
                }
            }
        }
    }
}
