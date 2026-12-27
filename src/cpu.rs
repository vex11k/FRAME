//! CPU temperature and package power (Intel and AMD Ryzen) through PawnIO.

use std::ffi::c_void;
use std::time::Instant;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
    fn CreateMutexW(security: *const c_void, owned: i32, name: *const u16) -> isize;
    fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
    fn ReleaseMutex(handle: isize) -> i32;
}

type Open = unsafe extern "system" fn(*mut isize) -> i32;
type Load = unsafe extern "system" fn(isize, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(
    isize, *const u8, *const u64, usize, *mut u64, usize, *mut usize,
) -> i32;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub struct Cpu {
    handle: isize,
    execute: Execute,
    amd: bool,
    pci_lock: isize, // shared with other monitoring tools
    last: Option<(u32, Instant)>, // energy counter and when it was read
}

impl Cpu {
    /// None if PawnIO is unavailable or FRAME is not run as administrator.
    pub fn new() -> Option<Self> {
        let amd = std::env::var("PROCESSOR_IDENTIFIER").is_ok_and(|p| p.contains("AuthenticAMD"));
        let module = if amd { "AMDFamily17.bin" } else { "IntelMSR.bin" };
        let blob = std::env::current_exe()
            .ok()
            .and_then(|exe| std::fs::read(exe.parent()?.join(module)).ok())
            .or_else(|| std::fs::read(module).ok());
        let Some(blob) = blob else {
            eprintln!("[cpu] {module} not found.");
            return None;
        };
        let folder = std::env::var("ProgramFiles").ok()?;
        let path = wide(&format!("{folder}\\PawnIO\\PawnIOLib.dll"));

        // SAFETY: signatures follow PawnIOLib.h and the Windows API, and
        // each PawnIO function is checked to exist before use.
        unsafe {
            let library = LoadLibraryExW(path.as_ptr(), 0, 0x1100);
            if library == 0 {
                eprintln!("[cpu] PawnIO is not installed.");
                return None;
            }
            let find = |symbol: &[u8]| {
                let address = GetProcAddress(library, symbol.as_ptr());
                (!address.is_null()).then_some(address)
            };
            let open: Open = std::mem::transmute(find(b"pawnio_open\0")?);
            let load: Load = std::mem::transmute(find(b"pawnio_load\0")?);
            let execute: Execute = std::mem::transmute(find(b"pawnio_execute\0")?);

            let mut handle = 0;
            let status = open(&mut handle);
            if status < 0 {
                eprintln!("[cpu] Could not open PawnIO (0x{status:08X}). Run as administrator.");
                return None;
            }
            let status = load(handle, blob.as_ptr(), blob.len());
            if status < 0 {
                eprintln!("[cpu] Could not load {module} (0x{status:08X}).");
                return None;
            }
            eprintln!("[cpu] PawnIO ready ({module}).");
            let pci_lock = CreateMutexW(std::ptr::null(), 0, wide("Global\\Access_PCI").as_ptr());
            Some(Self { handle, execute, amd, pci_lock, last: None })
        }
    }

    fn call(&self, function: &[u8], input: u64) -> Option<u64> {
        let mut value = 0;
        let mut returned = 0;
        // SAFETY: one input and one output value, with matching lengths.
        let status = unsafe {
            (self.execute)(self.handle, function.as_ptr(), &input, 1, &mut value, 1, &mut returned)
        };
        (status >= 0 && returned == 1).then_some(value)
    }

    fn msr(&self, register: u64) -> Option<u64> {
        self.call(b"ioctl_read_msr\0", register)
    }

    fn amd_temperature(&self) -> Option<f32> {
        // SAFETY: waits for and releases our own mutex handle.
        let value = unsafe {
            if !matches!(WaitForSingleObject(self.pci_lock, 100), 0 | 0x80) {
                return None;
            }
            let value = self.call(b"ioctl_read_smn\0", 0x59800);
            ReleaseMutex(self.pci_lock);
            value?
        };
        let mut degrees = ((value >> 21) & 0x7FF) as f32 * 0.125;
        if value & (1 << 19) != 0 || (value >> 16) & 3 == 3 {
            degrees -= 49.0;
        }
        Some(degrees)
    }

    fn intel_temperature(&self) -> Option<f32> {
        // Reported as degrees below the CPU's limit.
        let limit = self.msr(0x1A2).map(|v| (v >> 16) & 0xFF).filter(|&v| v > 0)?;
        let status = self.msr(0x1B1).filter(|v| v & (1 << 31) != 0)?;
        Some(limit as f32 - ((status >> 16) & 0x7F) as f32)
    }

    /// (temperature in degrees C, package power in watts)
    pub fn read(&mut self) -> (Option<f32>, Option<f32>) {
        let temperature = if self.amd { self.amd_temperature() } else { self.intel_temperature() };
        let (unit_register, energy_register) =
            if self.amd { (0xC001_0299, 0xC001_029B) } else { (0x606, 0x611) };

        // Power is the change in the energy counter over time.
        let unit = self.msr(unit_register).map(|v| 0.5f64.powi(((v >> 8) & 0x1F) as i32));
        let now = self.msr(energy_register).map(|v| (v as u32, Instant::now()));
        let power = unit.zip(now).zip(self.last).map(|((unit, now), last)| {
            let joules = now.0.wrapping_sub(last.0) as f64 * unit;
            (joules / now.1.duration_since(last.1).as_secs_f64()) as f32
        });
        self.last = now;

        (temperature, power)
    }
}