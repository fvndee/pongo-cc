//! NVIDIA NVML clock offsets, P0 only. No voltage, firmware, or power-limit changes.
//! ABI: NVIDIA nvml.h (nvmlClockOffset_v1, NVML_CLOCK_GRAPHICS and NVML_CLOCK_MEM).
use crate::{
    Result,
    performance::{self, Setting},
};
use libloading::Library;
use serde::Serialize;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    io::{self, Write},
    path::Path,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

pub const TEMP_LIMIT: u32 = 82;
type Dev = *mut c_void;
type Status = i32;
type ClockFn = unsafe extern "C" fn(Dev, *mut Offset) -> Status;
type Shutdown = unsafe extern "C" fn() -> Status;
type Temp = unsafe extern "C" fn(Dev, u32, *mut u32) -> Status;
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[repr(C)]
pub struct Offset {
    version: u32,
    domain: u32,
    pstate: u32,
    pub current: i32,
    pub min: i32,
    pub max: i32,
}
impl Offset {
    fn new(domain: u32) -> Self {
        Self {
            version: (1 << 24) | size_of::<Self>() as u32,
            domain,
            ..Default::default()
        }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Info {
    pub name: String,
    pub temperature: u32,
    pub core: Offset,
    pub memory: Offset,
}
fn check(code: i32) -> Result<()> {
    match code {
        0 => Ok(()),
        2 => Err("NVML menolak parameter atau P0".into()),
        3 => Err("Operasi ini tidak didukung GPU atau driver".into()),
        4 => Err("Driver menolak izin NVML".into()),
        9 => Err("Driver NVIDIA belum aktif".into()),
        18 => Err("Versi driver dan NVML berbeda".into()),
        25 => Err("Versi struktur NVML tidak didukung".into()),
        _ => Err(format!("Kesalahan NVML {code}")),
    }
}
struct Driver {
    _lib: Library,
    dev: Dev,
    shutdown: Shutdown,
    get: ClockFn,
    set: Option<ClockFn>,
    temperature: Temp,
    name: String,
}
impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: after successful init, before unloading the library.
        unsafe {
            (self.shutdown)();
        }
    }
}
impl Driver {
    fn open(pci: Option<&str>, writing: bool) -> Result<Self> {
        let mut paths = vec![
            "/usr/lib/libnvidia-ml.so.1",
            "/usr/lib/x86_64-linux-gnu/libnvidia-ml.so.1",
        ];
        if !writing {
            paths.push("/usr/lib/wsl/lib/libnvidia-ml.so.1")
        }
        let path = paths
            .into_iter()
            .find(|p| Path::new(p).is_file())
            .ok_or("NVML tidak ditemukan. Periksa nvidia-utils.")?;
        // SAFETY: fixed system paths and C signatures from nvml.h. Symbols stay
        // alive in Driver. A device handle is obtained only after initialization.
        unsafe {
            let lib = Library::new(path).map_err(|e| e.to_string())?;
            macro_rules! api {
                ($name:literal,$ty:ty) => {
                    *lib.get::<$ty>($name.as_bytes())
                        .map_err(|_| format!("{} tidak tersedia", $name))?
                };
            }
            let init = api!("nvmlInit_v2", unsafe extern "C" fn() -> Status);
            let shutdown = api!("nvmlShutdown", Shutdown);
            let get = api!("nvmlDeviceGetClockOffsets", ClockFn);
            let set = if writing {
                Some(api!("nvmlDeviceSetClockOffsets", ClockFn))
            } else {
                None
            };
            let temperature = api!("nvmlDeviceGetTemperature", Temp);
            let by_bus = api!(
                "nvmlDeviceGetHandleByPciBusId_v2",
                unsafe extern "C" fn(*const c_char, *mut Dev) -> Status
            );
            let by_index = api!(
                "nvmlDeviceGetHandleByIndex_v2",
                unsafe extern "C" fn(u32, *mut Dev) -> Status
            );
            let name = api!(
                "nvmlDeviceGetName",
                unsafe extern "C" fn(Dev, *mut c_char, u32) -> Status
            );
            check(init())?;
            let mut d = Self {
                _lib: lib,
                dev: ptr::null_mut(),
                shutdown,
                get,
                set,
                temperature,
                name: String::new(),
            };
            if let Some(address) = pci {
                let id = CString::new(address).map_err(|e| e.to_string())?;
                check(by_bus(id.as_ptr(), &mut d.dev))?;
            } else if !writing {
                check(by_index(0, &mut d.dev))?;
            }
            if d.dev.is_null() {
                return Err("GPU tidak teridentifikasi".into());
            }
            let mut buf = [0u8; 128];
            check(name(d.dev, buf.as_mut_ptr().cast(), buf.len() as u32))?;
            d.name = CStr::from_bytes_until_nul(&buf)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            if writing && !d.name.contains("RTX 2050") {
                return Err("Model NVML bukan RTX 2050".into());
            }
            Ok(d)
        }
    }
}
trait Device {
    fn read(&self, domain: u32) -> Result<Offset>;
    fn write(&mut self, domain: u32, mhz: i32) -> Result<()>;
    fn temp(&self) -> Result<u32>;
}
impl Device for Driver {
    fn read(&self, domain: u32) -> Result<Offset> {
        let mut o = Offset::new(domain);
        // SAFETY: correct V1 ABI and an initialized NVML device.
        check(unsafe { (self.get)(self.dev, &mut o) })?;
        if o.min > o.max || !(o.min..=o.max).contains(&o.current) {
            return Err("Rentang NVML tidak valid".into());
        }
        Ok(o)
    }
    fn write(&mut self, domain: u32, mhz: i32) -> Result<()> {
        let mut o = Offset::new(domain);
        o.current = mhz;
        let set = self.set.ok_or("Sesi hanya baca")?;
        // SAFETY: V1 structure, a valid GPU handle, P0 and a checked offset.
        check(unsafe { set(self.dev, &mut o) })
    }
    fn temp(&self) -> Result<u32> {
        let mut t = 0;
        // SAFETY: sensor 0 (GPU), output points to one u32.
        check(unsafe { (self.temperature)(self.dev, 0, &mut t) })?;
        if !(1..=120).contains(&t) {
            return Err("Sensor suhu GPU tidak valid".into());
        }
        Ok(t)
    }
}
pub fn info() -> Result<Info> {
    let gpu = performance::nvidia(Path::new("/sys"));
    let d = Driver::open(gpu.as_ref().map(|g| g.pci.as_str()), false)?;
    Ok(Info {
        name: d.name.clone(),
        temperature: d.temp()?,
        core: d.read(0)?,
        memory: d.read(2)?,
    })
}

