//! Real system readings, collected on a background thread once a second.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use sysinfo::{Networks, System};

/// Where ping is measured to (Cloudflare's public DNS server).
pub const PING_TARGET: [u8; 4] = [1, 1, 1, 1];

/// `None` means there is no reading yet, or it could not be taken.
#[derive(Clone, Copy, Default)]
pub struct Readings {
    pub cpu_percent: Option<f32>,
    pub ram_percent: Option<f32>,
    pub ram_used_gb: Option<f32>,
    pub ram_total_gb: Option<f32>,
    pub down_mbps: Option<f32>,
    pub up_mbps: Option<f32>,
    pub ping_ms: Option<u32>,
    pub loss_percent: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub cpu_clock_ghz: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_clock_mhz: Option<f32>,
    pub gpu_fan_rpm: Option<u32>,
}

pub type Shared = Arc<Mutex<Readings>>;

/// Latest ping result and the share of the last 60 pings that were lost.
type Ping = Arc<Mutex<(Option<u32>, Option<f32>)>>;

fn start_ping() -> Ping {
    let shared = Ping::default();
    let output = shared.clone();

    std::thread::spawn(move || {
        let mut pings: VecDeque<bool> = VecDeque::new();
        loop {
            let ping_ms = ping(PING_TARGET);
            pings.push_back(ping_ms.is_some());
            if pings.len() > 60 {
                pings.pop_front();
            }
            let lost = pings.iter().filter(|&&ok| !ok).count();
            if let Ok(mut current) = output.lock() {
                *current = (ping_ms, Some(lost as f32 / pings.len() as f32 * 100.0));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });

    shared
}

pub fn start(ctx: egui::Context) -> Shared {
    let shared = Shared::default();
    let output = shared.clone();

    std::thread::spawn(move || {
        // Without system access there is nothing to read; values stay unavailable.
        let Ok(mut system) = System::new() else {
            return;
        };
        let Ok(mut networks) = Networks::new_with_refreshed_list() else {
            return;
        };
        let counters = gpu::Counters::new();
        let latest_ping = start_ping();
        let nvidia = gpu::Nvidia::new();
        let mut cpu = crate::cpu::Cpu::new();
        let amd = crate::amd::Amd::new();
        // CPU usage is a difference between two samples.
        system.refresh_cpu_usage();
        let mut last = Instant::now();

        loop {
            std::thread::sleep(Duration::from_millis(500));

            system.refresh_cpu_usage();
            system.refresh_memory();
            networks.refresh(true);
            let seconds = last.elapsed().as_secs_f32();
            last = Instant::now();

            // Use the busiest adapter, so virtual adapters aren't counted twice.
            let (down, up) = networks
                .iter()
                .map(|(_, data)| (data.received(), data.transmitted()))
                .max_by_key(|(down, up)| down.saturating_add(*up))
                .unwrap_or((0, 0));
            let mbps = |bytes: u64| bytes as f32 * 8.0 / 1_000_000.0 / seconds;

            let (ping_ms, loss_percent) = latest_ping.lock().map(|p| *p).unwrap_or_default();

            let total = system.total_memory();
            let used = system.used_memory();
            let gb = |bytes: u64| bytes as f32 / 1_073_741_824.0;

            let counted = counters.as_ref().map(|c| c.read()).unwrap_or_default();
            let sensors = gpu::sensors();
            let (cpu_temp_c, cpu_power_w) = cpu.as_mut().map(|c| c.read()).unwrap_or_default();
            let (amd_power, amd_hotspot) = amd.as_ref().map(|a| a.read()).unwrap_or_default();

            let readings = Readings {
                gpu_percent: counted.gpu_percent,
                gpu_power_w: nvidia.as_ref().and_then(|n| n.power_watts()).or(amd_power),
                gpu_hotspot_c: amd_hotspot,
                cpu_temp_c,
                cpu_power_w,
                cpu_clock_ghz: counted.cpu_clock_ghz,
                vram_used_gb: counted.vram_bytes.map(gb),
                gpu_temp_c: sensors.temp_c,
                gpu_clock_mhz: sensors.clock_mhz,
                gpu_fan_rpm: sensors.fan_rpm,
                cpu_percent: Some(system.global_cpu_usage()),
                ram_percent: (total > 0).then(|| used as f32 / total as f32 * 100.0),
                ram_used_gb: (total > 0).then(|| gb(used)),
                ram_total_gb: (total > 0).then(|| gb(total)),
                down_mbps: Some(mbps(down)),
                up_mbps: Some(mbps(up)),
                ping_ms,
                loss_percent,
            };

            if let Ok(mut current) = output.lock() {
                *current = readings;
            }
            ctx.request_repaint();
        }
    });

    shared
}

/// Sends one ping using the Windows ICMP API (no admin rights needed).
#[cfg(windows)]
fn ping(address: [u8; 4]) -> Option<u32> {
    use std::ffi::c_void;

    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(handle: isize) -> i32;
        fn IcmpSendEcho(
            handle: isize,
            destination: u32,
            request: *const c_void,
            request_size: u16,
            options: *const c_void,
            reply: *mut c_void,
            reply_size: u32,
            timeout_ms: u32,
        ) -> u32;
    }

    let data = [0u8; 32];
    // Aligned buffer, larger than one reply plus the data sent.
    let mut reply = [0u64; 32];

    // SAFETY: every pointer is valid for the size passed with it, and the
    // handle is closed before returning.
    let replies = unsafe {
        let handle = IcmpCreateFile();
        if handle == -1 {
            return None;
        }
        let replies = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(address),
            data.as_ptr().cast(),
            data.len() as u16,
            std::ptr::null(),
            reply.as_mut_ptr().cast(),
            std::mem::size_of_val(&reply) as u32,
            800,
        );
        IcmpCloseHandle(handle);
        replies
    };

    // The reply starts: address (u32), status (u32), round trip time (u32).
    let status = (reply[0] >> 32) as u32;
    let round_trip = reply[1] as u32;
    (replies > 0 && status == 0).then_some(round_trip)
}

