//! Clevo ABI on Linux x86_64. See README for the driver revisions.
use crate::{Result, hardware::Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::FileExt},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Request {
    Probe,
    Watch(u32),
    Auto,
    Profile(String),
    Timed(Policy, u32),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Policy {
    Fixed(u8),
    Curve([u8; 4]),
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Reading {
    pub temps: [u8; 2],
    pub duty: [u8; 2],
    pub rpm: [Option<u32>; 2],
    pub remaining: Option<u32>,
}

pub const PROFILES: [&str; 4] = ["quiet", "power_saving", "performance", "entertainment"];
pub const TEMPS: [u8; 4] = [45, 60, 72, 82];

impl Policy {
    pub fn target(&self, temp: u8) -> Result<u8> {
        let curve = match self {
            Self::Fixed(n) => [*n; 4],
            Self::Curve(points) => *points,
        };
        if !(50..=100).contains(&curve[0]) || curve[3] > 100 || !curve.is_sorted() {
            return Err("Kurva harus naik atau tetap, antara 50 dan 100%".into());
        }
        if !(10..=105).contains(&temp) {
            return Err("Suhu di luar rentang".into());
        }
        if temp >= 82 {
            return Ok(100);
        }
        let min = if temp >= 75 {
            90
        } else if temp >= 68 {
            75
        } else {
            50
        };
        let mut v = curve[0];
        for i in 1..4 {
            let step = TEMPS[i] - TEMPS[i - 1];
            let t = temp.saturating_sub(TEMPS[i - 1]).min(step);
            v += ((curve[i] - curve[i - 1]) as u16 * t as u16 / step as u16) as u8;
        }
        Ok(v.max(min))
    }
}

// The driver defines _IOR and _IOW with int32_t*, hence size 8 on x86_64.
// Only these fixed ioctl numbers are used. No raw port I/O or EC writes.
const CHECK: u64 = 0x8008ec05;
const INFO: u64 = 0x8008ed10;
const SPEED: u64 = 0x4008ee10;
const AUTO: u64 = 0x4008ee11;
const PROFILE: u64 = 0x4008ee15;
struct Device {
    file: File,
    restore: bool,
    ec: Option<File>,
}
impl Device {
    fn call(&self, cmd: u64, mut value: u32) -> Result<u32> {
        // SAFETY: file is held open and the above driver commands copy one u32.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), cmd, &mut value) };
        if rc < 0 {
            Err(io::Error::last_os_error().to_string())
        } else {
            Ok(value)
        }
    }
    fn open() -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tuxedo_io")
            .map_err(|e| e.to_string())?;
        // SAFETY: valid borrowed fd, no pointers.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("Sesi Clevo lain masih aktif".into());
        }
        let d = Self {
            file,
            restore: false,
            ec: File::open("/sys/kernel/debug/ec/ec0/io").ok(),
        };
        if d.call(CHECK, 0)? != 1 {
            return Err("Driver tidak mengenali Clevo".into());
        }
        Ok(d)
    }
    fn read(&self) -> Result<Reading> {
        let v = [self.call(INFO, 0)?, self.call(INFO + 1, 0)?];
        let mut rpm = [None; 2];
        if let Some(file) = &self.ec {
            let mut b = [0; 4];
            if file.read_exact_at(&mut b, 0xd0).is_ok() {
                for i in 0..2 {
                    let ticks = u16::from_be_bytes([b[2 * i], b[2 * i + 1]]);
                    rpm[i] = match ticks {
                        0 => Some(0),
                        65535 => None,
                        n => Some(2156220 / n as u32).filter(|&x| x <= 10000),
                    };
                }
            }
        }
        Ok(Reading {
            temps: v.map(|x| (x >> 16) as u8),
            duty: v.map(|x| (((x & 255) * 100 + 127) / 255) as u8),
            rpm,
            remaining: None,
        })
    }
    fn auto(&mut self) -> Result<()> {
        self.call(AUTO, 15)?;
        self.restore = false;
        Ok(())
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        if self.restore {
            let _ = self.auto();
        }
    }
}

