//! Real FPS, read from PresentMon (no injection into the game).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;

const PRESENTMON: &str = "PresentMon-2.6.0-x64.exe";
const HISTORY_MS: f32 = 60_000.0;

/// Averages, minimums, maximums and lows cover the last 60 seconds of frames.
#[derive(Clone, Default)]
pub struct Fps {
    pub current: Option<f32>,
    pub average: Option<f32>,
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub low_1: Option<f32>,
    pub low_01: Option<f32>,
    pub frame_time: Option<f32>,
    pub graph: Vec<f32>,
    pub status: String,
}

pub type Shared = Arc<Mutex<Fps>>;

static CHILD: Mutex<Option<Child>> = Mutex::new(None);

/// Stops PresentMon when FRAME closes.
pub fn stop() {
    let running = CHILD.lock().ok().and_then(|mut slot| slot.take());
    if let Some(mut child) = running {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn set_status(shared: &Shared, status: impl Into<String>) {
    if let Ok(mut fps) = shared.lock() {
        fps.status = status.into();
    }
}

fn spawn_presentmon() -> Result<Child, String> {
    // Look beside FRAME's own exe, then in the folder it was started from.
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent().filter(|_| cfg!(debug_assertions))?.join(PRESENTMON)));
    let path = beside
        .into_iter()
        .chain(std::env::current_dir().ok().map(|dir| dir.join(PRESENTMON)))
        .find(|path| path.is_file())
        .ok_or_else(|| format!("FPS unavailable: {PRESENTMON} was not found."))?;

    let mut command = Command::new(path);
    command
        .args([
            "--v1_metrics",
            "--output_stdout",
            "--no_console_stats",
            "--stop_existing_session",
            "--session_name",
            "FRAME",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }

    command
        .spawn()
        .map_err(|e| format!("FPS unavailable: could not start PresentMon ({e})."))
}

/// Process ID of the window in front.
#[cfg(windows)]
fn foreground_pid() -> Option<u32> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
    }

    let mut pid = 0;
    // SAFETY: plain Win32 calls; `pid` is a valid place to write.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    (pid != 0).then_some(pid)
}

#[cfg(not(windows))]
fn foreground_pid() -> Option<u32> {
    None
}