#[cfg(not(windows))]
fn ping(_address: [u8; 4]) -> Option<u32> {
    None
}

/// GPU readings from the same Windows sources Task Manager draws on.
/// These work across graphics card brands; anything a driver does not report
/// stays `None`.
#[cfg(windows)]
mod gpu {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[derive(Default)]
    pub struct Sensors {
        pub temp_c: Option<f32>,
        pub clock_mhz: Option<f32>,
        pub fan_rpm: Option<u32>,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct AdapterInfo {
        handle: u32,
        luid_low: u32,
        luid_high: i32,
        sources: u32,
        precise_regions: i32,
    }

    #[repr(C)]
    struct EnumAdapters {
        count: u32,
        adapters: *mut AdapterInfo,
    }

    #[repr(C)]
    struct QueryInfo {
        handle: u32,
        kind: i32,
        data: *mut c_void,
        size: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct AdapterPerf {
        physical_index: u32,
        memory_frequency: u64,
        max_memory_frequency: u64,
        max_memory_frequency_oc: u64,
        memory_bandwidth: u64,
        pcie_bandwidth: u64,
        fan_rpm: u32,
        power: u32,
        temperature: u32, // tenths of a degree
        power_state_override: u8,
    }

    #[repr(C)]
    #[derive(Default)]
    struct NodePerf {
        node: u32,
        physical_index: u32,
        frequency: u64,
        max_frequency: u64,
        max_frequency_oc: u64,
        voltage: u32,
        voltage_max: u32,
        voltage_max_oc: u32,
        max_transition_latency: u64,
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn D3DKMTEnumAdapters2(args: *mut EnumAdapters) -> i32;
        fn D3DKMTQueryAdapterInfo(args: *mut QueryInfo) -> i32;
        fn D3DKMTCloseAdapter(handle: *const u32) -> i32;
    }

    const NODE_PERF: i32 = 61;
    const ADAPTER_PERF: i32 = 62;

    fn query<T>(handle: u32, kind: i32, data: &mut T) -> bool {
        let mut info = QueryInfo {
            handle,
            kind,
            data: (data as *mut T).cast(),
            size: size_of::<T>() as u32,
        };
        // SAFETY: `data` is writable and `size` matches it.
        unsafe { D3DKMTQueryAdapterInfo(&mut info) >= 0 }
    }

