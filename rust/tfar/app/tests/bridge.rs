//! The bridge against the game's side of it, as TFAR's DLL does it
//! (extensions/task_force_radio_pipe/SharedMemoryTransfer.cpp).
#![cfg(windows)]
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tfar_voice_app::bridge::{Bridge, Game};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile, OpenFileMappingW};
use windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows_sys::Win32::System::Threading::{
    EVENT_MODIFY_STATE, OpenEventW, OpenMutexW, ReleaseMutex, ResetEvent, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};

const SLOT: usize = 2048;

fn now() -> i64 {
    let mut t = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe { GetSystemTimePreciseAsFileTime(&raw mut t) };
    ((i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime)) - 116_444_736_000_000_000
}

/// TFAR's DLL.
#[derive(Clone, Copy)]
struct Dll {
    request: HANDLE,
    response: HANDLE,
    mutex: HANDLE,
    view: *mut u8,
}
unsafe impl Send for Dll {}

impl Dll {
    fn open(name: &str) -> Option<Self> {
        let w = |suffix: &str| format!("{name}{suffix}\0").encode_utf16().collect::<Vec<u16>>();
        unsafe {
            let access = SYNCHRONIZATION_SYNCHRONIZE | EVENT_MODIFY_STATE;
            let map = OpenFileMappingW(FILE_MAP_WRITE, 0, w("").as_ptr());
            let d = Self {
                request: OpenEventW(access, 0, w("_EVTREQ").as_ptr()),
                response: OpenEventW(access, 0, w("_EVTRESP").as_ptr()),
                mutex: OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, w("_MTX").as_ptr()),
                view: MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0).Value.cast(),
            };
            (!d.view.is_null() && !d.mutex.is_null()).then_some(d)
        }
    }
    fn at<T>(&self, offset: usize) -> *mut T {
        unsafe { self.view.add(offset).cast() }
    }
    fn locked(&self, f: impl FnOnce()) {
        unsafe {
            assert_eq!(WaitForSingleObject(self.mutex, 500), WAIT_OBJECT_0, "the game would freeze");
            f();
            ReleaseMutex(self.mutex);
        }
    }
    fn is_connected(&self) -> bool {
        unsafe {
            self.locked(|| self.at::<i64>(8).write_volatile(now()));
            now() - self.at::<i64>(16).read_volatile() < 1000 * 10_000
        }
    }
    fn put(&self, at: usize, text: &str) {
        assert!(text.len() <= SLOT - 4);
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), self.view.add(at + 4), text.len());
            self.at::<u32>(at).write_volatile(text.len() as u32);
        }
    }
    /// A message ending in ~: no answer.
    fn send(&self, text: &str) {
        self.locked(|| unsafe {
            let n = self.at::<u16>(4).read_volatile();
            self.at::<u16>(4).write_volatile(n + 1);
            self.put(128 + SLOT * (2 + usize::from(n)), text);
        });
    }
    /// None: no answer within a second.
    fn ask(&self, text: &str) -> Option<String> {
        unsafe {
            self.locked(|| {
                self.at::<i64>(8).write_volatile(now());
                self.put(128, text);
            });
            SetEvent(self.request);
            let got = WaitForSingleObject(self.response, 1000);
            ResetEvent(self.response);
            if got != WAIT_OBJECT_0 {
                return None;
            }
            let n = self.at::<u32>(128 + SLOT).read_volatile() as usize;
            let answer = std::slice::from_raw_parts(self.view.add(128 + SLOT + 4), n).to_vec();
            self.at::<u32>(128 + SLOT).write_volatile(0);
            Some(String::from_utf8(answer).unwrap())
        }
    }
}

/// Remembers what it was told.
#[derive(Default)]
struct Heard {
    texts: Vec<String>,
    taken: Vec<bool>,
    slow: Option<Duration>,
}

struct Listener(Arc<Mutex<Heard>>);

impl Game for Listener {
    fn say(&mut self, text: &str) -> String {
        let mut h = self.0.lock().unwrap();
        h.texts.push(text.into());
        let slow = h.slow.take();
        drop(h);
        if let Some(t) = slow {
            std::thread::sleep(t);
        }
        format!("<{text}>")
    }
    fn needs_config(&self) -> bool {
        true
    }
    fn taken(&mut self, by_another: bool) {
        self.0.lock().unwrap().taken.push(by_another);
    }
}

