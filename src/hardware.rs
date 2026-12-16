use crate::{
    Result, fan,
    performance::{self, Cpu, Nvidia, Setting},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub scaling: Cpu,
    pub nvidia: Option<Nvidia>,
    pub ac: bool,
    pub vendor: String,
    pub model: String,
    pub bios: String,
    pub kernel: String,
    pub cpu: String,
    pub gpu: String,
    pub temp: [Option<i32>; 2],
    pub rpm: [Option<u32>; 2],
    pub power: Option<u32>,
    pub freq: Option<u32>,
    pub battery: Option<Battery>,
    pub lights: Vec<Light>,
    pub panel: Option<Light>,
    pub profile: String,
    pub choices: Vec<String>,
    pub ppd: bool,
    pub io: bool,
    pub modules: Vec<String>,
    pub chips: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Battery {
    pub id: String,
    pub level: Option<u32>,
    pub state: String,
    pub health: Option<u32>,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub kind: String,
    pub starts: Vec<u32>,
    pub ends: Vec<u32>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Light {
    pub id: String,
    pub percent: u32,
    pub max: u32,
    pub rgb: Option<[u8; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Action {
    Light(String, u32, Option<[u8; 3]>),
    Screen(u32),
    Charge(Option<u32>, u32),
    Standard,
    Profile(String),
    Clevo(fan::Request),
    Tune(Setting),
}

pub fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().into()
}
fn num(p: impl AsRef<Path>) -> Option<u32> {
    read(p).parse().ok()
}
fn dirs(p: PathBuf) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}
fn id(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn words(p: PathBuf) -> Vec<String> {
    read(p).split_whitespace().map(String::from).collect()
}
fn pct(a: u32, b: u32) -> u32 {
    ((a as u64 * 100 + b as u64 / 2) / b.max(1) as u64).min(100) as u32
}
fn light(p: PathBuf) -> Option<Light> {
    let max = num(p.join("max_brightness")).filter(|x| (1..=65535).contains(x))?;
    let percent = pct(num(p.join("brightness"))?, max);
    let rgb = channels(&p).and_then(|order| {
        let v = words(p.join("multi_intensity"))
            .iter()
            .map(|v| v.parse::<u32>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .ok()?;
        if v.len() != 3 || v.iter().any(|&x| x > max) {
            return None;
        }
        let mut arr = [0; 3];
        for (pos, color) in order.into_iter().enumerate() {
            arr[color] = ((v[pos] * 255 + max / 2) / max) as u8;
        }
        Some(arr)
    });
    Some(Light {
        id: id(&p),
        percent,
        max,
        rgb,
    })
}
fn channels(p: &Path) -> Option<[usize; 3]> {
    let names = words(p.join("multi_index"));
    let arr: [usize; 3] = names
        .iter()
        .map(|v| ["red", "green", "blue"].iter().position(|&x| x == v))
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    let mut sorted = arr;
    sorted.sort();
    (sorted == [0, 1, 2]).then_some(arr)
}
fn battery(p: PathBuf) -> Option<Battery> {
    if !id(&p).starts_with("BAT") || read(p.join("type")) != "Battery" {
        return None;
    }
    let val = |k: &str| num(p.join(k));
    let health = ["energy", "charge"].iter().find_map(|a| {
        let full = val(&format!("{a}_full"))?;
        let design = val(&format!("{a}_full_design")).filter(|&v| v > 0)?;
        Some(pct(full, design))
    });
    let avail = |which: &str| {
        words(p.join(format!("charge_control_{which}_available_thresholds")))
            .iter()
            .filter_map(|x| x.parse().ok())
            .collect()
    };
    Some(Battery {
        id: id(&p),
        level: val("capacity"),
        state: read(p.join("status")),
        health,
        start: val("charge_control_start_threshold"),
        end: val("charge_control_end_threshold"),
        kind: read(p.join("charge_type")),
        starts: avail("start"),
        ends: avail("end"),
    })
}
pub fn is_target(s: &Snapshot) -> bool {
    s.vendor.eq_ignore_ascii_case("Axioo") && s.model.eq_ignore_ascii_case("Pongo 725")
}
fn temperatures(p: &Path) -> Option<i32> {
    dirs(p.to_owned())
        .into_iter()
        .filter(|d| id(d).starts_with("temp") && id(d).ends_with("_input"))
        .filter_map(num)
        .filter(|&t| (1000..=125000).contains(&t))
        .map(|t| t as i32 / 1000)
        .max()
}
pub fn scan(sys: &Path) -> Snapshot {
    let dmi = sys.join("class/dmi/id");
    let mut s = Snapshot {
        scaling: performance::cpu(sys),
        nvidia: performance::nvidia(sys),
        ac: performance::ac_online(sys),
        vendor: read(dmi.join("sys_vendor")),
        model: read(dmi.join("product_name")),
        bios: read(dmi.join("bios_version")),
        kernel: read("/proc/sys/kernel/osrelease"),
        cpu: read("/proc/cpuinfo")
            .lines()
            .find(|x| x.starts_with("model name"))
            .and_then(|x| x.split_once(':'))
            .map(|x| x.1.trim().into())
            .unwrap_or_default(),
        freq: num(sys.join("devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")).map(|x| x / 1000),
        profile: read(sys.join("firmware/acpi/platform_profile")),
        choices: words(sys.join("firmware/acpi/platform_profile_choices")),
        io: Path::new("/dev/tuxedo_io").exists(),
        modules: [
            "clevo_wmi",
            "clevo_acpi",
            "tuxedo_keyboard",
            "tuxedo_io",
            "ec_sys",
            "nvidia",
            "i915",
            "coretemp",
        ]
        .into_iter()
        .filter(|m| sys.join("module").join(m).exists())
        .map(String::from)
        .collect(),
        ..Default::default()
    };
    for p in dirs(sys.join("class/hwmon")) {
        let name = read(p.join("name"));
        s.chips.push(name.clone());
        match name.as_str() {
            "coretemp" | "k10temp" => s.temp[0] = s.temp[0].max(temperatures(&p)),
            "nvidia" | "nouveau"
                if s.nvidia
                    .as_ref()
                    .is_some_and(|g| g.policy == "auto" || g.runtime == "suspended") =>
            {
                s.gpu = name.clone();
            }
            "nvidia" | "nouveau" | "amdgpu" => {
                s.temp[1] = temperatures(&p);
                s.gpu = name.clone();
            }
            "tuxedo" | "clevo" | "clevo_hwmon" => {
                s.rpm = [num(p.join("fan1_input")), num(p.join("fan2_input"))];
            }
            _ => {}
        }
    }
    s.battery = dirs(sys.join("class/power_supply"))
        .into_iter()
        .find_map(battery);
    s.lights = dirs(sys.join("class/leds"))
        .into_iter()
        .filter(|p| id(p).contains("kbd_backlight"))
        .filter_map(light)
        .collect();
    s.panel = dirs(sys.join("class/backlight"))
        .into_iter()
        .find_map(light);
    s
}
fn output(bin: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(bin).args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}
pub fn live(nvidia: bool) -> Snapshot {
    let mut s = scan(Path::new("/sys"));
    if let Some(cur) = output("/usr/bin/powerprofilesctl", &["get"])
        && let Some(list) = output("/usr/bin/powerprofilesctl", &["list"])
    {
        let names: Vec<_> = list
            .lines()
            .filter_map(|l| l.trim_start_matches([' ', '*']).strip_suffix(':'))
            .filter(|x| matches!(*x, "performance" | "balanced" | "power-saver"))
            .map(String::from)
            .collect();
        if names.contains(&cur) {
            s.ppd = true;
            s.choices = names;
            s.profile = cur;
        }
    }
    if nvidia
        && let Some(gpu) = output(
            "/usr/bin/nvidia-smi",
            &[
                "--query-gpu=name,temperature.gpu,power.draw",
                "--format=csv,noheader,nounits",
                "-i",
                "0",
            ],
        )
    {
        let v: Vec<_> = gpu.split(',').map(str::trim).collect();
        if v.len() == 3 {
            s.gpu = v[0].into();
            s.temp[1] = v[1].parse().ok().or(s.temp[1]);
            s.power = v[2].parse::<f32>().ok().map(|x| x.round() as u32);
        }
    }
    s
}

fn put(p: &Path, value: &str) -> Result<()> {
    if !p.is_file() {
        return Err(format!("Tidak ada {}", p.display()));
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(p)
        .map_err(|e| format!("{}: {e}", p.display()))?;
    use std::io::Write;
    f.write_all(format!("{value}\n").as_bytes())
        .map_err(|e| format!("{}: {e}", p.display()))?;
    if read(p).split_whitespace().ne(value.split_whitespace()) {
        return Err(format!(
            "{} tidak mengonfirmasi nilai yang diminta",
            p.display()
        ));
    }
    Ok(())
}
// Read all original values first. A sysfs change can partly succeed before an error.
pub(crate) fn change(items: Vec<(PathBuf, String)>) -> Result<String> {
    let before: Vec<_> = items.iter().map(|(p, _)| read(p)).collect();
    if before.iter().any(|v| v.is_empty()) {
        return Err("Nilai awal tidak terbaca".into());
    }
    for (i, (p, v)) in items.iter().enumerate() {
        if let Err(e) = put(p, v) {
            let mut restored = true;
            for j in (0..=i).rev() {
                restored &= put(&items[j].0, &before[j]).is_ok();
            }
            return Err(format!(
                "{e}. Pemulihan nilai awal: {}",
                if restored {
                    "berhasil"
                } else {
                    "periksa perangkat"
                }
            ));
        }
    }
    Ok("Nilai sudah dibaca kembali dari driver.".into())
}
fn brightness(p: &Path, l: &Light, percent: u32) -> Result<(PathBuf, String)> {
    if percent > 100 {
        return Err("Maksimum 100%".into());
    }
    let val = if percent == 0 {
        0
    } else {
        ((percent * l.max + 50) / 100).max(1)
    };
    Ok((p.join("brightness"), val.to_string()))
}
pub fn apply(sys: &Path, a: Action) -> Result<String> {
    let s = scan(sys);
    if !is_target(&s) {
        return Err("Penulisan hanya untuk Axioo Pongo 725.".into());
    }
    let missing = "Antarmuka tidak tersedia";
    match a {
        Action::Profile(name) if s.choices.contains(&name) => {
            change(vec![(sys.join("firmware/acpi/platform_profile"), name)])
        }
        Action::Screen(n) if n >= 5 => {
            let panel = s.panel.ok_or(missing)?;
            change(vec![brightness(
                &sys.join("class/backlight").join(&panel.id),
                &panel,
                n,
            )?])
        }
        Action::Light(zone, n, rgb) => {
            let l = s.lights.iter().find(|l| l.id == zone).ok_or(missing)?;
            let p = sys.join("class/leds").join(&l.id);
            let mut items = vec![];
            if let Some(c) = rgb {
                l.rgb.ok_or(missing)?;
                let ordered = channels(&p)
                    .ok_or(missing)?
                    .map(|i| ((c[i] as u32 * l.max + 127) / 255).to_string());
                items.push((p.join("multi_intensity"), ordered.join(" ")));
            }
            items.push(brightness(&p, l, n)?);
            change(items)
        }
        Action::Standard | Action::Charge(..) => {
            let b = s.battery.ok_or(missing)?;
            let p = sys.join("class/power_supply").join(&b.id);
            let old_end = b.end.ok_or(missing)?;
            let custom = matches!(b.kind.as_str(), "Standard" | "Custom")
                && !b.ends.is_empty()
                && !b.starts.is_empty();
            let Action::Charge(start, end) = a else {
                if !custom {
                    return Err(missing.into());
                }
                return change(vec![(p.join("charge_type"), "Standard".into())]);
            };
            let valid = |n, min, max, values: &Vec<u32>| {
                (min..=max).contains(&n) && (values.is_empty() || values.contains(&n))
            };
            if !valid(end, 60, 100, &b.ends)
                || start.is_some_and(|x| !valid(x, 40, 95, &b.starts) || x + 5 > end)
                || start.is_some() != b.start.is_some()
            {
                return Err("Ambang pengisian tidak valid".into());
            }
            let mut items = vec![(p.join("charge_control_end_threshold"), end.to_string())];
            if let Some(x) = start {
                let pos = usize::from(x >= old_end);
                items.insert(
                    pos,
                    (p.join("charge_control_start_threshold"), x.to_string()),
                );
            }
            if custom && b.kind != "Custom" {
                items.push((p.join("charge_type"), "Custom".into()));
            }
            change(items)
        }
        Action::Clevo(r) => fan::run(r, &s),
        Action::Tune(setting) => performance::apply(sys, setting),
        _ => Err("Permintaan tidak didukung".into()),
    }
}

pub fn demo(t: f32) -> Snapshot {
    Snapshot {
        scaling: Cpu {
            driver: "intel_pstate".into(),
            turbo: Some(true),
            limits: Some([10, 100]),
            governor: "powersave".into(),
            governors: vec!["powersave".into(), "performance".into()],
            epp: "balance_performance".into(),
            preferences: [
                "performance",
                "balance_performance",
                "balance_power",
                "power",
            ]
            .map(String::from)
            .to_vec(),
            policies: 16,
        },
        nvidia: Some(Nvidia {
            pci: "0000:01:00.0".into(),
            device: "0x25ad".into(),
            runtime: "active".into(),
            state: "D0".into(),
            policy: "on".into(),
            displays: vec![],
            driver: true,
        }),
        ac: true,
        vendor: "Axioo".into(),
        model: "Pongo 725".into(),
        bios: "SIM".into(),
        kernel: "Linux demo".into(),
        cpu: "Intel Core i7-12650H".into(),
        gpu: "NVIDIA GeForce RTX 2050".into(),
        temp: [
            Some(55 + (t.sin() * 9. + (t * 2.4).sin() * 3. + (t * 5.).cos() * 1.8) as i32),
            Some(44 + ((t * 0.7).cos() * 5. + (t * 2.1).cos() * 1.8) as i32),
        ],
        freq: Some(2840),
        power: Some(19),
        rpm: [Some(2310), Some(1960)],
        profile: "balanced".into(),
        choices: vec![
            "power-saver".into(),
            "balanced".into(),
            "performance".into(),
        ],
        lights: vec![Light {
            id: "rgb:kbd_backlight".into(),
            percent: 75,
            max: 255,
            rgb: Some([45, 224, 194]),
        }],
        battery: Some(Battery {
            id: "BAT0".into(),
            level: Some(76),
            state: "Charging".into(),
            health: Some(94),
            start: Some(60),
            end: Some(80),
            starts: vec![40, 50, 60, 70, 80, 95],
            ends: vec![60, 70, 80, 90, 100],
            kind: "Custom".into(),
        }),
        panel: Some(Light {
            id: "intel_backlight".into(),
            percent: 65,
            max: 100,
            rgb: None,
        }),
        io: true,
        ..Default::default()
    }
}