fn verify(d: &impl Device, domain: u32, wanted: i32) -> Result<()> {
    let got = d.read(domain)?.current;
    if got != wanted {
        return Err(format!(
            "NVML domain {domain} membaca {got} MHz, diminta {wanted} MHz"
        ));
    }
    Ok(())
}
fn restore(d: &mut impl Device, values: [i32; 2]) -> Result<()> {
    let mut errors = Vec::new();
    for (domain, value) in [2, 0].into_iter().zip([values[1], values[0]]) {
        if verify(d, domain, value).is_err()
            && let Err(e) = d
                .write(domain, value)
                .and_then(|_| verify(d, domain, value))
        {
            errors.push(e)
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" / "))
    }
}

struct Guard<'a, D: Device> {
    dev: &'a mut D,
    prior: [i32; 2],
    dirty: bool,
}
impl<D: Device> Drop for Guard<'_, D> {
    fn drop(&mut self) {
        if self.dirty {
            let _ = restore(self.dev, self.prior);
        }
    }
}
fn timed(
    d: &mut impl Device,
    target: [i32; 2],
    seconds: u32,
    mut power: impl FnMut() -> bool,
    mut tick: impl FnMut(Option<(u32, u32)>) -> Result<bool>,
) -> Result<String> {
    if !(5..=600).contains(&seconds)
        || !(0..=100).contains(&target[0])
        || !(0..=300).contains(&target[1])
        || target == [0, 0]
    {
        return Err(
            "Gunakan 0–100 MHz core, 0–300 MHz VRAM dan 5–600 detik. Untuk nol gunakan reset."
                .into(),
        );
    }
    let before = [d.read(0)?, d.read(2)?];
    for (v, o) in target.iter().zip(before) {
        if !(o.min..=o.max).contains(v) {
            return Err("Target di luar rentang NVML".into());
        }
    }
    let mut guard = Guard {
        dev: d,
        prior: before.map(|o| o.current),
        dirty: false,
    };
    // The parent might have cancelled while Polkit was still asking for credentials.
    if !tick(None)? {
        return Ok("Sesi dibatalkan sebelum penulisan.".into());
    }
    let start = Instant::now();
    let result = (|| -> Result<()> {
        loop {
            let remaining = seconds.saturating_sub(start.elapsed().as_secs() as u32);
            if remaining == 0 {
                break;
            }
            if !power() {
                return Err("Adaptor daya tidak terdeteksi".into());
            }
            let temp = guard.dev.temp()?;
            if temp >= TEMP_LIMIT {
                return Err(format!("Suhu GPU {temp} °C mencapai batas sesi"));
            }
            if !guard.dirty {
                guard.dirty = true;
                for ((domain, value), old) in [0, 2].into_iter().zip(target).zip(guard.prior) {
                    if value != old {
                        guard.dev.write(domain, value)?;
                    }
                    verify(guard.dev, domain, value)?;
                }
            } else {
                verify(guard.dev, 0, target[0])?;
                verify(guard.dev, 2, target[1])?;
            }
            if !tick(Some((remaining, temp)))? {
                break;
            }
        }
        Ok(())
    })();
    if guard.dirty {
        restore(guard.dev, guard.prior).map_err(|e| {
            format!("Pemulihan offset gagal: {e}. Hentikan beban dan periksa oc info.")
        })?;
        guard.dirty = false;
    }
    result?;
    Ok("Sesi selesai. Offset awal dipertahankan atau dipulihkan.".into())
}

