//! AMD GPU power and hotspot from atiadlxx.dll, which comes with AMD's driver.

use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
}

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
}

/// ADL asks the caller to supply its memory allocator.
unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
    unsafe { malloc(size as usize) }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Sensor {
    supported: i32,
    value: i32,
}

#[repr(C)]
struct LogData {
    size: i32,
    sensors: [Sensor; 256],
}

type Alloc = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "system" fn(Alloc, i32, *mut *mut c_void) -> i32;
type Count = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
type Query = unsafe extern "system" fn(*mut c_void, i32, *mut LogData) -> i32;

const ASIC_POWER: usize = 23; // watts
const HOTSPOT: usize = 27; // degrees C

pub struct Amd {
    context: *mut c_void,
    adapter: i32,
    query: Query,
}

impl Amd {
    /// Returns None if there is no AMD card that reports these sensors.
    pub fn new() -> Option<Self> {
        let name: Vec<u16> = "atiadlxx.dll".encode_utf16().chain([0]).collect();
        // SAFETY: signatures follow AMD's ADL headers, and every function
        // is checked to exist before it is used.
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), 0, 0x800); // System32 only
            if library == 0 {
                eprintln!("[gpu] AMD library not found.");
                return None;
            }
            let find = |symbol: &[u8]| {
                let address = GetProcAddress(library, symbol.as_ptr());
                (!address.is_null()).then_some(address)
            };
            let create: Create = std::mem::transmute(find(b"ADL2_Main_Control_Create\0")?);
            let count: Count = std::mem::transmute(find(b"ADL2_Adapter_NumberOfAdapters_Get\0")?);
            let query: Query = std::mem::transmute(find(b"ADL2_New_QueryPMLogData_Get\0")?);

            let mut context = std::ptr::null_mut();
            let status = create(allocate, 1, &mut context);
            if status != 0 {
                eprintln!("[gpu] AMD library did not start (code {status}).");
                return None;
            }
            let mut adapters = 0;
            count(context, &mut adapters);
            for adapter in 0..adapters {
                let amd = Self { context, adapter, query };
                let (power, hotspot) = amd.read();
                if power.is_some() || hotspot.is_some() {
                    eprintln!("[gpu] AMD adapter {adapter}: power {power:?} W, hotspot {hotspot:?} C");
                    return Some(amd);
                }
            }
            eprintln!("[gpu] AMD: no power or hotspot reported ({adapters} adapters).");
            None
        }
    }

    /// (power in watts, hotspot in degrees C)
    pub fn read(&self) -> (Option<f32>, Option<f32>) {
        let mut data = LogData {
            size: size_of::<LogData>() as i32,
            sensors: [Sensor { supported: 0, value: 0 }; 256],
        };
        // SAFETY: `data` has the layout ADL expects and is writable.
        if unsafe { (self.query)(self.context, self.adapter, &mut data) } != 0 {
            return (None, None);
        }
        let get = |i: usize| {
            let s = data.sensors[i];
            (s.supported != 0).then_some(s.value as f32)
        };
        (get(73).or_else(|| get(ASIC_POWER)), get(HOTSPOT))
    }
}
