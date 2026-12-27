//! The show/hide hotkey: chosen on the Settings page and saved.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};

use eframe::egui;

static MODS: AtomicU32 = AtomicU32::new(6); // Alt 1, Ctrl 2, Shift 4
static KEY: AtomicU32 = AtomicU32::new(0x77); // F8
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TAKEN: AtomicBool = AtomicBool::new(false);

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterHotKey(window: isize, id: i32, modifiers: u32, key: u32) -> i32;
    fn UnregisterHotKey(window: isize, id: i32) -> i32;
    fn PostMessageW(window: isize, message: u32, w: usize, l: isize) -> i32;
}

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("FRAME").join("hotkey.txt"))
}

pub fn start(window: isize) {
    if let Some(text) = path().and_then(|p| std::fs::read_to_string(p).ok()) {
        let mut parts = text.split_whitespace().filter_map(|v| v.parse::<u32>().ok());
        if let (Some(mods), Some(key)) = (parts.next(), parts.next()) {
            MODS.store(mods, SeqCst);
            KEY.store(key, SeqCst);
        }
    }
    WINDOW.store(window, SeqCst);
    register(window);
}

/// Must run on the thread that owns the window.
pub fn register(window: isize) {
    // SAFETY: plain calls on our own tray window.
    let ok = unsafe {
        UnregisterHotKey(window, 1);
        RegisterHotKey(window, 1, MODS.load(SeqCst) | 0x4000, KEY.load(SeqCst))
    };
    TAKEN.store(ok == 0, SeqCst);
}

fn name(key: u32) -> String {
    if key >= 0x70 {
        format!("F{}", key - 0x6F)
    } else {
        char::from(key as u8).to_string()
    }
}

pub fn picker(ui: &mut egui::Ui) {
    let (old_mods, old_key) = (MODS.load(SeqCst), KEY.load(SeqCst));
    let (mut mods, mut key) = (old_mods, old_key);

    ui.add_space(10.0);
    ui.label("Show / hide overlay hotkey");
    ui.horizontal(|ui| {
        for (bit, label) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift")] {
            let mut on = mods & bit != 0;
            if ui.checkbox(&mut on, label).changed() {
                mods ^= bit;
            }
        }
        egui::ComboBox::from_id_salt("hotkey_key")
            .selected_text(name(key))
            .show_ui(ui, |ui| {
                for k in (0x41..=0x5A).chain(0x70..=0x7A) {
                    ui.selectable_value(&mut key, k, name(k));
                }
            });
    });
    // A plain or Shift-only letter would get in the way of typing.
    if key < 0x70 && mods & 3 == 0 {
        mods |= 2;
    }
    if TAKEN.load(SeqCst) {
        ui.label("Another program uses that hotkey. Pick a different one.");
    }

    if (mods, key) != (old_mods, old_key) {
        MODS.store(mods, SeqCst);
        KEY.store(key, SeqCst);
        if let Some(p) = path() {
            if let Some(folder) = p.parent() {
                let _ = std::fs::create_dir_all(folder);
            }
            let _ = std::fs::write(p, format!("{mods} {key}"));
        }
        // SAFETY: asks the tray thread to register the new hotkey.
        unsafe { PostMessageW(WINDOW.load(SeqCst), 0x8001, 0, 0) };
    }
}