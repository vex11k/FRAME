use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(window: isize, verb: *const u16, file: *const u16, args: *const u16,
        folder: *const u16, show: i32) -> isize;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn windows_folder() -> Option<PathBuf> {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer length is passed correctly.
    let length = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), 260) } as usize;
    (length > 0 && length < 260).then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..length])))
}

fn schtasks(windows: &Path) -> Command {
    let mut command = Command::new(windows.join("System32\\schtasks.exe"));
    command.creation_flags(0x0800_0000); // no console window
    command
}

pub fn run() {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(windows) = windows_folder() else { return };
    let Some(drive) = windows.parent() else { return };
    let Ok(me) = std::env::current_exe() else { return };
    let programs = drive.join("Program Files");
    let folder = programs.join("FRAME");
    let installed = folder.join("frame.exe");
    let current = std::fs::read(&me).ok();
    let same = current.is_some() && current == std::fs::read(&installed).ok();

    // SAFETY: takes no arguments.
    if unsafe { IsUserAnAdmin() } != 0 {
        // Don't trust settings that a non-admin program could have changed.
        let system = windows.join("System32");
        // SAFETY: this runs first in main, before any other threads start.
        unsafe {
            std::env::set_var("ProgramFiles", &programs);
            std::env::set_var("SystemRoot", &windows);
            std::env::set_var("windir", &windows);
            std::env::set_var("PATH", format!("{};{}", system.display(), windows.display()));
            for name in ["COR_ENABLE_PROFILING", "COR_PROFILER", "COR_PROFILER_PATH"] {
                std::env::remove_var(name);
            }
        }
        let has_task = schtasks(&windows)
            .args(["/query", "/tn", "FRAME"])
            .status()
            .is_ok_and(|s| s.success());
        if !same || !has_task || me != installed {
            let _ = std::fs::create_dir_all(&folder);
            if same || std::fs::copy(&me, &installed).is_ok() {
                register(&windows, &folder, &installed);
            }
        }
        return;
    }

    let started = same
        && schtasks(&windows)
            .args(["/run", "/tn", "FRAME"])
            .status()
            .is_ok_and(|s| s.success());
    if !started {
        let file = wide(&me.to_string_lossy());
        // SAFETY: both strings end in NUL.
        unsafe {
            ShellExecuteW(0, wide("runas").as_ptr(), file.as_ptr(), std::ptr::null(),
                std::ptr::null(), 1);
        }
    }
    std::process::exit(0);
}

fn register(windows: &Path, folder: &Path, exe: &Path) {
    let user = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    )
    .replace('&', "&amp;");
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Principals><Principal id="Author">
    <UserId>{user}</UserId>
    <LogonType>InteractiveToken</LogonType>
    <RunLevel>HighestAvailable</RunLevel>
  </Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command></Exec></Actions>
</Task>"#,
        exe.display()
    );
    let bytes: Vec<u8> = std::iter::once(0xFEFF)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let file = folder.join("task.xml");
    if std::fs::write(&file, bytes).is_ok() {
        let _ = schtasks(windows)
            .args(["/create", "/f", "/tn", "FRAME", "/xml"])
            .arg(&file)
            .status();
    }
}