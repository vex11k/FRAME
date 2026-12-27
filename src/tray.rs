//! Tray icon and Ctrl+Shift+F hotkey, using Windows directly.

use std::ptr::{null, null_mut};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use eframe::egui;

static START: Once = Once::new();
static READY: AtomicBool = AtomicBool::new(false);
static TOGGLE: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);

#[repr(C)]
struct Class {
    style: u32,
    proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
    class_extra: i32,
    window_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
struct IconData {
    size: u32,
    window: isize,
    id: u32,
    flags: u32,
    message: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon: isize,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    window: isize,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    x: i32,
    y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32,
        w: i32, h: i32, parent: isize, menu: isize, instance: isize, param: usize) -> isize;
    fn DefWindowProcW(window: isize, message: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(msg: *mut Msg, window: isize, min: u32, max: u32) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn RegisterHotKey(window: isize, id: i32, modifiers: u32, key: u32) -> i32;
    fn LoadIconW(instance: isize, name: usize) -> isize;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
    fn DestroyMenu(menu: isize) -> i32;
    fn TrackPopupMenu(menu: isize, flags: u32, x: i32, y: i32, reserved: i32, window: isize,
        rect: *const u8) -> i32;
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn SetForegroundWindow(window: isize) -> i32;
    fn FindWindowExW(parent: isize, after: isize, class: *const u16, name: *const u16) -> isize;
    fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
    fn ShowWindow(window: isize, command: i32) -> i32;
    fn GetWindowLongPtrW(window: isize, index: i32) -> isize;
    fn SetWindowLongPtrW(window: isize, index: i32, value: isize) -> isize;
    fn SetWindowPos(window: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn PostMessageW(window: isize, message: u32, w: usize, l: isize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(action: u32, data: *const IconData) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// FRAME's own main window.
fn main_window() -> Option<isize> {
    let title = wide("FRAME");
    let mut window = 0;
    loop {
        let mut pid = 0;
        // SAFETY: the title ends in NUL and `pid` is writable.
        unsafe {
            window = FindWindowExW(0, window, null(), title.as_ptr());
            if window == 0 {
                return None;
            }
            GetWindowThreadProcessId(window, &mut pid);
        }
        if pid == std::process::id() {
            return Some(window);
        }
    }
}

/// "Hidden" means off screen and off the taskbar, so egui keeps drawing the overlay.
fn show(visible: bool) {
    let Some(window) = main_window() else { return };
    let (tool, app) = (0x80, 0x40000);
    // SAFETY: plain calls on our own window.
    unsafe {
        ShowWindow(window, 0);
        let style = GetWindowLongPtrW(window, -20);
        let style = if visible { style & !tool | app } else { style & !app | tool };
        SetWindowLongPtrW(window, -20, style);
        let place = if visible { 100 } else { -30000 };
        SetWindowPos(window, 0, place, place, 0, 0, 0x1 | 0x4 | 0x10);
        ShowWindow(window, if visible { 9 } else { 8 });
        if visible {
            SetForegroundWindow(window);
        }
    }
}

fn icon_data(window: isize) -> IconData {
    // SAFETY: every field is a number or array, so zero is valid.
    let mut data: IconData = unsafe { std::mem::zeroed() };
    data.size = size_of::<IconData>() as u32;
    data.window = window;
    data.id = 1;
    data
}

unsafe extern "system" fn handle(window: isize, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: called by Windows for our own message window.
    unsafe {
        match (message, l as u32) {
            (0x312, _) => TOGGLE.store(true, SeqCst), // hotkey
            (0x8001, _) => crate::hotkey::register(window),
            (0x8000, 0x202) => show(true),            // left click
            (0x8000, 0x205) => {
                // right click
                let menu = CreatePopupMenu();
                AppendMenuW(menu, 0, 1, wide("Open FRAME").as_ptr());
                AppendMenuW(menu, 0, 2, wide("Exit").as_ptr());
                let mut at = [0; 2];
                GetCursorPos(&mut at);
                SetForegroundWindow(window);
                let choice = TrackPopupMenu(menu, 0x102, at[0], at[1], 0, window, null());
                DestroyMenu(menu);
                if choice == 1 {
                    show(true);
                } else if choice == 2 {
                    QUIT.store(true, SeqCst);
                    if let Some(main) = main_window() {
                        PostMessageW(main, 0x10, 0, 0);
                    }
                }
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

fn run(ctx: egui::Context) {
    let name = wide("FrameTray");
    let class = Class {
        style: 0,
        proc: handle,
        class_extra: 0,
        window_extra: 0,
        instance: 0,
        icon: 0,
        cursor: 0,
        background: 0,
        menu: null(),
        name: name.as_ptr(),
    };
    // SAFETY: the structures and strings outlive the calls that read them.
    unsafe {
        RegisterClassW(&class);
        let window = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, 0, 0, 0, 0);
        if window == 0 {
            eprintln!("[tray] Could not start.");
            return;
        }
        crate::hotkey::start(window);
        let mut data = icon_data(window);
        data.flags = 0x7;
        data.message = 0x8000;
        data.icon = { #[link(name = "kernel32")] unsafe extern "system" { fn GetModuleHandleW(name: *const u16) -> isize; } LoadIconW(GetModuleHandleW(null()), 1) };
        for (to, from) in data.tip.iter_mut().zip(wide("FRAME")) {
            *to = from;
        }
        READY.store(Shell_NotifyIconW(0, &data) != 0, SeqCst);

        let mut msg = Msg::default();
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            DispatchMessageW(&msg);
            ctx.request_repaint();
        }
    }
    let _ = null_mut::<u8>();
}

/// Call every frame.
pub fn update(ctx: &egui::Context, overlay: &mut bool) {
    START.call_once(|| {
        let ctx = ctx.clone();
        std::thread::spawn(move || run(ctx));
    });
    if TOGGLE.swap(false, SeqCst) {
        *overlay = !*overlay;
    }
    // Closing the window sends FRAME to the tray instead.
    if ctx.input(|i| i.viewport().close_requested()) && READY.load(SeqCst) && !QUIT.load(SeqCst) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        show(false);
    }
}

pub fn remove() {
    let title = wide("FrameTray");
    // SAFETY: finds our tray window and removes its icon.
    unsafe {
        let window = FindWindowExW(0, 0, title.as_ptr(), null());
        if window != 0 {
            Shell_NotifyIconW(2, &icon_data(window));
        }
    }
}