pub fn start(ctx: egui::Context) -> Shared {
    let shared = Shared::default();

    let mut child = match spawn_presentmon() {
        Ok(child) => child,
        Err(message) => {
            eprintln!("[fps] {message}");
            set_status(&shared, message);
            return shared;
        }
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return shared;
    };
    if let Ok(mut slot) = CHILD.lock() {
        *slot = Some(child);
    }
    set_status(&shared, "Waiting for frames. Click into your game.");
    eprintln!("[fps] PresentMon started.");

    let errors = shared.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            eprintln!("[fps] PresentMon says: {line}");
            if line.to_lowercase().contains("error") {
                set_status(&errors, format!("PresentMon: {line}"));
            }
        }
    });

    // One thread reads frames: (process ID, milliseconds since the last one).
    let (sender, receiver) = mpsc::channel::<(u32, f32)>();
    let ended = shared.clone();
    std::thread::spawn(move || {
        let mut columns = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let fields: Vec<&str> = line.split(',').collect();
            let Some((pid, ms)) = columns else {
                let find = |name: &str| fields.iter().position(|f| f.eq_ignore_ascii_case(name));
                columns = find("ProcessID").zip(find("msBetweenPresents"));
                eprintln!("[fps] output line: {line}");
                continue;
            };
            let frame = fields
                .get(pid)
                .and_then(|v| v.parse().ok())
                .zip(fields.get(ms).and_then(|v| v.parse::<f32>().ok()));
            if let Some(frame) = frame.filter(|f| f.1 > 0.0) {
                if sender.send(frame).is_err() {
                    break;
                }
            }
        }
        // Give the error reader a moment so its message is kept.
        std::thread::sleep(Duration::from_millis(500));
        eprintln!("[fps] PresentMon stopped sending data.");
        if let Ok(mut fps) = ended.lock() {
            if !fps.status.starts_with("PresentMon:") {
                fps.status = "PresentMon stopped. See the terminal.".into();
            }
        }
    });

    // Another works out the statistics twice a second.
    let output = shared.clone();
    std::thread::spawn(move || {
        let own = std::process::id();
        let mut target = 0;
        let mut frames: VecDeque<f32> = VecDeque::new();
        let mut total = 0.0;
        let mut last_frame = Instant::now();
        let (mut all, mut matched, mut report) = (0, 0, Instant::now());
        // Which program sent each frame in the last second.
        let mut recent: VecDeque<(Instant, u32)> = VecDeque::new();

        loop {
            std::thread::sleep(Duration::from_millis(250));

            let arrived: Vec<(u32, f32)> = receiver.try_iter().collect();
            let now = Instant::now();
            recent.extend(arrived.iter().map(|&(pid, _)| (now, pid)));
            while recent
                .front()
                .is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(1))
            {
                recent.pop_front();
            }

            // Only switch to a window that is drawing like a game, so opening
            // Task Manager or FRAME doesn't lose the game's readings.
            if let Some(pid) = foreground_pid().filter(|&p| p != own && p != target) {
                if recent.iter().filter(|(_, p)| *p == pid).count() >= 20 {
                    target = pid;
                    frames.clear();
                    total = 0.0;
                }
            }

            for (pid, ms) in arrived {
                all += 1;
                if pid == target {
                    matched += 1;
                    frames.push_back(ms);
                    total += ms;
                    last_frame = Instant::now();
                }
            }
            if report.elapsed() >= Duration::from_secs(5) {
                eprintln!(
                    "[fps] last 5s: {all} frames seen, {matched} from the front window (process {target})"
                );
                (all, matched, report) = (0, 0, Instant::now());
            }
            while total > HISTORY_MS {
                total -= frames.pop_front().unwrap_or(total);
            }

            let stats = statistics(&frames, last_frame.elapsed() < Duration::from_secs(2));
            if let Ok(mut fps) = output.lock() {
                let status = std::mem::take(&mut fps.status);
                *fps = stats;
                fps.status = if fps.current.is_some() {
                    "Reading FPS from the window in front.".into()
                } else {
                    status
                };
            }
            ctx.request_repaint();
        }
    });

    shared
}

fn statistics(frames: &VecDeque<f32>, live: bool) -> Fps {
    if !live || frames.is_empty() {
        return Fps::default();
    }

    // FPS for each whole second of frames, newest first.
    let mut seconds = Vec::new();
    let (mut count, mut time) = (0, 0.0);
    for ms in frames.iter().rev() {
        count += 1;
        time += ms;
        if time >= 1000.0 {
            seconds.push(count as f32 * 1000.0 / time);
            (count, time) = (0, 0.0);
        }
    }

    // "1% low" is the average FPS of the slowest 1% of frames.
    let mut slowest: Vec<f32> = frames.iter().copied().collect();
    slowest.sort_by(|a, b| b.total_cmp(a));
    let low = |divisor: usize| {
        let n = slowest.len() / divisor;
        (n > 0).then(|| n as f32 * 1000.0 / slowest[..n].iter().sum::<f32>())
    };

    // Current FPS covers only the last half second, so it reacts quickly.
    let (mut latest_count, mut latest_time) = (0, 0.0);
    for ms in frames.iter().rev() {
        latest_count += 1;
        latest_time += ms;
        if latest_time >= 500.0 {
            break;
        }
    }

    let total: f32 = frames.iter().sum();
    let graph: Vec<f32> = frames.iter().rev().take(120).rev().copied().collect();

    Fps {
        current: Some(latest_count as f32 * 1000.0 / latest_time),
        average: Some(frames.len() as f32 * 1000.0 / total),
        min: seconds.iter().copied().reduce(f32::min),
        max: seconds.iter().copied().reduce(f32::max),
        low_1: low(100),
        low_01: low(1000),
        frame_time: Some(latest_time / latest_count as f32),
        graph,
        status: String::new(),
    }
}