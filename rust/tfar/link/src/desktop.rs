//! The programs on the Windows desktop: the icon next to the clock, the window, starting with
//! Windows, and running only once.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowExW, GetCursorPos, GetMessageW, HICON, ICON_BIG, MB_ICONERROR, MF_SEPARATOR, MF_STRING,
    MSG, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SMTO_ABORTIFHUNG,
    SW_SHOWNORMAL, SendMessageTimeoutW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_DESTROY, WM_GETICON, WM_LBUTTONUP, WM_RBUTTONUP, WM_SETICON, WNDCLASSW,
};

use crate::icon::{Colour, draw};

const FROM_ICON: u32 = WM_APP + 1;
const CHANGE: u32 = WM_APP + 2;
const QUIT: u32 = WM_APP + 3;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// How the icon looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub colour: Colour,
    pub crossed: bool,
    /// Shown when the mouse is over it.
    pub tip: String,
}

/// A line of the icon's menu. None: a separator.
pub type Item = Option<(&'static str, Box<dyn Fn()>)>;

struct Tray {
    items: Vec<Item>,
    look: Look,
    icon: HICON,
    restarted: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Reaches the icon from any thread.
#[derive(Debug, Clone, Copy)]
pub struct Handle(isize);

impl Handle {
    pub fn show(&self, look: Look) {
        let boxed = Box::into_raw(Box::new(look));
        // SAFETY: the window takes the box, or we take it back.
        unsafe {
            if PostMessageW(self.0 as HWND, CHANGE, 0, boxed as LPARAM) == 0 {
                drop(Box::from_raw(boxed));
            }
        }
    }

    pub fn quit(&self) {
        // SAFETY: at worst there is no such window any more.
        unsafe { PostMessageW(self.0 as HWND, QUIT, 0, 0) };
    }
}

fn notify(window: HWND, what: u32) {
    TRAY.with_borrow(|t| {
        let Some(t) = t else { return };
        // SAFETY: plain data; an all-zero structure is valid.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = window;
        data.uID = 1;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = FROM_ICON;
        data.hIcon = t.icon;
        let tip = wide(&t.look.tip);
        let length = tip.len().min(data.szTip.len()) - 1;
        data.szTip[..length].copy_from_slice(&tip[..length]);
        // SAFETY: data is complete.
        unsafe { Shell_NotifyIconW(what, &raw const data) };
    });
}

fn make_icon(size: usize, colour: Colour, crossed: bool) -> HICON {
    let pixels = draw(size, colour, crossed);
    let mask = vec![0u8; size.div_ceil(16) * 2 * size];
    // SAFETY: both buffers have the size that belongs to these numbers.
    unsafe { CreateIcon(GetModuleHandleW(ptr::null()), size as i32, size as i32, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
}

/// For the taskbar, Edge blows up the small picture of a page's icon. This gives our windows a
/// sharp one, and keeps looking because Edge puts its own back whenever the page loads.
pub fn sharpen_windows(title: &'static str, colour: Colour) {
    std::thread::spawn(move || {
        let (class, title) = (wide("Chrome_WidgetWin_1"), wide(title));
        // Twice as large as on a normal taskbar.
        let icon = make_icon(48, colour, false);
        loop {
            let mut window: HWND = ptr::null_mut();
            loop {
                // SAFETY: the texts live long enough, and a window that is gone does no harm.
                unsafe {
                    window = FindWindowExW(ptr::null_mut(), window, class.as_ptr(), title.as_ptr());
                    if window.is_null() {
                        break;
                    }
                    let mut now = 0;
                    SendMessageTimeoutW(window, WM_GETICON, ICON_BIG as WPARAM, 0, SMTO_ABORTIFHUNG, 200, &raw mut now);
                    if now != icon as usize {
                        SendMessageTimeoutW(window, WM_SETICON, ICON_BIG as WPARAM, icon as LPARAM, SMTO_ABORTIFHUNG, 200, ptr::null_mut());
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(700));
        }
    });
}

fn menu(window: HWND) {
    // SAFETY: the menu is ours, and gone at the end.
    let picked = unsafe {
        let menu = CreatePopupMenu();
        TRAY.with_borrow(|t| {
            for (i, item) in t.iter().flat_map(|t| &t.items).enumerate() {
                match item {
                    Some((text, _)) => AppendMenuW(menu, MF_STRING, i + 1, wide(text).as_ptr()),
                    None => AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()),
                };
            }
        });
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&raw mut at);
        // Otherwise the menu stays open when the user clicks elsewhere.
        SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, at.x, at.y, 0, window, ptr::null());
        DestroyMenu(menu);
        picked
    };
    if picked > 0 {
        run_item(picked as usize - 1);
    }
}

fn run_item(i: usize) {
    TRAY.with_borrow(|t| {
        if let Some(Some((_, action))) = t.as_ref().and_then(|t| t.items.get(i)) {
            action();
        }
    });
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        FROM_ICON => match l as u32 {
            WM_LBUTTONUP => run_item(0),
            WM_RBUTTONUP => menu(window),
            _ => {}
        },
        CHANGE => {
            // SAFETY: from Handle::show.
            let look = unsafe { *Box::from_raw(l as *mut Look) };
            let old = TRAY.with_borrow_mut(|t| {
                let t = t.as_mut().filter(|t| t.look != look)?;
                t.look = look;
                Some(std::mem::replace(&mut t.icon, make_icon(32, t.look.colour, t.look.crossed)))
            });
            if let Some(old) = old {
                notify(window, NIM_MODIFY);
                // SAFETY: replaced, so no longer used.
                unsafe { DestroyIcon(old) };
            }
        }
        QUIT => {
            notify(window, NIM_DELETE);
            // SAFETY: our own window.
            unsafe { DestroyWindow(window) };
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        m if TRAY.with_borrow(|t| t.as_ref().is_some_and(|t| t.restarted == m)) => notify(window, NIM_ADD),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}

/// Shows the icon and runs its menu on this thread, until `Handle::quit`. The first item also
/// answers a click on the icon.
pub fn tray(items: Vec<Item>, look: Look, ready: impl FnOnce(Handle)) {
    let class = wide("TfarVoiceTray");
    let icon = make_icon(32, look.colour, look.crossed);
    // SAFETY: the usual message loop; class and window live as long as it runs.
    unsafe {
        let restarted = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        TRAY.set(Some(Tray { items, look, icon, restarted }));
        let mut c: WNDCLASSW = std::mem::zeroed();
        c.lpfnWndProc = Some(on_message);
        c.hInstance = GetModuleHandleW(ptr::null());
        c.lpszClassName = class.as_ptr();
        RegisterClassW(&raw const c);
        let window =
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), c.hInstance, ptr::null());
        notify(window, NIM_ADD);
        ready(Handle(window as isize));
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&raw mut m, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&raw const m);
            DispatchMessageW(&raw const m);
        }
    }
}

