//! Remembers your overlay choices in %APPDATA%\FRAME\settings.txt.

use std::path::PathBuf;
use std::sync::Mutex;

use std::sync::atomic::Ordering::Relaxed;

use crate::{ACCENT, THEME, FrameApp, MODULE_COUNT, MODULES, Position};

/// What is on disk now. None until the settings have been loaded.
static SAVED: Mutex<Option<String>> = Mutex::new(None);

const POSITIONS: [Position; 8] = [
    Position::TopLeft,
    Position::TopMiddle,
    Position::TopRight,
    Position::MiddleLeft,
    Position::MiddleRight,
    Position::BottomLeft,
    Position::BottomMiddle,
    Position::BottomRight,
];

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("FRAME").join("settings.txt"))
}

/// Loads on the first call, then saves whenever something changes.
pub fn sync(app: &mut FrameApp) {
    let Some(path) = path() else { return };
    let Ok(mut saved) = SAVED.lock() else { return };

    if saved.is_none() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            apply(app, &text);
        }
        *saved = Some(encode(app));
        return;
    }

    let new = encode(app);
    if saved.as_deref() != Some(new.as_str()) {
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Err(e) = std::fs::write(&path, &new) {
            eprintln!("[settings] Could not save: {e}");
        }
        *saved = Some(new);
    }
}

fn encode(app: &FrameApp) -> String {
    let mut text = format!(
        "position={}\nopacity={}\ncompact={}\noverlay={}\n",
        app.position.label(),
        app.opacity,
        app.compact_overlay,
        app.overlay_enabled,
    );
    text += &format!("theme={}\naccent={}\n", THEME.load(Relaxed), ACCENT.load(Relaxed));
    for &i in &app.order {
        text += &format!("module={},{}\n", MODULES[i].name, app.enabled[i]);
    }
    text
}

fn apply(app: &mut FrameApp, text: &str) {
    let mut order = Vec::with_capacity(MODULE_COUNT);

    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key {
            "position" => {
                if let Some(p) = POSITIONS.into_iter().find(|p| p.label() == value) {
                    app.position = p;
                }
            }
            "opacity" => {
                if let Ok(v) = value.parse::<f32>() {
                    app.opacity = v.clamp(0.1, 1.0);
                }
            }
            "compact" => app.compact_overlay = value == "true",
            "overlay" => app.overlay_enabled = value == "true",
            "theme" => THEME.store(value.parse().unwrap_or(0), Relaxed),
            "accent" => ACCENT.store(value.parse().unwrap_or(0), Relaxed),
            "module" => {
                let Some((name, on)) = value.split_once(',') else { continue };
                if let Some(i) = MODULES.iter().position(|m| m.name == name) {
                    if !order.contains(&i) {
                        app.enabled[i] = on == "true";
                        order.push(i);
                    }
                }
            }
            _ => {}
        }
    }

    // Modules added in a newer version go at the end.
    for i in 0..MODULE_COUNT {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    app.order.copy_from_slice(&order);
}