    /// Sensors of the first adapter that reports a temperature.
    pub fn sensors() -> Sensors {
        let mut list = [AdapterInfo::default(); 16];
        let mut request = EnumAdapters {
            count: list.len() as u32,
            adapters: list.as_mut_ptr(),
        };
        // SAFETY: `count` is the length of the array passed in.
        if unsafe { D3DKMTEnumAdapters2(&mut request) } < 0 {
            return Sensors::default();
        }

        let mut result = Sensors::default();
        for adapter in list.iter().take(request.count as usize) {
            let mut perf = AdapterPerf::default();
            if result.temp_c.is_none()
                && query(adapter.handle, ADAPTER_PERF, &mut perf)
                && perf.temperature > 0
            {
                result.temp_c = Some(perf.temperature as f32 / 10.0);
                result.fan_rpm = (perf.fan_rpm > 0).then_some(perf.fan_rpm);

                // Node 0 is normally the 3D engine.
                let mut node = NodePerf::default();
                if query(adapter.handle, NODE_PERF, &mut node) && node.frequency > 0 {
                    result.clock_mhz = Some(node.frequency as f32 / 1_000_000.0);
                }
            }
            // SAFETY: the handle came from the enumeration above.
            unsafe { D3DKMTCloseAdapter(&adapter.handle) };
        }
        result
    }

    #[repr(C)]
    struct CounterItem {
        name: *const u16,
        status: u32,
        value: f64,
    }

    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(source: *const u16, data: usize, query: *mut isize) -> u32;
        fn PdhAddEnglishCounterW(query: isize, path: *const u16, data: usize, counter: *mut isize)
        -> u32;
        fn PdhCollectQueryData(query: isize) -> u32;
        fn PdhGetFormattedCounterArrayW(
            counter: isize,
            format: u32,
            size: *mut u32,
            count: *mut u32,
            items: *mut CounterItem,
        ) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const c_void;
    }

    /// Power draw from NVIDIA's own library, which comes with their driver.
    pub struct Nvidia {
        device: *mut c_void,
        power_usage: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    }

    impl Nvidia {
        /// Returns None on PCs without an NVIDIA driver.
        pub fn new() -> Option<Self> {
            const SYSTEM32_ONLY: u32 = 0x800;
            let name: Vec<u16> = "nvml.dll".encode_utf16().chain([0]).collect();
            // SAFETY: each function is given the signature documented for NVML,
            // and is only used after checking that it was found.
            unsafe {
                let library = LoadLibraryExW(name.as_ptr(), 0, SYSTEM32_ONLY);
                if library == 0 {
                    return None;
                }
                let find = |symbol: &[u8]| {
                    let address = GetProcAddress(library, symbol.as_ptr());
                    (!address.is_null()).then_some(address)
                };
                let init: unsafe extern "system" fn() -> i32 =
                    std::mem::transmute(find(b"nvmlInit_v2\0")?);
                let by_index: unsafe extern "system" fn(u32, *mut *mut c_void) -> i32 =
                    std::mem::transmute(find(b"nvmlDeviceGetHandleByIndex_v2\0")?);
                let power_usage = std::mem::transmute::<
                    *const c_void,
                    unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
                >(find(b"nvmlDeviceGetPowerUsage\0")?);

                let mut device = null_mut();
                (init() == 0 && by_index(0, &mut device) == 0).then_some(Self {
                    device,
                    power_usage,
                })
            }
        }

        pub fn power_watts(&self) -> Option<f32> {
            let mut milliwatts = 0;
            // SAFETY: `device` came from NVML and the output is writable.
            let status = unsafe { (self.power_usage)(self.device, &mut milliwatts) };
            (status == 0).then_some(milliwatts as f32 / 1000.0)
        }
    }

    /// Readings taken from Windows performance counters.
    #[derive(Default)]
    pub struct Counted {
        pub gpu_percent: Option<f32>,
        pub vram_bytes: Option<u64>,
        pub cpu_clock_ghz: Option<f32>,
    }

    pub struct Counters {
        query: isize,
        engines: isize,
        vram: isize,
        performance: isize,
        frequency: isize,
    }