/// Whether somebody can see our windows. Without anyone logged in, a window would wait forever.
fn on_a_desktop() -> bool {
    const VISIBLE: u32 = 1;
    // SAFETY: plain data, and the size belongs to it.
    unsafe {
        let mut about: USEROBJECTFLAGS = std::mem::zeroed();
        let size = size_of::<USEROBJECTFLAGS>() as u32;
        let known = GetUserObjectInformationW(GetProcessWindowStation(), UOI_FLAGS, (&raw mut about).cast(), size, ptr::null_mut());
        known == 0 || about.dwFlags & VISIBLE != 0
    }
}

/// Opens a page as a window of its own (Edge is on every Windows), or else in the browser.
pub fn open_window(url: &str) {
    if !on_a_desktop() {
        return;
    }
    let edge = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"].iter().find_map(|v| {
        let path = PathBuf::from(std::env::var_os(v)?).join("Microsoft\\Edge\\Application\\msedge.exe");
        path.is_file().then_some(path)
    });
    if let Some(edge) = edge {
        let window = std::process::Command::new(edge).arg(format!("--app={url}")).arg("--window-size=1000,760").spawn();
        if window.is_ok() {
            return;
        }
    }
    let (open, url) = (wide("open"), wide(url));
    // SAFETY: both texts live long enough.
    unsafe { ShellExecuteW(ptr::null_mut(), open.as_ptr(), url.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL) };
}

/// For when nothing else can tell the user.
pub fn show_error(title: &str, text: &str) {
    if !on_a_desktop() {
        return;
    }
    let (title, text) = (wide(title), wide(text));
    // SAFETY: both texts live long enough.
    unsafe { MessageBoxW(ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// Makes sure the program runs once per folder. Keep the file; None: it is running already.
#[must_use]
pub fn only_one(folder: &Path) -> Option<File> {
    let _ = std::fs::create_dir_all(folder);
    File::options().create(true).truncate(false).write(true).share_mode(0).open(folder.join("running")).ok()
}

fn command_line(args: &str) -> Option<String> {
    Some(format!("\"{}\" --background{args}", std::env::current_exe().ok()?.display()))
}

/// Whether this program, at this place, starts with Windows.
#[must_use]
pub fn starts_with_windows(name: &str, args: &str) -> bool {
    let (key, value) = (wide(RUN_KEY), wide(name));
    let mut text = vec![0u16; 1024];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: the buffer is as long as said.
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, ptr::null_mut(), text.as_mut_ptr().cast(), &raw mut size)
    };
    let length = text.iter().position(|c| *c == 0).unwrap_or(0);
    found == 0 && Some(String::from_utf16_lossy(&text[..length])) == command_line(args)
}

pub fn start_with_windows(name: &str, args: &str, on: bool) -> Result<(), String> {
    let (key, value) = (wide(RUN_KEY), wide(name));
    // SAFETY: the texts live long enough, and the size belongs to the last one.
    let result = unsafe {
        if on {
            let line = wide(&command_line(args).ok_or("this program doesn't know where it is")?);
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, line.as_ptr().cast(), (line.len() * 2) as u32)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr())
        }
    };
    let gone = !on && result == 2;
    if result == 0 || gone { Ok(()) } else { Err(std::io::Error::from_raw_os_error(result as i32).to_string()) }
}

/// Starts this program once more, e.g. for a second voice server.
pub fn start_again(args: &[&str]) -> Result<(), String> {
    const DETACHED_PROCESS: u32 = 0x8;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(me).args(args).creation_flags(DETACHED_PROCESS).spawn().map(drop).map_err(|e| e.to_string())
}
