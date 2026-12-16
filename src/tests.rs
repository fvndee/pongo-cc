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
