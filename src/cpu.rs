//! Intel CPU temperature and package power, read through the PawnIO driver.

use std::ffi::c_void;
use std::time::Instant;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
}

type Open = unsafe extern "system" fn(*mut isize) -> i32;
type Load = unsafe extern "system" fn(isize, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(
    isize, *const u8, *const u64, usize, *mut u64, usize, *mut usize,
) -> i32;

pub struct Cpu {
    handle: isize,
    execute: Execute,
    last: Option<(u32, Instant)>, // energy counter and when it was read
}

impl Cpu {
    /// None if PawnIO is unavailable, not run as administrator, or not Intel.
    pub fn new() -> Option<Self> {
        let blob = std::env::current_exe()
            .ok()
            .and_then(|exe| std::fs::read(exe.parent()?.join("IntelMSR.bin")).ok())
            .or_else(|| std::fs::read("IntelMSR.bin").ok());
        let Some(blob) = blob else {
            eprintln!("[cpu] IntelMSR.bin not found.");
            return None;
        };
        let folder = std::env::var("ProgramFiles").ok()?;
        let path: Vec<u16> = format!("{folder}\\PawnIO\\PawnIOLib.dll")
            .encode_utf16()
            .chain([0])
            .collect();

        // SAFETY: signatures follow PawnIOLib.h, and each function is
        // checked to exist before use.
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
                eprintln!("[cpu] Could not load IntelMSR.bin (0x{status:08X}).");
                return None;
            }
            eprintln!("[cpu] PawnIO ready.");
            Some(Self { handle, execute, last: None })
        }
    }

    fn msr(&self, register: u64) -> Option<u64> {
        let mut value = 0;
        let mut returned = 0;
        // SAFETY: one input and one output value, with matching lengths.
        let status = unsafe {
            (self.execute)(
                self.handle,
                b"ioctl_read_msr\0".as_ptr(),
                &register,
                1,
                &mut value,
                1,
                &mut returned,
            )
        };
        (status >= 0 && returned == 1).then_some(value)
    }

    /// (temperature in degrees C, package power in watts)
    pub fn read(&mut self) -> (Option<f32>, Option<f32>) {
        // Temperature is reported as degrees below the CPU's limit.
        let limit = self.msr(0x1A2).map(|v| (v >> 16) & 0xFF).filter(|&v| v > 0);
        let status = self.msr(0x1B1).filter(|v| v & (1 << 31) != 0);
        let temperature = limit
            .zip(status)
            .map(|(limit, v)| limit as f32 - ((v >> 16) & 0x7F) as f32);

        // Power is the change in the energy counter over time.
        let unit = self.msr(0x606).map(|v| 0.5f64.powi(((v >> 8) & 0x1F) as i32));
        let now = self.msr(0x611).map(|v| (v as u32, Instant::now()));
        let power = unit.zip(now).zip(self.last).map(|((unit, now), last)| {
            let joules = now.0.wrapping_sub(last.0) as f64 * unit;
            (joules / now.1.duration_since(last.1).as_secs_f64()) as f32
        });
        self.last = now;

        (temperature, power)
    }
}