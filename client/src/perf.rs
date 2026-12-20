//! The Performance tab: one sample a second, only while the tab is open. Memory is the same
//! "footprint" Activity Monitor shows; CPU is this process's share of one core; GPU numbers are
//! the whole Mac's (macOS keeps no per-app GPU figure); network comes from WebRTC's own stats.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString};

use crate::api::RT;
use crate::{Modal, State, call};

/// How many samples the sparklines keep.
pub const HISTORY: usize = 60;

#[derive(Clone, Default)]
pub struct Sample {
    pub ram: u64,
    pub cpu: f32,
    pub gpu: Option<f32>,
    pub gpu_mem: Option<u64>,
    pub net: Option<call::Net>,
    pub up_kbps: f32,
    pub down_kbps: f32,
}

#[repr(C)]
#[derive(Default)]
struct VmInfo {
    virtual_size: u64,
    region_count: i32,
    page_size: i32,
    resident_size: u64,
    resident_size_peak: u64,
    device: u64,
    device_peak: u64,
    internal: u64,
    internal_peak: u64,
    external: u64,
    external_peak: u64,
    reusable: u64,
    reusable_peak: u64,
    purgeable_volatile_pmap: u64,
    purgeable_volatile_resident: u64,
    purgeable_volatile_virtual: u64,
    compressed: u64,
    compressed_peak: u64,
    compressed_lifetime: u64,
    phys_footprint: u64,
}

#[repr(C)]
#[derive(Default)]
struct Rusage {
    utime: [i64; 2],
    stime: [i64; 2],
    rest: [i64; 14],
}

unsafe extern "C" {
    static mach_task_self_: u32;
    fn task_info(task: u32, flavor: u32, out: *mut VmInfo, count: *mut u32) -> i32;
    fn getrusage(who: i32, out: *mut Rusage) -> i32;
}

/// Physical footprint in bytes, as Activity Monitor's "Memory".
pub fn footprint() -> u64 {
    let mut info = VmInfo::default();
    let mut count = (size_of::<VmInfo>() / 4) as u32;
    // SAFETY: TASK_VM_INFO (22) fills at most `count` 32-bit words of `info`.
    let ok = unsafe { task_info(mach_task_self_, 22, &mut info, &mut count) } == 0;
    if ok { info.phys_footprint } else { 0 }
}

fn cpu_seconds() -> f64 {
    let mut r = Rusage::default();
    // SAFETY: RUSAGE_SELF (0) into a correctly sized struct.
    unsafe { getrusage(0, &mut r) };
    let t = |v: [i64; 2]| v[0] as f64 + v[1] as f64 / 1e6;
    t(r.utime) + t(r.stime)
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> *const c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *const c_void) -> u32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: *const c_void, allocator: *const c_void, options: u32) -> *mut c_void;
    fn IOObjectRelease(object: u32) -> i32;
}

/// Whole-Mac GPU busy % and memory in use, from the GPU driver's own statistics.
fn gpu() -> (Option<f32>, Option<u64>) {
    // SAFETY: plain IOKit registry reads; the matching dictionary is consumed by the lookup, the
    // service is released below, and the property comes back retained as a CFDictionary, which
    // is toll-free bridged to NSDictionary.
    let stats = unsafe {
        let service = IOServiceGetMatchingService(0, IOServiceMatching(c"IOAccelerator".as_ptr()));
        if service == 0 {
            return (None, None);
        }
        let key = NSString::from_str("PerformanceStatistics");
        let stats = IORegistryEntryCreateCFProperty(service, Retained::as_ptr(&key).cast(), std::ptr::null(), 0);
        IOObjectRelease(service);
        Retained::from_raw(stats.cast::<NSDictionary<NSString, AnyObject>>())
    };
    let Some(stats) = stats else { return (None, None) };
    let num = |key: &str| Some(stats.objectForKey(&NSString::from_str(key))?.downcast::<NSNumber>().ok()?.unsignedLongLongValue());
    (num("Device Utilization %").map(|v| v as f32), num("In use system memory"))
}

pub fn visible(s: &State) -> bool {
    s.modal == Modal::Settings && s.settings_tab == 1
}

/// Starts sampling; it stops by itself once the tab closes.
pub fn start(s: &mut State) {
    if s.perf_running {
        return;
    }
    s.perf_running = true;
    let h = s.handle.clone();
    RT.spawn(async move {
        let (mut t0, mut c0) = (Instant::now(), cpu_seconds());
        let mut last_net: Option<(Instant, call::Net)> = None;
        loop {
            let net = call::stats().await;
            let (ram, (gpu, gpu_mem)) = (footprint(), gpu());
            let (t1, c1) = (Instant::now(), cpu_seconds());
            let cpu = ((c1 - c0) / (t1 - t0).as_secs_f64() * 100.0) as f32;
            (t0, c0) = (t1, c1);
            let (mut up, mut down) = (0.0, 0.0);
            if let (Some((ta, a)), Some(b)) = (&last_net, &net) {
                let dt = (t1 - *ta).as_secs_f32().max(0.1);
                up = b.sent.saturating_sub(a.sent) as f32 * 8.0 / 1000.0 / dt;
                down = b.received.saturating_sub(a.received) as f32 * 8.0 / 1000.0 / dt;
            }
            last_net = net.clone().map(|n| (t1, n));
            let sample = Sample { ram, cpu, gpu, gpu_mem, net, up_kbps: up, down_kbps: down };
            let (tx, rx) = tokio::sync::oneshot::channel();
            h.update(move |s, _| {
                let on = visible(s);
                if on {
                    s.perf.push(sample);
                    if s.perf.len() > HISTORY {
                        s.perf.remove(0);
                    }
                } else {
                    s.perf_running = false;
                    s.perf.clear();
                }
                let _ = tx.send(on);
            });
            if !rx.await.unwrap_or(false) {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// Writes a memory report (footprint, CPU time and `vmmap -summary`) to ~/Library/Logs/Muhabbet
/// and shows it in Finder.
pub fn save_report(s: &mut State) {
    s.spawn(
        async {
            tokio::task::spawn_blocking(|| {
                let dir = dirs::home_dir().unwrap_or_default().join("Library/Logs/Muhabbet");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join(format!("memory-{}.txt", chrono::Local::now().format("%Y%m%d-%H%M%S")));
                let pid = std::process::id().to_string();
                let vmmap = std::process::Command::new("/usr/bin/vmmap").args(["-summary", &pid]).output();
                let vmmap = match vmmap {
                    Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
                    Err(e) => format!("vmmap failed: {e}"),
                };
                let report = format!("Muhabbet memory report\npid {pid}\nfootprint {:.1} MB\ncpu time {:.1} s\n\n{vmmap}", footprint() as f64 / 1048576.0, cpu_seconds());
                std::fs::write(&path, report).map_err(|e| e.to_string())?;
                let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&path).spawn();
                Ok::<_, String>(path)
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        |s, r, tx| match r {
            Ok(_) => s.toast("Memory report saved", tx),
            Err(e) => s.toast(format!("Couldn't save the report: {e}"), tx),
        },
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_footprint_and_cpu() {
        let ram = super::footprint();
        assert!(ram > 1 << 20 && ram < 1 << 40, "footprint {ram}");
        assert!(super::cpu_seconds() >= 0.0);
    }

    #[test]
    fn reads_gpu_statistics_without_a_subprocess() {
        let (busy, mem) = super::gpu();
        assert!(busy.is_some_and(|v| (0.0..=100.0).contains(&v)), "gpu busy {busy:?}");
        assert!(mem.is_some_and(|v| v > 1 << 20), "gpu memory {mem:?}");
    }
}
