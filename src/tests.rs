use crate::{
    desktop,
    hardware::{Action::*, *},
    parse,
};
use std::{fs, path::PathBuf};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let f = Self(std::env::temp_dir().join(format!(
            "pongo-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )));
        fs::create_dir(&f.0).unwrap();
        f.add(
            "class/dmi/id",
            &[
                ("sys_vendor", "Axioo"),
                ("product_name", "Pongo 725"),
                ("bios_version", "1.07.01TAX"),
            ],
        );
        f
    }
    fn add(&self, dir: &str, pairs: &[(&str, &str)]) {
        let p = self.0.join(dir);
        fs::create_dir_all(&p).unwrap();
        for (k, v) in pairs {
            fs::write(p.join(k), format!("{v}\n")).unwrap();
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
#[test]
fn rgb_order_and_brightness() {
    let f = Fixture::new();
    let zone = "rgb:kbd_backlight";
    f.add(
        "class/leds/rgb:kbd_backlight",
        &[
            ("max_brightness", "255"),
            ("brightness", "64"),
            ("multi_intensity", "70 60 50"),
            ("multi_index", "blue green red"),
        ],
    );
    let s = scan(&f.0);
    assert_eq!(s.lights[0].rgb, Some([50, 60, 70]));
    apply(&f.0, parse(&["light", zone, "50", "FF0080"]).unwrap()).unwrap();
    let p = f.0.join("class/leds").join(zone);
    assert_eq!(read(p.join("multi_intensity")), "128 0 255");
    assert_eq!(read(p.join("brightness")), "128");
    for a in [
        Light(zone.into(), 101, None),
        Light("../BAT0".into(), 20, None),
    ] {
        assert!(apply(&f.0, a).is_err())
    }
}
#[test]
fn battery_validation() {
    let f = Fixture::new();
    f.add(
        "class/power_supply/BAT1",
        &[
            ("type", "Battery"),
            ("charge_type", "Standard"),
            (
                "charge_control_start_available_thresholds",
                "40 50 60 70 80 95",
            ),
            ("charge_control_end_available_thresholds", "60 70 80 90 100"),
            ("charge_control_start_threshold", "95"),
            ("charge_control_end_threshold", "100"),
            ("energy_full", "40000"),
            ("energy_full_design", "50000"),
        ],
    );
    for a in [
        Charge(None, 80),
        Charge(Some(80), 80),
        Charge(Some(60), 82),
        Charge(Some(20), 70),
    ] {
        assert!(apply(&f.0, a).is_err());
    }
    apply(&f.0, Charge(Some(60), 80)).unwrap();
    let b = scan(&f.0).battery.unwrap();
    assert_eq!((b.start, b.end, b.health), (Some(60), Some(80), Some(80)));
    assert_eq!(b.kind, "Custom");
    apply(&f.0, Standard).unwrap();
    assert_eq!(scan(&f.0).battery.unwrap().kind, "Standard");
}
#[test]
fn power_and_display() {
    let f = Fixture::new();
    f.add(
        "firmware/acpi",
        &[
            ("platform_profile", "balanced"),
            ("platform_profile_choices", "quiet balanced"),
        ],
    );
    f.add(
        "class/backlight/intel_backlight",
        &[("brightness", "62"), ("max_brightness", "1200")],
    );
    assert!(apply(&f.0, Profile("invalid".into())).is_err());
    apply(&f.0, Profile("quiet".into())).unwrap();
    assert!(apply(&f.0, Screen(0)).is_err());
    apply(&f.0, Screen(40)).unwrap();
    assert_eq!(scan(&f.0).panel.unwrap().percent, 40);
    f.add("class/dmi/id", &[("product_name", "Pongo Studio X")]);
    assert!(apply(&f.0, Screen(50)).is_err());
    assert_eq!(scan(&f.0).panel.unwrap().percent, 40);
}
#[test]
fn sensors_no_invented_readings() {
    let f = Fixture::new();
    f.add(
        "class/hwmon/hwmon0",
        &[("name", "nvme"), ("temp1_input", "47000")],
    );
    assert_eq!(scan(&f.0).temp, [None, None]);
    f.add(
        "class/hwmon/hwmon1",
        &[
            ("name", "coretemp"),
            ("temp1_input", "51234"),
            ("temp2_input", "58700"),
        ],
    );
    f.add(
        "class/hwmon/hwmon2",
        &[("name", "nvidia"), ("temp1_input", "62200")],
    );
    f.add(
        "class/hwmon/hwmon3",
        &[("name", "tuxedo"), ("fan1_input", "1800"), ("pwm2", "118")],
    );
    let s = scan(&f.0);
    assert_eq!(s.temp, [Some(58), Some(62)]);
    assert_eq!(s.rpm, [Some(1800), None]);
}
#[test]
fn keyd_sequences() {
    assert_eq!(
        desktop::binding("f8", "C-c 100ms C-v").unwrap(),
        "f8 = macro(C-c 100ms C-v)"
    );
    assert!(desktop::binding("f8", "a)\n[main]").is_err());
    assert!(desktop::binding("enter", "c").is_err());
}
#[test]
fn cli() {
    assert!(parse(&["light", "zone", "25", "zzzzz!"]).is_err());
    assert!(parse(&["fan", "fixed", "-1", "120"]).is_err());
    assert!(parse(&["fan", "curve", "50", "60", "75", "100", "60"]).is_ok());
    assert!(parse(&["screen", "40", "extra"]).is_err());
}
#[test]
fn reject_partial_update_when_attribute_missing() {
    let f = Fixture::new();
    let a = f.0.join("first");
    let b = f.0.join("second");
    fs::write(&a, "old").unwrap();
    fs::write(&b, "previous").unwrap();
    fs::remove_file(&b).unwrap();
    assert!(change(vec![(a.clone(), "new".into()), (b, "wrong".into())]).is_err());
    assert_eq!(read(a), "old");
}

#[test]
fn intel_turbo_and_limits_checked() {
    let f = Fixture::new();
    let p = "devices/system/cpu/intel_pstate";
    f.add(
        p,
        &[
            ("no_turbo", "0"),
            ("min_perf_pct", "10"),
            ("max_perf_pct", "60"),
        ],
    );
    assert_eq!(scan(&f.0).scaling.turbo, Some(true));
    apply(&f.0, parse(&["cpu", "turbo", "off"]).unwrap()).unwrap();
    assert_eq!(read(f.0.join(p).join("no_turbo")), "1");
    for args in [["80", "95"], ["8", "65"]] {
        apply(&f.0, parse(&["cpu", "limits", args[0], args[1]]).unwrap()).unwrap();
        assert_eq!(
            scan(&f.0).scaling.limits,
            Some(args.map(|v| v.parse().unwrap()))
        );
    }
    for (lo, hi) in [("0", "0"), ("90", "25"), ("20", "101")] {
        assert!(apply(&f.0, parse(&["cpu", "limits", lo, hi]).unwrap()).is_err());
        assert_eq!(scan(&f.0).scaling.limits, Some([8, 65]));
    }
    f.add("class/dmi/id", &[("product_name", "Other")]);
    assert!(apply(&f.0, parse(&["cpu", "turbo", "on"]).unwrap()).is_err());
    assert_eq!(read(f.0.join(p).join("no_turbo")), "1");
}

#[test]
fn cpu_choices_must_be_supported_by_every_policy() {
    let f = Fixture::new();
    let dir = "devices/system/cpu/cpufreq";
    f.add(dir, &[("boost", "0")]);
    for (id, initial, modes) in [
        (0, "performance", "balance_power power performance"),
        (10, "power", "power performance"),
    ] {
        f.add(
            &format!("{dir}/policy{id}"),
            &[
                ("scaling_driver", "intel_pstate"),
                ("scaling_governor", "powersave"),
                ("scaling_available_governors", "powersave performance"),
                ("energy_performance_preference", initial),
                ("energy_performance_available_preferences", modes),
            ],
        );
    }
    let cpu = scan(&f.0).scaling;
    assert_eq!(cpu.policies, 2);
    assert_eq!(cpu.preferences, ["power", "performance"]);
    assert_eq!(cpu.epp, "beragam");
    for args in [
        ["cpu", "epp", "balance_power"],
        ["cpu", "governor", "../other"],
    ] {
        assert!(apply(&f.0, parse(&args).unwrap()).is_err());
    }
    for args in [
        ["cpu", "turbo", "on"],
        ["cpu", "epp", "power"],
        ["cpu", "governor", "performance"],
    ] {
        apply(&f.0, parse(&args).unwrap()).unwrap();
    }
    let cpu = scan(&f.0).scaling;
    assert_eq!(cpu.turbo, Some(true));
    assert_eq!(cpu.epp, "power");
    assert_eq!(cpu.governor, "performance");
    assert_eq!(read(f.0.join(dir).join("boost")), "1");
}

const PCI: &str = "bus/pci/devices/0000:01:00";
fn gpu_fixture() -> Fixture {
    let f = Fixture::new();
    for (id, vendor) in [(0, "0x10de"), (1, "0x10de"), (2, "0x8086")] {
        f.add(&format!("{PCI}.{id}"), &[("vendor", vendor)]);
        f.add(
            &format!("{PCI}.{id}/power"),
            &[("control", "on"), ("runtime_status", "active")],
        );
    }
    f.add(
        &format!("{PCI}.0"),
        &[
            ("device", "0x25ad"),
            ("class", "0x030200"),
            ("power_state", "D0"),
        ],
    );
    std::os::unix::fs::symlink(
        "/sys/bus/pci/drivers/nvidia",
        f.0.join(format!("{PCI}.0/driver")),
    )
    .unwrap();
    f
}
#[test]
fn rtd3_blocks_active_output_and_concurrent_sessions() {
    let f = gpu_fixture();
    let connector = format!("{PCI}.0/drm/card1/card1-HDMI-A-1");
    f.add(&connector, &[("enabled", "enabled")]);
    let off = || apply(&f.0, parse(&["nvidia", "off"]).unwrap());
    assert!(off().unwrap_err().contains("HDMI-A-1"));
    f.add(&connector, &[("enabled", "disabled")]);
    let lock = crate::performance::lock(&f.0.join(format!("{PCI}.0"))).unwrap();
    assert!(off().is_err());
    drop(lock);
    for id in [0, 1] {
        assert_eq!(read(f.0.join(format!("{PCI}.{id}/power/control"))), "on");
    }
    f.add(&format!("{PCI}.0"), &[("device", "0x1234")]);
    assert!(off().is_err());
    assert!(scan(&f.0).nvidia.is_none());
}
#[test]
fn runtime_pm_only_touches_matching_functions_and_skips_gpu_sensor() {
    let f = gpu_fixture();
    f.add(
        "class/hwmon/hwmon1",
        &[("name", "nvidia"), ("temp1_input", "48000")],
    );
    assert_eq!(scan(&f.0).temp[1], Some(48));
    apply(&f.0, parse(&["nvidia", "off"]).unwrap()).unwrap();
    let status = scan(&f.0);
    assert_eq!(status.temp[1], None);
    let gpu = status.nvidia.unwrap();
    assert_eq!(gpu.policy, "auto");
    assert_eq!(gpu.runtime, "active"); // policy alone never proves a power transition
    assert_eq!(read(f.0.join(format!("{PCI}.1/power/control"))), "auto");
    assert_eq!(read(f.0.join(format!("{PCI}.2/power/control"))), "on");
    apply(&f.0, parse(&["nvidia", "on"]).unwrap()).unwrap();
    assert_eq!(scan(&f.0).nvidia.unwrap().policy, "on");
}

#[test]
fn prime_preserves_argv_and_sets_vendor() {
    let args = ["a b", "--flag", "; echo text"];
    let command = crate::performance::prime("app", &args);
    assert_eq!(command.get_args().collect::<Vec<_>>(), args);
    let env = command
        .get_envs()
        .map(|(k, v)| (k.to_str().unwrap(), v.unwrap().to_str().unwrap()))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(env["__GLX_VENDOR_LIBRARY_NAME"], "nvidia");
    assert_eq!(env["__NV_PRIME_RENDER_OFFLOAD"], "1");
    assert_eq!(env["__VK_LAYER_NV_optimus"], "NVIDIA_only");
    assert!(crate::performance::launch_prime("app 'oops").is_err());
    assert!(crate::performance::launch_prime("   ").is_err());
}
#[test]
fn no_writes_without_compatible_devices() {
    let f = Fixture::new();
    assert!(!scan(&f.0).ac);
    f.add(
        "class/power_supply/ADP1",
        &[("type", "Mains"), ("online", "1")],
    );
    assert!(scan(&f.0).ac);
    for args in [
        &["oc", "run", "1", "1", "5"][..],
        &["oc", "reset"],
        &["cpu", "turbo", "on"],
        &["nvidia", "off"],
    ] {
        let act = parse(args).unwrap();
        let json = serde_json::to_string(&act).unwrap();
        assert!(apply(&f.0, serde_json::from_str(&json).unwrap()).is_err());
    }
    assert!(parse(&["cpu", "limits", "-1", "90"]).is_err());
    assert!(parse(&["nvidia", "force"]).is_err());
    assert!(parse(&["oc", "run", "0", "0"]).is_err());
}
