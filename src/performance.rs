//! Kernel interfaces for CPU policy and PCI runtime PM. All paths are discovered
//! from the kernel again in the privileged helper. No user-supplied paths.
use crate::{
    Result,
    hardware::{change, read},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Setting {
    Turbo(bool),
    Limits(u32, u32),
    Epp(String),
    Governor(String),
    NvidiaAuto(bool),
    Clock {
        core: i32,
        memory: i32,
        seconds: u32,
    },
    ResetClock,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cpu {
    pub driver: String,
    pub turbo: Option<bool>,
    pub limits: Option<[u32; 2]>,
    pub governor: String,
    pub governors: Vec<String>,
    pub epp: String,
    pub preferences: Vec<String>,
    pub policies: usize,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Nvidia {
    pub pci: String,
    pub device: String,
    pub runtime: String,
    pub state: String,
    pub policy: String,
    pub displays: Vec<String>,
    pub driver: bool,
}
impl Nvidia {
    pub fn is_2050(&self) -> bool {
        self.driver && self.device == "0x25ad"
    }
    pub fn usable(&self) -> bool {
        self.is_2050()
            && matches!(self.policy.as_str(), "auto" | "on")
            && matches!(
                self.runtime.as_str(),
                "active" | "suspended" | "suspending" | "resuming"
            )
    }
}

fn entries(p: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|v| v.path())
        .collect();
    paths.sort();
    paths
}
fn basename(p: &Path) -> &str {
    p.file_name().and_then(|v| v.to_str()).unwrap_or_default()
}
fn policies(sys: &Path) -> Vec<PathBuf> {
    entries(&sys.join("devices/system/cpu/cpufreq"))
        .into_iter()
        .filter(|p| {
            basename(p)
                .strip_prefix("policy")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some()
        })
        .collect()
}
fn turbo_path(sys: &Path) -> Option<(PathBuf, bool)> {
    let cpu = sys.join("devices/system/cpu");
    [
        (cpu.join("intel_pstate/no_turbo"), true),
        (cpu.join("cpufreq/boost"), false),
    ]
    .into_iter()
    .find(|(p, _)| p.is_file())
}
fn common(paths: &[PathBuf], key: &str, choices: &str) -> (String, Vec<String>) {
    let Some(first) = paths.first() else {
        return Default::default();
    };
    let mut current = read(first.join(key));
    let mut values: Vec<String> = read(first.join(choices))
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    for p in paths {
        let value = read(p.join(key));
        if value.is_empty() {
            return Default::default();
        }
        if value != current {
            current = "beragam".into()
        }
        let list = read(p.join(choices));
        values.retain(|v| list.split_whitespace().any(|x| x == v));
    }
    (current, values)
}
pub fn cpu(sys: &Path) -> Cpu {
    let paths = policies(sys);
    let (governor, governors) = common(&paths, "scaling_governor", "scaling_available_governors");
    let (epp, preferences) = common(
        &paths,
        "energy_performance_preference",
        "energy_performance_available_preferences",
    );
    let root = sys.join("devices/system/cpu/intel_pstate");
    let pct = |key: &str| {
        read(root.join(key))
            .parse::<u32>()
            .ok()
            .filter(|v| *v <= 100)
    };
    let limits = pct("min_perf_pct")
        .zip(pct("max_perf_pct"))
        .filter(|(a, b)| a <= b)
        .map(|(a, b)| [a, b]);
    let turbo = turbo_path(sys).and_then(|(p, inverse)| match read(p).as_str() {
        "0" => Some(inverse),
        "1" => Some(!inverse),
        _ => None,
    });
    Cpu {
        driver: paths
            .first()
            .map(|p| read(p.join("scaling_driver")))
            .unwrap_or_default(),
        turbo,
        limits,
        governor,
        governors,
        epp,
        preferences,
        policies: paths.len(),
    }
}
pub fn ac_online(sys: &Path) -> bool {
    entries(&sys.join("class/power_supply"))
        .iter()
        .any(|p| read(p.join("type")) == "Mains" && read(p.join("online")) == "1")
}

pub fn nvidia(sys: &Path) -> Option<Nvidia> {
    let mut devices = entries(&sys.join("bus/pci/devices"))
        .into_iter()
        .filter(|p| {
            basename(p).ends_with(".0")
                && read(p.join("vendor")) == "0x10de"
                && read(p.join("class")).starts_with("0x03")
                && read(p.join("device")) == "0x25ad"
        });
    let p = devices.next()?;
    if devices.next().is_some() {
        return None;
    }
    let mut displays = vec![];
    // DRM enabled is cached. Polling connector status or nvml can wake a suspended GPU.
    for card in entries(&p.join("drm")) {
        if !basename(&card).starts_with("card") {
            continue;
        }
        for output in entries(&card) {
            if basename(&output).contains('-') && read(output.join("enabled")) == "enabled" {
                displays.push(basename(&output).to_owned());
            }
        }
    }
    Some(Nvidia {
        pci: basename(&p).into(),
        device: read(p.join("device")),
        driver: fs::read_link(p.join("driver")).is_ok_and(|d| basename(&d) == "nvidia"),
        runtime: read(p.join("power/runtime_status")),
        state: read(p.join("power_state")),
        policy: read(p.join("power/control")),
        displays,
    })
}
fn power(sys: &Path, auto: bool) -> Result<String> {
    let gpu = nvidia(sys)
        .filter(Nvidia::usable)
        .ok_or("Runtime PM RTX 2050 tidak tersedia")?;
    if auto && !gpu.displays.is_empty() {
        return Err(format!(
            "Layar NVIDIA aktif di {}. Lepaskan dahulu.",
            gpu.displays.join(", ")
        ));
    }
    let base = sys.join("bus/pci/devices");
    let path = base.join(&gpu.pci);
    let _lock = lock(&path)?;
    let mut writes = vec![];
    if auto {
        // A multifunction NVIDIA device can enter D3 only if its sibling functions
        // (e.g. HDMI audio) can idle too. Never detach a device or its driver.
        let slot = gpu.pci.strip_suffix(".0").ok_or("Alamat PCI tak valid")?;
        for fun in 1..=7 {
            let sibling = base.join(format!("{slot}.{fun}"));
            let ctl = sibling.join("power/control");
            if read(sibling.join("vendor")) == "0x10de" && read(&ctl) == "on" {
                writes.push((ctl, "auto".into()));
            }
        }
    }
    writes.push((
        path.join("power/control"),
        if auto { "auto" } else { "on" }.into(),
    ));
    change(writes)?;
    let runtime = read(path.join("power/runtime_status"));
    Ok(if auto {
        format!("RTD3 auto · {runtime}. GPU tidur bila seluruh klien sudah idle.")
    } else {
        format!("NVIDIA selalu aktif · {runtime}")
    })
}
// The same PCI directory inode serializes power policy, reset and timed OC.
pub fn lock(path: &Path) -> Result<fs::File> {
    use std::os::fd::AsRawFd;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    // SAFETY: the borrowed fd stays valid for the call. Closing it releases the lock.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("Kontrol NVIDIA sedang digunakan atau tidak bisa dikunci.".into());
    }
    Ok(file)
}

pub fn apply(sys: &Path, setting: Setting) -> Result<String> {
    match setting {
        Setting::Turbo(on) => {
            let (p, inverse) = turbo_path(sys).ok_or("Kontrol Turbo tidak tersedia")?;
            if cpu(sys).turbo.is_none() {
                return Err("Nilai Turbo tidak terbaca".into());
            }
            change(vec![(p, u8::from(on ^ inverse).to_string())])
        }
        Setting::Limits(min, max) => {
            let [_, old_max] = cpu(sys).limits.ok_or("Batas intel_pstate tidak tersedia")?;
            if min > max || max > 100 || max == 0 {
                return Err("Batas CPU harus 0 ≤ minimum ≤ maksimum ≤ 100 dan maksimum > 0".into());
            }
            let dir = sys.join("devices/system/cpu/intel_pstate");
            let mut items = vec![
                (dir.join("min_perf_pct"), min.to_string()),
                (dir.join("max_perf_pct"), max.to_string()),
            ];
            if min > old_max {
                items.reverse()
            }
            change(items)
        }
        Setting::Epp(ref v) | Setting::Governor(ref v) => {
            let cpu = cpu(sys);
            let (key, choices) = if matches!(setting, Setting::Epp(_)) {
                ("energy_performance_preference", cpu.preferences)
            } else {
                ("scaling_governor", cpu.governors)
            };
            if !choices.contains(v) {
                return Err("Pilihan tidak tersedia di semua kebijakan CPU".into());
            }
            let paths = policies(sys);
            if paths.is_empty() || paths.len() != cpu.policies {
                return Err("Jumlah kebijakan CPU berubah".into());
            }
            change(paths.iter().map(|p| (p.join(key), v.clone())).collect())
        }
        Setting::NvidiaAuto(auto) => power(sys, auto),
        Setting::Clock { .. } | Setting::ResetClock => crate::clock::run(sys, setting),
    }
}

pub fn prime(program: &str, params: &[&str]) -> Command {
    let mut c = Command::new(program);
    c.args(params)
        .env("__NV_PRIME_RENDER_OFFLOAD", "1")
        .env("__GLX_VENDOR_LIBRARY_NAME", "nvidia")
        .env("__VK_LAYER_NV_optimus", "NVIDIA_only");
    c
}
pub fn launch_prime(line: &str) -> Result<String> {
    let args = shlex::split(line).ok_or("Tanda kutip tidak lengkap")?;
    let (program, params) = args.split_first().ok_or("Isi nama aplikasi")?;
    let mut child = prime(
        program,
        &params.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .spawn()
    .map_err(|e| format!("Tidak bisa menjalankan {program}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(format!("{program} diluncurkan dengan PRIME."))
}