    impl Counters {
        pub fn new() -> Option<Self> {
            let mut query = 0;
            // SAFETY: `query` is a valid place to write the handle.
            if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
                return None;
            }
            let add = |path: &str| {
                let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
                let mut counter = 0;
                // SAFETY: the path ends in NUL and `counter` is writable.
                // A counter that fails to add stays 0 and reads as unavailable.
                unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) };
                counter
            };
            let counters = Self {
                query,
                engines: add(r"\GPU Engine(*)\Utilization Percentage"),
                vram: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                performance: add(r"\Processor Information(*)\% Processor Performance"),
                frequency: add(r"\Processor Information(*)\Processor Frequency"),
            };
            // Percentages need an earlier sample to compare against.
            // SAFETY: the query was opened above.
            unsafe { PdhCollectQueryData(query) };
            Some(counters)
        }

        pub fn read(&self) -> Counted {
            // SAFETY: the query stays open for as long as `self` exists.
            if unsafe { PdhCollectQueryData(self.query) } != 0 {
                return Counted::default();
            }

            // There is one entry per program per GPU engine. Add up the
            // programs on each engine, then show the busiest engine.
            let mut engines = std::collections::HashMap::<String, f64>::new();
            for (name, value) in values(self.engines) {
                if let Some(start) = name.find("_luid_") {
                    *engines.entry(name[start..].to_owned()).or_default() += value;
                }
            }
            let gpu = engines.values().copied().reduce(f64::max);

            let total = |counter| {
                values(counter)
                    .into_iter()
                    .find(|(name, _)| name == "_Total")
                    .map(|(_, value)| value)
            };
            // Current speed = base frequency x performance percentage.
            let clock = total(self.frequency)
                .zip(total(self.performance))
                .map(|(mhz, percent)| (mhz * percent / 100.0 / 1000.0) as f32);

            Counted {
                gpu_percent: gpu.map(|v| v.min(100.0) as f32),
                vram_bytes: values(self.vram)
                    .into_iter()
                    .map(|(_, v)| v as u64)
                    .max(),
                cpu_clock_ghz: clock.filter(|&ghz| ghz > 0.0),
            }
        }
    }

    /// Every instance of a counter, as (instance name, value).
    fn values(counter: isize) -> Vec<(String, f64)> {
        const DOUBLE_UNCAPPED: u32 = 0x200 | 0x8000;
        let (mut size, mut count) = (0, 0);
        // SAFETY: the first call only asks for the size; the second writes into
        // an aligned buffer at least that large. Names point into that buffer.
        unsafe {
            PdhGetFormattedCounterArrayW(
                counter, DOUBLE_UNCAPPED, &mut size, &mut count, null_mut(),
            );
            if size == 0 {
                return Vec::new();
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let items = buffer.as_mut_ptr().cast::<CounterItem>();
            if PdhGetFormattedCounterArrayW(
                counter, DOUBLE_UNCAPPED, &mut size, &mut count, items,
            ) != 0
            {
                return Vec::new();
            }
            std::slice::from_raw_parts(items, count as usize)
                .iter()
                .filter(|item| item.status <= 1)
                .map(|item| {
                    let mut length = 0;
                    while *item.name.add(length) != 0 {
                        length += 1;
                    }
                    let name = std::slice::from_raw_parts(item.name, length);
                    (String::from_utf16_lossy(name), item.value)
                })
                .collect()
        }
    }
}

#[cfg(not(windows))]
mod gpu {
    #[derive(Default)]
    pub struct Sensors {
        pub temp_c: Option<f32>,
        pub clock_mhz: Option<f32>,
        pub fan_rpm: Option<u32>,
    }

    pub fn sensors() -> Sensors {
        Sensors::default()
    }

    #[derive(Default)]
    pub struct Counted {
        pub gpu_percent: Option<f32>,
        pub vram_bytes: Option<u64>,
        pub cpu_clock_ghz: Option<f32>,
    }

    pub struct Nvidia;

    impl Nvidia {
        pub fn new() -> Option<Self> {
            None
        }

        pub fn power_watts(&self) -> Option<f32> {
            None
        }
    }

    pub struct Counters;

    impl Counters {
        pub fn new() -> Option<Self> {
            None
        }

        pub fn read(&self) -> Counted {
            Counted::default()
        }
    }
}