//! Unpacks FRAME's helper files and offers the CPU sensor driver.

use std::path::Path;
use std::process::Command;

const PRESENTMON: &[u8] = include_bytes!("../PresentMon-2.6.0-x64.exe");
const MSR: &[u8] = include_bytes!("../IntelMSR.bin");
const AMD: &[u8] = include_bytes!("../AMDFamily17.bin");

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(window: isize, text: *const u16, title: *const u16, kind: u32) -> i32;
}

fn ask(text: &str, kind: u32) -> i32 {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY: both strings end in NUL.
    unsafe { MessageBoxW(0, wide(text).as_ptr(), wide("FRAME").as_ptr(), kind) }
}

pub fn run() {
    let Some(base) = std::env::var_os("ProgramFiles") else { return };
    let base = Path::new(&base);
    // Only admins can change files here, so they are safe to run as admin.
    let folder = base.join("FRAME");
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    for (name, bytes) in [("PresentMon-2.6.0-x64.exe", PRESENTMON), ("IntelMSR.bin", MSR), ("AMDFamily17.bin", AMD)] {
        let file = folder.join(name);
        let current = std::fs::read(&file).ok();
        if current.as_deref() != Some(bytes) && std::fs::write(&file, bytes).is_err() {
            return;
        }
    }
    if std::env::set_current_dir(&folder).is_err() {
        return;
    }

    let driver = base.join("PawnIO").join("PawnIOLib.dll");
    let intel = std::env::var("PROCESSOR_IDENTIFIER").is_ok_and(|p| p.contains("GenuineIntel") || p.contains("AuthenticAMD"));
    if !intel || driver.is_file() || folder.join("no-driver").exists() {
        return;
    }
    let question = "To show CPU temperature and power, FRAME can download and install \
        the PawnIO driver. Some anti-cheats may object to drivers.\n\nInstall it?";
    if ask(question, 0x24) != 6 {
        let _ = std::fs::write(folder.join("no-driver"), "");
        return;
    }
    install();
    if !driver.is_file() {
        ask("PawnIO was not installed. FRAME will work without CPU temperature and power.", 0x30);
    }
}

fn install() {
    let script = "$ProgressPreference='SilentlyContinue'; \
        Invoke-WebRequest https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe -OutFile .\\PawnIO_setup.exe -UseBasicParsing; \
        if ((Get-AuthenticodeSignature .\\PawnIO_setup.exe).Status -eq 'Valid') { Start-Process .\\PawnIO_setup.exe '-install -silent' -Wait }; \
        Remove-Item .\\PawnIO_setup.exe";
    let Some(windows) = std::env::var_os("SystemRoot") else { return };
    let shell = Path::new(&windows).join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    let mut command = Command::new(shell);
    command.args(["-NoProfile", "-Command", script]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    let _ = command.status();
}