fn report(r: &Reading) -> Result<()> {
    use std::io::Write;
    writeln!(io::stdout(), "@{}", serde_json::to_string(r).unwrap()).map_err(|e| e.to_string())
}
trait Fans {
    fn measure(&self) -> Result<Reading>;
    fn wait(&self) {}
    fn set(&mut self, n: u8) -> Result<()>;
    fn reset(&mut self) -> Result<()>;
}
impl Fans for Device {
    fn wait(&self) {
        thread::sleep(Duration::from_millis(900));
    }
    fn measure(&self) -> Result<Reading> {
        self.read()
    }
    fn set(&mut self, n: u8) -> Result<()> {
        let third = self.call(INFO + 2, 0)? & 255;
        let raw = (u32::from(n) * 255 + 50) / 100;
        self.restore = true;
        self.call(SPEED, raw | (raw << 8) | (third << 16))?;
        Ok(())
    }
    fn reset(&mut self) -> Result<()> {
        self.auto()
    }
}
fn session(
    dev: &mut impl Fans,
    p: &Policy,
    secs: u32,
    mut tick: impl FnMut(&Reading) -> Result<bool>,
) -> Result<String> {
    if !(5..=600).contains(&secs) {
        return Err("Durasi harus 5–600 detik".into());
    }
    let mut last: Option<u8> = None;
    let mut misses = 0;
    let mut attempted = false;
    let start = Instant::now();
    let result = (|| -> Result<()> {
        loop {
            let elapsed = start.elapsed().as_secs() as u32;
            if elapsed >= secs {
                break;
            }
            let mut r = dev.measure()?;
            r.remaining = Some(secs - elapsed);
            if !r.temps.iter().all(|v| (10..=105).contains(v)) {
                return Err("Kedua sensor suhu wajib valid".into());
            }
            if !tick(&r)? {
                break;
            }
            if let Some(wanted) = last {
                let failed =
                    r.duty.iter().any(|v| v.abs_diff(wanted) > 12) || r.rpm.contains(&Some(0));
                misses = if failed { misses + 1 } else { 0 };
                if misses >= 3 {
                    return Err("Respons kipas tidak sesuai".into());
                }
            }
            let heat = r.temps[0].max(r.temps[1]);
            let target = p.target(heat)?;
            if last.is_none_or(|n| target > n || n - target >= 3) {
                attempted = true;
                dev.set(target)?;
                last = Some(target);
            }
            dev.wait();
        }
        Ok(())
    })();
    if attempted {
        dev.reset()
            .map_err(|e| format!("GAGAL meminta Auto: {e}. Hentikan beban dan periksa kipas."))?;
    }
    result.map_err(|e| format!("{e}. Sesi dihentikan."))?;
    Ok("Sesi selesai. Kontrol diserahkan ke driver.".into())
}

pub fn run(req: Request, s: &Snapshot) -> Result<String> {
    if s.bios != "1.07.01TAX" {
        return Err("Versi BIOS tidak cocok dengan unit target 1.07.01TAX".into());
    }
    let mut d = Device::open()?;
    match req {
        Request::Probe => {
            report(&d.read()?)?;
            Ok("Sampel Clevo diterima.".into())
        }
        Request::Auto => {
            d.auto()?;
            Ok("Permintaan Auto dikirim.".into())
        }
        Request::Profile(name) => {
            let n = PROFILES
                .iter()
                .position(|&x| x == name)
                .ok_or("Profil tidak dikenal")?;
            d.call(PROFILE, n as u32)?;
            Ok(format!(
                "Profil {name} dikirim. Driver tidak menyediakan konfirmasi mode."
            ))
        }
        Request::Timed(_, _) | Request::Watch(_) => {
            let stop = Arc::new(AtomicBool::new(false));
            for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
                signal_hook::flag::register(sig, stop.clone()).map_err(|e| e.to_string())?;
            }
            // A byte or EOF from the controlling process ends the session.
            let flag = stop.clone();
            thread::spawn(move || {
                let _ = io::stdin().read(&mut [0]);
                flag.store(true, Ordering::Release);
            });
            if let Request::Watch(secs) = req {
                if !(5..=600).contains(&secs) {
                    return Err("Durasi harus 5–600 detik".into());
                }
                for n in (1..=secs).rev() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let mut r = d.read()?;
                    r.remaining = Some(n);
                    report(&r)?;
                    thread::sleep(Duration::from_secs(1));
                }
                return Ok("Pemantauan selesai. Tidak ada penulisan.".into());
            }
            let Request::Timed(p, secs) = req else {
                unreachable!()
            };
            session(&mut d, &p, secs, |r| {
                if stop.load(Ordering::Acquire) {
                    return Ok(false);
                }
                report(r)?;
                Ok(true)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curve_limits() {
        let p = Policy::Curve([50, 65, 85, 100]);
        assert_eq!(p.target(55), Ok(60));
        assert_eq!(Policy::Fixed(50).target(82), Ok(100));
        assert_eq!(Policy::Fixed(50).target(76), Ok(90));
        assert!(Policy::Fixed(0).target(40).is_err());
        assert!(Policy::Curve([60, 55, 75, 100]).target(55).is_err());
        assert!(p.target(255).is_err());
    }
    struct Fake {
        writes: Vec<u8>,
        reset: bool,
        fail: bool,
    }
    impl Fans for Fake {
        fn measure(&self) -> Result<Reading> {
            if self.fail && !self.writes.is_empty() {
                return Err("sensor".into());
            }
            Ok(Reading {
                temps: [62, 84],
                duty: [100; 2],
                rpm: [None; 2],
                remaining: None,
            })
        }
        fn set(&mut self, n: u8) -> Result<()> {
            self.writes.push(n);
            Ok(())
        }
        fn reset(&mut self) -> Result<()> {
            self.reset = true;
            Ok(())
        }
    }
    #[test]
    fn restore_on_sensor_loss_or_stop() {
        for fail in [true, false] {
            let mut d = Fake {
                writes: vec![],
                reset: false,
                fail,
            };
            let mut count = 0;
            let r = session(&mut d, &Policy::Fixed(55), 10, |_| {
                count += 1;
                Ok(count < 2)
            });
            assert_eq!(r.is_err(), fail);
            assert_eq!(d.writes, [100]);
            assert!(d.reset);
        }
    }
}