pub fn run(sys: &Path, setting: Setting) -> Result<String> {
    let gpu = performance::nvidia(sys)
        .filter(|g| g.is_2050())
        .ok_or("Driver RTX 2050 tidak ditemukan")?;
    let _lock = performance::lock(&sys.join("bus/pci/devices").join(&gpu.pci))?;
    let mut d = Driver::open(Some(&gpu.pci), true)?;
    let Setting::Clock {
        core,
        memory,
        seconds,
    } = setting
    else {
        if !matches!(setting, Setting::ResetClock) {
            return Err("Permintaan OC tak valid".into());
        }
        for o in [d.read(0)?, d.read(2)?] {
            if !(o.min..=o.max).contains(&0) {
                return Err("NVML tidak mengizinkan reset ke nol.".into());
            }
        }
        restore(&mut d, [0, 0])?;
        return Ok("Offset core dan VRAM P0 kembali ke nol.".into());
    };
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        signal_hook::flag::register(sig, stop.clone()).map_err(|e| e.to_string())?;
    }
    timed(
        &mut d,
        [core, memory],
        seconds,
        || performance::ac_online(sys),
        |sample| {
            if stop.load(Ordering::Acquire) {
                return Ok(false);
            }
            if let Some((left, temp)) = sample {
                writeln!(io::stdout(), "~GPU P0 · {temp} °C · tersisa {left} dtk")
                    .map_err(|e| e.to_string())?;
            }
            // Only the unprivileged parent holds the write end. On any input,
            // HUP, signal interrupt or poll error, leave the restoration guard.
            let mut pipe = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout = if sample.is_some() { 500 } else { 0 };
            // SAFETY: one initialized pollfd lives throughout this bounded call.
            let result = unsafe { libc::poll(&mut pipe, 1, timeout) };
            Ok(result == 0 && !stop.load(Ordering::Acquire))
        },
    )
}
pub fn demo() -> Info {
    Info {
        name: "GeForce RTX 2050".into(),
        temperature: 48,
        core: Offset {
            max: 100,
            ..Offset::new(0)
        },
        memory: Offset {
            max: 300,
            ..Offset::new(2)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock {
        values: [i32; 2],
        writes: Vec<(u32, i32)>,
        reject_vram: bool,
        initial: Option<u32>,
        after_write: Option<u32>,
    }
    impl Mock {
        fn new() -> Self {
            Self {
                values: [-5, 15],
                writes: vec![],
                reject_vram: false,
                initial: Some(52),
                after_write: Some(53),
            }
        }
    }
    impl Device for Mock {
        fn read(&self, domain: u32) -> Result<Offset> {
            Ok(Offset {
                min: -100,
                max: if domain == 0 { 85 } else { 300 },
                current: self.values[(domain / 2) as usize],
                ..Offset::new(domain)
            })
        }
        fn write(&mut self, domain: u32, mhz: i32) -> Result<()> {
            self.writes.push((domain, mhz));
            if self.reject_vram && domain == 2 && mhz == 80 {
                return Err("driver refused".into());
            }
            self.values[(domain / 2) as usize] = mhz;
            Ok(())
        }
        fn temp(&self) -> Result<u32> {
            (if self.writes.is_empty() {
                self.initial
            } else {
                self.after_write
            })
            .ok_or("sensor".into())
        }
    }

    #[test]
    fn rejects_invalid_limits_and_cancel_before_authorization() {
        let mut m = Mock::new();
        for (goal, t) in [
            ([86, 0], 10),
            ([101, 1], 10),
            ([10, 301], 10),
            ([-1, 0], 10),
            ([0, 0], 10),
            ([1, 2], 4),
            ([1, 2], 601),
        ] {
            assert!(timed(&mut m, goal, t, || true, |_| Ok(false)).is_err());
        }
        assert!(timed(&mut m, [10, 80], 5, || true, |_| Ok(false)).is_ok());
        assert!(timed(&mut m, [10, 80], 5, || false, |_| Ok(true)).is_err());
        m.initial = Some(82);
        assert!(timed(&mut m, [10, 80], 5, || true, |_| Ok(true)).is_err());
        assert!(m.writes.is_empty());
    }
    #[test]
    fn cancel_or_pipe_failure_restores_prior_offsets() {
        for broken in [false, true] {
            let mut m = Mock::new();
            let result = timed(
                &mut m,
                [10, 80],
                5,
                || true,
                |sample| {
                    if sample.is_none() {
                        return Ok(true);
                    }
                    if broken {
                        Err("pipe".into())
                    } else {
                        Ok(false)
                    }
                },
            );
            assert_eq!(result.is_err(), broken);
            assert_eq!(m.values, [-5, 15]);
            assert_eq!(m.writes, [(0, 10), (2, 80), (2, 15), (0, -5)]);
        }
    }
    #[test]
    fn timeout_restores_nonzero_offsets() {
        let mut m = Mock::new();
        timed(
            &mut m,
            [10, 80],
            5,
            || true,
            |sample| {
                if sample.is_some() {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
                Ok(true)
            },
        )
        .unwrap();
        assert_eq!(m.writes, [(0, 10), (2, 80), (2, 15), (0, -5)]);
        assert_eq!(m.values, [-5, 15]);
    }

    #[test]
    fn driver_rejecting_second_offset_rolls_back_first() {
        let mut m = Mock::new();
        m.reject_vram = true;
        assert_eq!(
            timed(&mut m, [10, 80], 5, || true, |_| Ok(true)).unwrap_err(),
            "driver refused"
        );
        assert_eq!(m.values, [-5, 15]);
        assert_eq!(m.writes, [(0, 10), (2, 80), (0, -5)]);
    }
    #[test]
    fn losing_ac_restores_offsets() {
        let mut m = Mock::new();
        let mut powered = true;
        assert!(
            timed(
                &mut m,
                [10, 80],
                5,
                || std::mem::take(&mut powered),
                |_| Ok(true)
            )
            .is_err()
        );
        assert_eq!(m.values, [-5, 15]);
        assert_eq!(m.writes.len(), 4);
    }
    #[test]
    fn temperature_trip_or_sensor_loss_restores_offsets() {
        for temperature in [None, Some(82), Some(98)] {
            let mut m = Mock::new();
            m.after_write = temperature;
            assert!(timed(&mut m, [10, 80], 5, || true, |_| Ok(true)).is_err());
            assert_eq!(m.values, [-5, 15]);
            assert_eq!(m.writes.len(), 4);
        }
    }
}
