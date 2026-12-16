mod clock;
mod desktop;
mod fan;
mod hardware;
mod performance;
#[cfg(test)]
mod tests;
mod ui;
use hardware::{Action, Snapshot};
use std::{
    env,
    io::{self, BufRead, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
type Result<T> = std::result::Result<T, String>;
const BIN: &str = "/usr/bin/pongo-cc";

fn perform(
    a: Action,
    s: &Snapshot,
    cancel: Arc<AtomicBool>,
    mut reading: impl FnMut(fan::Reading),
    mut progress: impl FnMut(String),
) -> Result<String> {
    if !hardware::is_target(s) {
        return Err("Bukan Axioo Pongo 725".into());
    }
    if let Action::Profile(name) = &a
        && s.ppd
    {
        if !s.choices.contains(name) {
            return Err("Profil tidak tersedia".into());
        }
        let result = Command::new("/usr/bin/powerprofilesctl")
            .args(["set", name])
            .output()
            .map_err(|e| e.to_string())?;
        return if result.status.success() && hardware::live(false).profile == *name {
            Ok("Profil Linux terkonfirmasi.".into())
        } else {
            Err(format!(
                "Profil tidak berubah. {}",
                String::from_utf8_lossy(&result.stderr)
            ))
        };
    }
    if env::current_exe().ok().as_deref() != Some(Path::new(BIN)) {
        return Err("Pasang paket ke /usr/bin/pongo-cc terlebih dahulu.".into());
    }
    let mut child = Command::new("/usr/bin/pkexec")
        .args([BIN, "__apply", &serde_json::to_string(&a).unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Polkit: {e}"))?;
    let input = child.stdin.take();
    let done = cancel.clone();
    thread::spawn(move || {
        while !cancel.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(100))
        }
        drop(input);
    });
    let mut msg = String::new();
    for line in io::BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(|l| l.ok())
    {
        if let Some(v) = line.strip_prefix('~') {
            progress(v.to_owned())
        } else if let Some(json) = line.strip_prefix('@') {
            if let Ok(v) = serde_json::from_str(json) {
                reading(v)
            }
        } else {
            msg = line
        }
    }
    done.store(true, Ordering::Release);
    let mut err = String::new();
    let _ = child.stderr.take().unwrap().read_to_string(&mut err);
    if child.wait().map_err(|e| e.to_string())?.success() {
        Ok(msg)
    } else {
        Err(if err.trim().is_empty() {
            "Permintaan dibatalkan atau ditolak oleh Polkit.".into()
        } else {
            err.trim().into()
        })
    }
}

const HELP: &str = "pongo-cc                 Panel desktop
pongo-cc --demo          Pratinjau dengan sensor simulasi
pongo-cc probe [--nvidia]  Laporan JSON, tanpa perubahan
pongo-cc fan probe | auto | watch DETIK
pongo-cc fan fixed PERSEN DETIK
pongo-cc fan curve P45 P60 P72 P82 DETIK
pongo-cc clevo quiet|power_saving|entertainment|performance
pongo-cc profile NAMA
pongo-cc light ZONA PERSEN [RRGGBB]
pongo-cc screen PERSEN
pongo-cc charge MULAI SELESAI | SELESAI | standard
pongo-cc gpu PROGRAM [ARG...]  Jalankan lewat PRIME
pongo-cc nvidia status | off | on    off = RTD3 saat idle
pongo-cc cpu status | turbo on|off | limits MIN MAX | epp MODE | governor MODE
pongo-cc oc info | reset | run CORE_MHZ VRAM_MHZ DETIK
pongo-cc macro TOMBOL URUTAN
Kontrol Clevo bersifat eksperimental. Baca README dahulu.";
fn parse(args: &[&str]) -> Result<Action> {
    use fan::{Policy as P, Request as R};
    use performance::Setting as S;
    let n = |x: &str| {
        x.parse::<u32>()
            .map_err(|_| "Angka tidak valid".to_string())
    };
    let byte = |x: &str| {
        x.parse::<u8>()
            .map_err(|_| "Persentase tidak valid".to_string())
    };
    Ok(match args {
        ["cpu", "turbo", v @ ("on" | "off")] => Action::Tune(S::Turbo(*v == "on")),
        ["cpu", "limits", lo, hi] => Action::Tune(S::Limits(n(lo)?, n(hi)?)),
        ["cpu", "epp", v] => Action::Tune(S::Epp(v.to_string())),
        ["cpu", "governor", v] => Action::Tune(S::Governor(v.to_string())),
        ["nvidia", v @ ("on" | "off")] => Action::Tune(S::NvidiaAuto(*v == "off")),
        ["oc", "run", core, mem, secs] => Action::Tune(S::Clock {
            core: core.parse().map_err(|_| "Offset core tidak valid")?,
            memory: mem.parse().map_err(|_| "Offset VRAM tidak valid")?,
            seconds: n(secs)?,
        }),
        ["oc", "reset"] => Action::Tune(S::ResetClock),
        ["profile", name] => Action::Profile(name.to_string()),
        ["clevo", name] => Action::Clevo(R::Profile(name.to_string())),
        ["fan", "watch", t] => Action::Clevo(R::Watch(n(t)?)),
        ["fan", "probe"] => Action::Clevo(R::Probe),
        ["fan", "auto"] => Action::Clevo(R::Auto),
        ["fan", "fixed", speed, t] => Action::Clevo(R::Timed(P::Fixed(byte(speed)?), n(t)?)),
        ["fan", "curve", a, b, c, d, t] => Action::Clevo(R::Timed(
            P::Curve([byte(a)?, byte(b)?, byte(c)?, byte(d)?]),
            n(t)?,
        )),
        ["charge", "standard"] => Action::Standard,
        ["charge", end] => Action::Charge(None, n(end)?),
        ["charge", start, end] => Action::Charge(Some(n(start)?), n(end)?),
        ["screen", v] => Action::Screen(n(v)?),
        ["light", name, v] => Action::Light(name.to_string(), n(v)?, None),
        ["light", name, v, color] if color.len() == 6 && color.is_ascii() => {
            let val = u32::from_str_radix(color, 16).map_err(|_| "Warna harus RRGGBB")?;
            Action::Light(
                name.to_string(),
                n(v)?,
                Some([(val >> 16) as u8, (val >> 8) as u8, val as u8]),
            )
        }
        _ => return Err(HELP.into()),
    })
}
fn entry() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let root = unsafe { libc::geteuid() } == 0;
    match args.as_slice() {
        ["__apply", json] if root => {
            let act = serde_json::from_str(json).map_err(|e| e.to_string())?;
            println!("{}", hardware::apply(Path::new("/sys"), act)?)
        }
        ["-h" | "--help" | "help"] => println!("{HELP}"),
        ["--version"] => println!("pongo-cc {}", env!("CARGO_PKG_VERSION")),
        ["probe"] | ["probe", "--nvidia"] => println!(
            "{}",
            serde_json::to_string_pretty(&hardware::live(args.len() == 2)).unwrap()
        ),
        _ if root => return Err("Jalankan sebagai pengguna biasa, tanpa sudo.".into()),
        ["cpu", "status"] => println!(
            "{}",
            serde_json::to_string_pretty(&performance::cpu(Path::new("/sys"))).unwrap()
        ),
        ["nvidia", "status"] => println!(
            "{}",
            serde_json::to_string_pretty(
                &performance::nvidia(Path::new("/sys")).ok_or("RTX 2050 PCI tidak terdeteksi")?
            )
            .unwrap()
        ),
        ["oc", "info"] => println!("{}", serde_json::to_string_pretty(&clock::info()?).unwrap()),
        [] => return ui::launch(false, None),
        ["--demo"] => return ui::launch(true, None),
        ["--demo", "--snapshot", path] => return ui::launch(true, Some(path.to_string())),
        ["gpu", program, params @ ..] => {
            use std::os::unix::process::CommandExt;
            return Err(performance::prime(program, params).exec().to_string());
        }
        ["macro", key, seq] => println!("{}", desktop::bind(key, seq)?),
        _ => {
            let a = parse(&args)?;
            let cancel = Arc::new(AtomicBool::new(false));
            signal_hook::flag::register(libc::SIGINT, cancel.clone()).map_err(|e| e.to_string())?;
            println!(
                "{}",
                perform(
                    a,
                    &hardware::live(false),
                    cancel,
                    |r| println!("{}", serde_json::to_string(&r).unwrap()),
                    |s| println!("{s}")
                )?
            );
        }
    }
    Ok(())
}
fn main() {
    if let Err(e) = entry() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