struct Served {
    name: String,
    heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Served {
    fn start(name: &str) -> Self {
        let name = format!("Local\\TFARVOICETEST_{}_{name}", std::process::id());
        let (heard, stop) = (Arc::<Mutex<Heard>>::default(), Arc::new(AtomicBool::new(false)));
        let bridge = Bridge::open(&name).unwrap();
        let (h, s) = (heard.clone(), stop.clone());
        let thread = std::thread::spawn(move || bridge.serve(&mut Listener(h), &s));
        Self { name, heard, stop, thread: Some(thread) }
    }
    fn until(&self, what: &str, f: impl Fn(&Heard) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !f(&self.heard.lock().unwrap()) {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn end(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.join().unwrap();
        }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.end();
    }
}

fn connected(s: &Served) -> Dll {
    let dll = Dll::open(&s.name).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while !dll.is_connected() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
    dll
}

#[test]
fn questions_messages_and_the_end_of_a_mission() {
    let mut s = Served::start("talk");
    let dll = connected(&s);
    assert_eq!(dll.ask("TS_INFO\tPING").as_deref(), Some("<TS_INFO\tPING>"));
    assert_eq!(dll.ask("Jürgen €").as_deref(), Some("<Jürgen €>"));
    let long = "x".repeat(SLOT - 4);
    assert_eq!(dll.ask(&long).map(|a| a.len()), Some(SLOT - 4), "cut to what fits");
    assert_eq!(unsafe { dll.at::<u8>(24).read_volatile() }, 1, "TFAR is asked for its settings");

    // Messages first, in their order, then the question that came after them.
    s.heard.lock().unwrap().texts.clear();
    dll.locked(|| {}); // the program isn't in the middle of something
    for i in 0..200 {
        dll.send(&format!("m{i}~"));
    }
    dll.ask("then this").unwrap();
    let expected: Vec<String> = (0..200).map(|i| format!("m{i}~")).chain(["then this".into()]).collect();
    assert_eq!(s.heard.lock().unwrap().texts, expected);

    // TFAR's DLL wipes the queue after MISSIONEND, maybe before we saw it.
    s.heard.lock().unwrap().texts.clear();
    dll.locked(|| unsafe {
        dll.at::<i64>(8).write_volatile(0);
        dll.at::<u16>(4).write_volatile(0);
    });
    s.until("the mission's end is noticed", |h| h.texts == ["MISSIONEND~"]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.heard.lock().unwrap().texts.len(), 1, "once");

    // The program ends: the game notices at once, and can go on when it is started again.
    s.end();
    assert!(!dll.is_connected());
}

#[test]
fn a_late_answer_is_not_the_answer_to_the_next_question() {
    let s = Served::start("late");
    let dll = connected(&s);
    s.heard.lock().unwrap().slow = Some(Duration::from_millis(1200));
    assert_eq!(dll.ask("first"), None, "the game gave up");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(dll.ask("second").as_deref(), Some("<second>"));
}

#[test]
fn the_game_dies_with_the_mutex() {
    let s = Served::start("dies");
    let dll = connected(&s);
    std::thread::spawn(move || {
        let dll = dll;
        unsafe { WaitForSingleObject(dll.mutex, 500) };
        // The thread ends without giving it back.
    })
    .join()
    .unwrap();
    // The program takes it over; a new game gets on with it.
    std::thread::sleep(Duration::from_millis(100));
    let again = Dll::open(&s.name).unwrap();
    assert_eq!(again.ask("hello").as_deref(), Some("<hello>"));
}

#[test]
fn never_together_with_teamspeak() {
    let s = Served::start("both");
    let dll = connected(&s);
    let teamspeak = Arc::new(AtomicBool::new(true));
    let running = teamspeak.clone();
    let plugin = dll;
    let thread = std::thread::spawn(move || {
        let plugin = plugin;
        while running.load(Ordering::Relaxed) {
            plugin.locked(|| unsafe { plugin.at::<i64>(16).write_volatile(now()) });
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    s.until("TeamSpeak is noticed", |h| h.taken == [true]);
    s.heard.lock().unwrap().texts.clear();
    dll.send("for TeamSpeak~");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(s.heard.lock().unwrap().texts.is_empty(), "nothing is taken away from it");
    teamspeak.store(false, Ordering::Relaxed);
    thread.join().unwrap();
    s.until("and that it is gone", |h| h.taken == [true, false]);
    assert_eq!(connected(&s).ask("hello").as_deref(), Some("<hello>"));
}
