use crate::{
    Result, clock, desktop,
    fan::{self, Policy, Reading, Request},
    hardware::{self, Action, Snapshot},
    performance::{self, Setting},
};
use eframe::egui::{self, Color32 as C, RichText as T, *};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

const BG: C = C::from_rgb(13, 17, 24);
const NAV: C = C::from_rgb(17, 23, 32);
const BOX: C = C::from_rgb(24, 32, 43);
const EDGE: C = C::from_rgb(41, 53, 67);
const INK: C = C::from_rgb(237, 243, 247);
const SOFT: C = C::from_rgb(158, 176, 194);
const MINT: C = C::from_rgb(88, 225, 189);
const BLUE: C = C::from_rgb(121, 164, 255);
const GOLD: C = C::from_rgb(251, 187, 106);
const TABS: [&str; 9] = [
    "Ringkasan",
    "Kipas",
    "Daya & baterai",
    "Keyboard",
    "Pintasan",
    "Performa CPU",
    "NVIDIA & PRIME",
    "GPU Overclock",
    "Sistem",
];
const SUB: [&str; 9] = [
    "Pantau suhu, pendinginan, dan daya laptop.",
    "Kontrol kedua kipas melalui driver Clevo.",
    "Atur konsumsi daya dan siklus pengisian.",
    "Sesuaikan warna dan kecerahan lampu tombol.",
    "Buat urutan tombol dan pintasan desktop.",
    "Kelola Turbo, batas performa Intel dan kebijakan seluruh inti.",
    "Kelola daya RTX 2050 dan jalankan aplikasi dengan GPU NVIDIA.",
    "Offset sementara untuk keadaan performa P0. Pantau suhu selama sesi.",
    "Perangkat, driver, dan preferensi aplikasi.",
];

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(BOX)
        .stroke(Stroke::new(1_f32, EDGE))
        .corner_radius(13)
        .inner_margin(18)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        });
}
fn label(ui: &mut Ui, t: impl Into<String>) {
    ui.label(T::new(t).color(SOFT).size(14.));
}
fn title(ui: &mut Ui, t: impl Into<String>) {
    ui.label(T::new(t).color(INK).strong().size(18.));
}
fn action(ui: &mut Ui, t: &str, ok: bool) -> bool {
    ui.add_enabled(
        ok,
        Button::new(T::new(t).strong().color(BG))
            .corner_radius(8)
            .min_size(vec2(96., 34.))
            .fill(MINT),
    )
    .clicked()
}
fn chip(ui: &mut Ui, t: &str, sel: bool) -> bool {
    ui.add(
        Button::new(T::new(t).color(if sel { MINT } else { INK }))
            .corner_radius(7)
            .min_size(vec2(72., 32.))
            .stroke(Stroke::new(1_f32, if sel { MINT } else { EDGE }))
            .fill(if sel { C::from_rgb(25, 61, 59) } else { NAV }),
    )
    .clicked()
}
fn val<T: std::fmt::Display>(n: Option<T>, suffix: &str) -> String {
    n.map(|v| format!("{v}{suffix}"))
        .unwrap_or_else(|| "—".into())
}
fn row(ui: &mut Ui, name: &str, v: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [144., 21.],
            Label::new(T::new(name).color(SOFT)).halign(Align::Min),
        );
        ui.label(v.into());
    });
}
fn curve(p: &Painter, r: Rect, points: &[Option<i32>], col: C) {
    let mut prev = None;
    for (i, n) in points.iter().enumerate() {
        let current = n.map(|v| {
            pos2(
                r.left() + r.width() * i as f32 / (points.len() - 1).max(1) as f32,
                r.bottom() - r.height() * (v as f32 / 100.).clamp(0., 1.),
            )
        });
        if let (Some(a), Some(b)) = (prev, current) {
            p.line_segment([a, b], Stroke::new(2.4_f32, col));
        }
        prev = current;
    }
    if let Some(pt) = prev {
        p.circle_filled(pt, 4., col);
    }
}
fn metric(ui: &mut Ui, name: &str, value: String, note: String, level: Option<i32>, color: C) {
    card(ui, |ui| {
        label(ui, name);
        ui.label(T::new(value).color(INK).size(32.).strong());
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.), Sense::hover());
        ui.painter().rect_filled(r, 3, EDGE);
        if let Some(v) = level {
            ui.painter().rect_filled(
                Rect::from_min_size(r.min, vec2(r.width() * (v as f32 / 100.).clamp(0., 1.), 5.)),
                3,
                color,
            );
        }
        ui.add_space(3.);
        ui.add(Label::new(T::new(note).size(13.).color(SOFT)).truncate());
    })
}
enum Event {
    Done(Result<String>),
    Sample(Reading),
    Data(Box<Snapshot>),
    Status(String),
    Offset(Result<clock::Info>),
}
struct Panel {
    demo: bool,
    tab: usize,
    snap: Snapshot,
    series: VecDeque<[Option<i32>; 2]>,
    last: Instant,
    start: Instant,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    busy: bool,
    session: bool,
    polling: bool,
    stop: Arc<AtomicBool>,
    msg: String,
    sample: Option<Reading>,
    nvidia: bool,
    cpu_limits: [u32; 2],
    prime_cmd: String,
    oc: Option<clock::Info>,
    clocks: [i32; 2],
    oc_time: u32,
    oc_confirm: bool,
    zone: usize,
    color: [u8; 3],
    light: u32,
    screen: u32,
    limits: [u32; 2],
    fixed: bool,
    speed: u8,
    points: [u8; 4],
    seconds: u32,
    consent: bool,
    key: String,
    seq: String,
    shot: Option<String>,
    frames: usize,
    _tray: Option<ksni::blocking::Handle<desktop::Tray>>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
impl Panel {
    fn new(ctx: &Context, demo: bool, shot: Option<String>) -> Self {
        let mut style = (*ctx.style()).clone();
        style.visuals = Visuals::dark();
        style.visuals.override_text_color = Some(INK);
        style.visuals.selection.bg_fill = C::from_rgb(22, 92, 82);
        style.visuals.selection.stroke = Stroke::new(1_f32, MINT);
        style.visuals.widgets.inactive.bg_fill = EDGE;
        style.visuals.widgets.inactive.weak_bg_fill = EDGE;
        style.visuals.widgets.active.bg_fill = MINT;
        style.visuals.widgets.hovered.bg_fill = BLUE;
        style.spacing.item_spacing = vec2(10., 10.);
        style.spacing.button_padding = vec2(12., 7.);
        style.spacing.slider_width = 260.;
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(15.));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(14.));
        ctx.set_style(style);
        let snap = if demo {
            hardware::demo(0.)
        } else {
            hardware::scan(std::path::Path::new("/sys"))
        };
        let series = if demo {
            (0..61)
                .map(|i| hardware::demo((i as f32 - 60.) * 0.28).temp)
                .collect()
        } else {
            VecDeque::from(vec![[None; 2]; 61])
        };
        let l = snap.lights.first();
        let b = snap.battery.as_ref();
        let (tx, rx) = mpsc::channel();
        Self {
            light: l.map_or(70, |l| l.percent),
            color: l.and_then(|l| l.rgb).unwrap_or([88, 225, 189]),
            limits: [
                b.and_then(|v| v.start).unwrap_or(60),
                b.and_then(|v| v.end).unwrap_or(80),
            ],
            screen: snap.panel.as_ref().map_or(60, |l| l.percent),
            cpu_limits: snap.scaling.limits.unwrap_or([10, 100]),
            prime_cmd: String::new(),
            oc: if demo { Some(clock::demo()) } else { None },
            clocks: [0, 0],
            oc_time: 30,
            oc_confirm: false,
            demo,
            tab: if shot.is_some() {
                std::env::var("PONGO_PREVIEW_TAB")
                    .ok()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0)
                    .min(TABS.len() - 1)
            } else {
                0
            },
            snap,
            series,
            last: Instant::now() - Duration::from_secs(5),
            start: Instant::now(),
            tx,
            rx,
            busy: false,
            session: false,
            polling: false,
            stop: Default::default(),
            msg: if demo {
                "Mode demo aktif. Semua perubahan hanya berlaku di jendela ini."
            } else {
                "Pemantauan aktif. Perubahan perangkat memerlukan persetujuan."
            }
            .into(),
            sample: None,
            nvidia: false,
            zone: 0,
            fixed: false,
            speed: 75,
            points: [50, 65, 85, 100],
            seconds: 30,
            consent: false,
            key: "f9".into(),
            seq: "C-c 100ms C-v".into(),
            shot,
            frames: 0,
            _tray: if demo { None } else { desktop::tray(ctx) },
        }
    }
    fn tick(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Event::Data(s) => {
                    self.polling = false;
                    if s.nvidia.as_ref().is_some_and(|g| g.policy == "auto") {
                        self.nvidia = false;
                    }
                    self.snap = *s;
                    self.series.pop_front();
                    self.series.push_back(self.snap.temp);
                }
                Event::Done(r) => {
                    self.busy = false;
                    self.session = false;
                    self.msg = r.unwrap_or_else(|e| format!("Gagal · {e}"));
                    self.last = Instant::now() - Duration::from_secs(3);
                }
                Event::Sample(r) => {
                    if self.session {
                        self.msg = "Sesi sensor Clevo aktif.".into();
                    }
                    self.sample = Some(r);
                }
                Event::Status(s) => self.msg = s,
                Event::Offset(result) => {
                    self.busy = false;
                    match result {
                        Ok(info) => {
                            self.oc = Some(info);
                            self.msg = "Sampel offset NVML diperbarui.".into();
                        }
                        Err(e) => {
                            self.oc = None;
                            self.msg = format!("Gagal · {e}");
                        }
                    }
                }
            }
        }
        if !self.polling && self.last.elapsed() >= Duration::from_secs(2) {
            self.last = Instant::now();
            if self.demo {
                self.snap.temp = hardware::demo(self.start.elapsed().as_secs_f32() * 0.14).temp;
                self.series.pop_front();
                self.series.push_back(self.snap.temp);
            } else {
                self.polling = true;
                let (tx, n) = (self.tx.clone(), self.nvidia);
                thread::spawn(move || {
                    let _ = tx.send(Event::Data(Box::new(hardware::live(n))));
                });
            }
        }
    }
    fn ready(&self) -> bool {
        !self.busy && hardware::is_target(&self.snap)
    }
    fn send(&mut self, a: Action) {
        if !self.ready() {
            return;
        }
        if matches!(a, Action::Tune(Setting::NvidiaAuto(true))) {
            self.nvidia = false;
        }
        if self.demo {
            let s = &mut self.snap;
            match a {
                Action::Tune(v) => match v {
                    Setting::NvidiaAuto(auto) => {
                        if let Some(g) = &mut s.nvidia {
                            g.policy = if auto { "auto" } else { "on" }.into();
                            g.runtime = if auto { "suspended" } else { "active" }.into();
                            g.state = if auto { "D3cold" } else { "D0" }.into();
                        }
                    }
                    Setting::Turbo(b) => s.scaling.turbo = Some(b),
                    Setting::Limits(lo, hi) => s.scaling.limits = Some([lo, hi]),
                    Setting::Governor(v) => s.scaling.governor = v,
                    Setting::Epp(v) => s.scaling.epp = v,
                    Setting::Clock { core, memory, .. } => {
                        if let Some(i) = &mut self.oc {
                            i.core.current = core;
                            i.memory.current = memory;
                        }
                    }
                    Setting::ResetClock => self.oc = Some(clock::demo()),
                },
                Action::Light(zone, n, c) => {
                    if let Some(l) = s.lights.iter_mut().find(|l| l.id == zone) {
                        l.percent = n;
                        l.rgb = c;
                    }
                }
                Action::Screen(n) => s.panel.as_mut().unwrap().percent = n,
                Action::Charge(start, end) => {
                    let b = s.battery.as_mut().unwrap();
                    b.start = start;
                    b.end = Some(end);
                    b.kind = "Custom".into();
                }
                Action::Standard => s.battery.as_mut().unwrap().kind = "Standard".into(),
                Action::Profile(v) | Action::Clevo(Request::Profile(v)) => s.profile = v,
                Action::Clevo(req) => {
                    let t = s.temp.map(|x| x.unwrap_or_default() as u8);
                    let n = if let Request::Timed(p, _) = req {
                        p.target(t[0].max(t[1])).unwrap_or(100)
                    } else {
                        40
                    };
                    self.sample = Some(Reading {
                        temps: t,
                        duty: [n; 2],
                        rpm: s.rpm,
                        remaining: None,
                    });
                }
            }
            self.msg = "Simulasi diterapkan. Perangkat asli tidak berubah.".into();
            return;
        }
        self.busy = true;
        self.session = matches!(
            a,
            Action::Clevo(Request::Timed(..) | Request::Watch(_))
                | Action::Tune(Setting::Clock { .. })
        );
        if matches!(a, Action::Tune(Setting::Clock { .. } | Setting::ResetClock)) {
            self.oc = None;
            self.oc_confirm = false;
        }
        self.sample = None;
        self.msg = "Menunggu otorisasi atau respons driver...".into();
        self.stop = Default::default();
        let (stop, tx, s) = (self.stop.clone(), self.tx.clone(), self.snap.clone());
        thread::spawn(move || {
            let r = crate::perform(
                a,
                &s,
                stop,
                |r| {
                    let _ = tx.send(Event::Sample(r));
                },
                |s| {
                    let _ = tx.send(Event::Status(s));
                },
            );
            let _ = tx.send(Event::Done(r));
        });
    }
    fn profiles(&mut self, ui: &mut Ui) {
        let v = self.snap.choices.clone();
        if v.is_empty() {
            label(
                ui,
                "Profil tidak tersedia. Periksa power-profiles-daemon atau platform_profile.",
            );
        }
        ui.horizontal_wrapped(|ui| {
            for name in v {
                if chip(ui, &name, self.snap.profile == name) {
                    self.send(Action::Profile(name))
                }
            }
        });
    }
    fn dashboard(&mut self, ui: &mut Ui) {
        let s = &self.snap;
        let bat = s.battery.as_ref();
        ui.columns(3, |c| {
            metric(
                &mut c[0],
                "Prosesor",
                val(s.temp[0], " °C"),
                format!("Kipas 1   ·   {}", val(s.rpm[0], " RPM")),
                s.temp[0],
                MINT,
            );
            metric(
                &mut c[1],
                "Grafis",
                val(s.temp[1], " °C"),
                format!("Kipas 2   ·   {}", val(s.rpm[1], " RPM")),
                s.temp[1],
                BLUE,
            );
            let level = bat.and_then(|b| b.level);
            metric(
                &mut c[2],
                "Baterai",
                val(level, " %"),
                bat.map_or("Tidak terdeteksi".into(), |b| {
                    format!("{}   ·   {}", b.state, b.id)
                }),
                level.map(|v| v as i32),
                GOLD,
            );
        });
        ui.add_space(4.);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, "Riwayat suhu");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(BLUE, "GPU");
                    ui.colored_label(MINT, "CPU");
                });
            });
            let (area, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 158.), Sense::hover());
            let r = Rect::from_min_max(area.min + vec2(36., 10.), area.max - vec2(7., 21.));
            let p = ui.painter();
            for n in 0..=4 {
                let y = r.bottom() - n as f32 * r.height() / 4.;
                p.line_segment(
                    [pos2(r.left(), y), pos2(r.right(), y)],
                    Stroke::new(1_f32, EDGE),
                );
                p.text(
                    pos2(area.left(), y),
                    Align2::LEFT_CENTER,
                    format!("{}°", n * 25),
                    FontId::proportional(12.),
                    SOFT,
                );
            }
            for (x, l, a) in [
                (r.left(), "2 menit lalu", Align2::LEFT_BOTTOM),
                (r.center().x, "1 menit", Align2::CENTER_BOTTOM),
                (r.right(), "Sekarang", Align2::RIGHT_BOTTOM),
            ] {
                p.text(
                    pos2(x, area.bottom() + 2.),
                    a,
                    l,
                    FontId::proportional(12.),
                    SOFT,
                );
            }
            for (i, color) in [MINT, BLUE].into_iter().enumerate() {
                curve(
                    p,
                    r,
                    &self.series.iter().map(|v| v[i]).collect::<Vec<_>>(),
                    color,
                );
            }
            if s.temp == [None, None] {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "Menunggu sensor suhu",
                    FontId::proportional(16.),
                    SOFT,
                );
            }
        });
        ui.add_space(4.);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, "Profil Linux");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.link(T::new("Atur daya").color(MINT)).clicked() {
                        self.tab = 2
                    }
                });
            });
            ui.add_enabled_ui(self.ready(), |ui| self.profiles(ui));
        });
    }
    fn cooling(&mut self, ui: &mut Ui) {
        let io = self.snap.io && (self.demo || self.snap.bios == "1.07.01TAX");
        card(ui, |ui| {
            title(ui, "Sensor Clevo");
            if !io {
                ui.colored_label(
                    GOLD,
                    "Perlu /dev/tuxedo_io dan BIOS 1.07.01TAX untuk kontrol Clevo.",
                );
            }
            ui.horizontal(|ui| {
                if action(ui, "Baca sensor", io && self.ready()) {
                    self.send(Action::Clevo(Request::Probe))
                }
                if ui
                    .add_enabled(io && self.ready(), Button::new("Pantau 60 detik"))
                    .clicked()
                {
                    self.send(Action::Clevo(Request::Watch(60)))
                }
                if ui
                    .add_enabled(io && self.ready(), Button::new("Minta Auto"))
                    .clicked()
                {
                    self.send(Action::Clevo(Request::Auto))
                }
            });
            if let Some(r) = &self.sample {
                for i in 0..2 {
                    row(
                        ui,
                        &format!("Kipas {} · sampel", i + 1),
                        format!(
                            "{} °C     ·     {}% PWM     ·     {}",
                            r.temps[i],
                            r.duty[i],
                            val(r.rpm[i], " RPM (est.)")
                        ),
                    );
                }
            } else {
                label(
                    ui,
                    "Pembacaan sekali memerlukan izin. PWM menunjukkan daya kipas, bukan RPM.",
                );
            }
        });
        card(ui, |ui| {
            title(ui, "Pendinginan sementara");
            ui.horizontal(|ui| {
                if chip(ui, "Kurva suhu", !self.fixed) {
                    self.fixed = false
                }
                if chip(ui, "Manual", self.fixed) {
                    self.fixed = true
                }
            });
            if self.fixed {
                ui.add(
                    Slider::new(&mut self.speed, 50..=100)
                        .suffix("%")
                        .text("Dua kipas"),
                );
            } else {
                for (n, t) in fan::TEMPS.into_iter().enumerate() {
                    let low = if n == 0 { 50 } else { self.points[n - 1] };
                    ui.add_enabled(
                        n != 3,
                        Slider::new(&mut self.points[n], low..=100)
                            .suffix("%")
                            .text(format!("{t} °C")),
                    );
                }
            }
            ui.add(
                Slider::new(&mut self.seconds, 5..=600)
                    .suffix(" dtk")
                    .text("Durasi"),
            );
            label(
                ui,
                "Mengikuti sensor terpanas. Mulai 82 °C, target selalu 100%. Sesi meminta Auto saat selesai.",
            );
            ui.checkbox(
                &mut self.consent,
                "Eksperimental · Saya sudah menutup pengontrol kipas lain dan akan memantau suhu.",
            );
            let ok = self.ready() && io && self.consent;
            if action(ui, "Mulai sesi", ok) {
                let p = if self.fixed {
                    Policy::Fixed(self.speed)
                } else {
                    Policy::Curve(self.points)
                };
                self.send(Action::Clevo(Request::Timed(p, self.seconds)));
            }
        });
    }
    fn power(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "Profil Linux");
            ui.add_enabled_ui(self.ready(), |ui| self.profiles(ui));
            if self.snap.io {
                label(
                    ui,
                    "Mode firmware Clevo · eksperimental, tanpa konfirmasi balik",
                );
                ui.add_enabled_ui(
                    self.ready() && (self.demo || self.snap.bios == "1.07.01TAX"),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for name in fan::PROFILES {
                                if chip(ui, name, false) {
                                    self.send(Action::Clevo(Request::Profile(name.into())))
                                }
                            }
                        })
                    },
                );
            }
        });
        card(ui, |ui| {
            title(ui, "Ambang pengisian");
            let Some(b) = self.snap.battery.clone() else {
                label(ui, "Baterai tidak terdeteksi.");
                return;
            };
            row(
                ui,
                "Kapasitas sekarang",
                format!(
                    "{}   ·   {}   ·   kesehatan {}",
                    val(b.level, "%"),
                    b.state,
                    val(b.health, "%")
                ),
            );
            row(
                ui,
                "Batas aktif / mode",
                format!(
                    "{}   –   {}    {}",
                    val(b.start, "%"),
                    val(b.end, "%"),
                    b.kind
                ),
            );
            if b.end.is_none() {
                label(ui, "Driver tidak menyediakan charge_control_end_threshold.");
                return;
            }
            for (i, opts) in [&b.starts, &b.ends].into_iter().enumerate() {
                if i == 0 && b.start.is_none() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(if i == 0 { "Mulai lagi" } else { "Berhenti" });
                    if opts.is_empty() {
                        ui.add(
                            Slider::new(
                                &mut self.limits[i],
                                if i == 0 { 40..=95 } else { 60..=100 },
                            )
                            .suffix("%"),
                        );
                    } else {
                        for &n in opts {
                            if ui
                                .selectable_label(self.limits[i] == n, format!("{n}%"))
                                .clicked()
                            {
                                self.limits[i] = n
                            }
                        }
                    }
                });
            }
            let start = b.start.map(|_| self.limits[0]);
            let valid = start.is_none_or(|v| v + 5 <= self.limits[1]);
            if !valid {
                ui.colored_label(GOLD, "Beri jarak minimal 5% antara kedua batas.");
            }
            ui.horizontal(|ui| {
                if action(ui, "Terapkan batas", self.ready() && valid) {
                    self.send(Action::Charge(start, self.limits[1]))
                }
                if !b.starts.is_empty()
                    && !b.ends.is_empty()
                    && ui
                        .add_enabled(self.ready(), Button::new("Mode standar"))
                        .clicked()
                {
                    self.send(Action::Standard)
                }
            });
        });
        card(ui, |ui| {
            title(ui, "Kecerahan layar");
            if self.snap.panel.is_none() {
                label(ui, "Panel backlight tidak tersedia.");
                return;
            }
            ui.horizontal(|ui| {
                ui.add(Slider::new(&mut self.screen, 5..=100).suffix("%"));
                if action(ui, "Terapkan", self.ready()) {
                    self.send(Action::Screen(self.screen))
                }
            });
        });
    }
    fn keyboard(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            let lights = self.snap.lights.clone();
            if lights.is_empty() {
                title(ui, "Lampu keyboard tidak ditemukan");
                label(
                    ui,
                    "Periksa tuxedo_keyboard dan perangkat kbd_backlight di /sys/class/leds.",
                );
                return;
            }
            self.zone = self.zone.min(lights.len() - 1);
            ui.horizontal_wrapped(|ui| {
                for (i, l) in lights.iter().enumerate() {
                    if chip(ui, &l.id, i == self.zone) {
                        self.zone = i;
                        self.light = l.percent;
                        if let Some(c) = l.rgb {
                            self.color = c
                        }
                    }
                }
            });
            let l = &lights[self.zone];
            let color = if l.rgb.is_some() {
                C::from_rgb(self.color[0], self.color[1], self.color[2])
            } else {
                INK
            };
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.), Sense::hover());
            let p = ui.painter();
            for y in 0..5 {
                for x in 0..15 {
                    if y == 4 && (4..=8).contains(&x) {
                        continue;
                    }
                    let w = r.width() / 15.;
                    let offset = r.min + vec2(x as f32 * w, y as f32 * 32.);
                    let key = Rect::from_min_size(
                        offset,
                        vec2(w * if y == 4 && x == 3 { 6. } else { 1. } - 5., 27.),
                    );
                    p.rect_filled(key, 4, color.gamma_multiply(self.light as f32 / 100.));
                    p.rect_filled(key.shrink(1.5), 3, NAV);
                    p.rect_filled(
                        key.shrink(3.),
                        3,
                        color.gamma_multiply(self.light as f32 / 650.),
                    );
                }
            }
            if l.rgb.is_some() {
                ui.horizontal(|ui| {
                    for c in [
                        [88, 225, 189],
                        [75, 142, 255],
                        [183, 131, 255],
                        [255, 107, 136],
                        [255, 183, 83],
                        [248, 248, 255],
                    ] {
                        if ui
                            .add(
                                Button::new("")
                                    .min_size(vec2(32., 32.))
                                    .corner_radius(16)
                                    .fill(C::from_rgb(c[0], c[1], c[2])),
                            )
                            .clicked()
                        {
                            self.color = c;
                        }
                    }
                    ui.color_edit_button_srgb(&mut self.color);
                    ui.monospace(format!(
                        "#{:02X}{:02X}{:02X}",
                        self.color[0], self.color[1], self.color[2]
                    ));
                });
            }
            ui.add(
                Slider::new(&mut self.light, 0..=100)
                    .suffix("%")
                    .text("Kecerahan"),
            );
            label(ui, format!("Kecerahan driver saat ini {}%", l.percent));
            if action(ui, "Terapkan lampu", self.ready()) {
                self.send(Action::Light(
                    l.id.clone(),
                    self.light,
                    l.rgb.map(|_| self.color),
                ))
            }
        });
    }
    fn shortcuts(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "Makro keyboard");
            label(
                ui,
                "Pilih tombol pemicu. Contoh C-c 100ms C-v menyalin, menunggu 100 ms, lalu menempel.",
            );
            ui.horizontal_wrapped(|ui| {
                for k in [
                    "f6", "f7", "f8", "f9", "f10", "f11", "f12", "insert", "capslock",
                ] {
                    if ui.selectable_label(k == self.key, k).clicked() {
                        self.key = k.into()
                    }
                }
            });
            ui.text_edit_singleline(&mut self.seq);
            let line = desktop::binding(&self.key, &self.seq);
            ui.monospace(line.as_ref().unwrap_or_else(|e| e));
            ui.horizontal(|ui| {
                if action(
                    ui,
                    "Aktifkan via keyd",
                    !self.demo && line.is_ok() && !self.busy,
                ) {
                    let (k, s, tx) = (self.key.clone(), self.seq.clone(), self.tx.clone());
                    self.busy = true;
                    thread::spawn(move || {
                        let _ = tx.send(Event::Done(desktop::bind(&k, &s)));
                    });
                }
                if ui.button("Salin aturan").clicked()
                    && let Ok(v) = line
                {
                    ui.ctx().copy_text(v);
                }
            });
            label(
                ui,
                "Aturan sementara menggantikan fungsi tombol sampai keyd dimuat ulang. Perlu keyd aktif dan izin pengguna.",
            );
        });
        card(ui, |ui| {
            title(ui, "Pintasan desktop");
            label(
                ui,
                "Tetapkan perintah berikut melalui pengaturan pintasan KDE atau GNOME.",
            );
            row(ui, "Buka panel", "pongo-cc    ·    Meta + Alt + F6");
            row(ui, "Kipas otomatis", "pongo-cc fan auto");
            row(ui, "Jalankan di NVIDIA", "pongo-cc gpu <program>");
            label(
                ui,
                "PRIME mengalihkan aplikasi yang diluncurkan, tanpa mengganti MUX.",
            );
        });
    }
    fn cpu_page(&mut self, ui: &mut Ui) {
        let c = self.snap.scaling.clone();
        let can = self.ready();
        card(ui, |ui| {
            title(
                ui,
                if self.snap.cpu.is_empty() {
                    "CPU"
                } else {
                    &self.snap.cpu
                },
            );
            label(
                ui,
                format!(
                    "{}   ·   {} kebijakan   ·   CPU 0  {}",
                    c.driver,
                    c.policies,
                    val(self.snap.freq, " MHz")
                ),
            );
            if let Some(on) = c.turbo {
                ui.horizontal(|ui| {
                    ui.label("Turbo Boost");
                    ui.add_enabled_ui(can, |ui| {
                        for (v, name) in [(true, "Aktif"), (false, "Nonaktif")] {
                            if chip(ui, name, v == on) && v != on {
                                self.send(Action::Tune(Setting::Turbo(v)))
                            }
                        }
                    });
                });
            } else {
                label(ui, "Turbo tidak diekspos kernel.")
            }
            if let Some([min, max]) = c.limits {
                label(
                    ui,
                    format!("intel_pstate   /   Batas saat ini {min}% – {max}%"),
                );
                ui.add(
                    Slider::new(&mut self.cpu_limits[0], 0..=100)
                        .suffix("%")
                        .text("Minimum"),
                );
                ui.add(
                    Slider::new(&mut self.cpu_limits[1], 1..=100)
                        .suffix("%")
                        .text("Maksimum"),
                );
                let [lo, hi] = self.cpu_limits;
                ui.horizontal(|ui| {
                    if action(
                        ui,
                        "Terapkan batas",
                        can && lo <= hi && [lo, hi] != [min, max],
                    ) {
                        self.send(Action::Tune(Setting::Limits(lo, hi)))
                    }
                    if ui.button("Muat nilai aktif").clicked() {
                        self.cpu_limits = [min, max]
                    }
                    if lo > hi {
                        ui.colored_label(GOLD, "Minimum melebihi maksimum.");
                    }
                });
            } else {
                label(ui, "Batas persentase intel_pstate tidak tersedia.")
            }
        });
        card(ui, |ui| {
            for (name, cur, items, epp) in [
                ("Governor", c.governor, c.governors, false),
                ("Preferensi energi (EPP)", c.epp, c.preferences, true),
            ] {
                title(ui, name);
                if items.is_empty() {
                    label(ui, "Tidak ada pilihan yang didukung semua inti.");
                    continue;
                }
                ui.add_enabled_ui(can, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for v in items {
                            if chip(ui, &v, cur == v) && cur != v {
                                self.send(Action::Tune(if epp {
                                    Setting::Epp(v)
                                } else {
                                    Setting::Governor(v)
                                }))
                            }
                        }
                    })
                });
                if cur == "beragam" {
                    label(ui, "Nilai setiap kebijakan berbeda.")
                }
            }
            label(
                ui,
                "Pilihan diterapkan ke semua kebijakan. Profil daya sistem bisa mengganti nilai ini.",
            );
        });
    }
    fn graphics_page(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "NVIDIA Power Off   /   Runtime D3");
            let Some(g) = self.snap.nvidia.clone() else {
                label(
                    ui,
                    "RTX 2050 tidak ditemukan pada bus PCI. Periksa driver dan mode daya.",
                );
                return;
            };
            row(ui, "Perangkat", format!("RTX 2050    ·    {}", g.pci));
            row(
                ui,
                "Status aktual",
                format!(
                    "{}    ·    {}    ·    power/control = {}",
                    g.runtime, g.state, g.policy
                ),
            );
            if g.policy == "auto" && g.runtime == "active" && g.displays.is_empty() {
                label(
                    ui,
                    "GPU masih aktif. Tutup aplikasi 3D dan pemantau GPU, lalu periksa kembali.",
                );
            }
            if !g.displays.is_empty() {
                ui.colored_label(
                    GOLD,
                    format!(
                        "Layar NVIDIA aktif di {}. Lepaskan untuk mode hemat.",
                        g.displays.join(", ")
                    ),
                );
            }
            if !g.usable() {
                label(ui, "Driver nvidia atau runtime PM belum tersedia.")
            }
            ui.horizontal(|ui| {
                let can = self.ready() && g.usable();
                if action(ui, "Tidur saat idle", can && g.displays.is_empty()) {
                    self.send(Action::Tune(Setting::NvidiaAuto(true)))
                }
                if ui.add_enabled(can, Button::new("Selalu aktif")).clicked() {
                    self.send(Action::Tune(Setting::NvidiaAuto(false)))
                }
            });
            label(
                ui,
                "Mode auto mengizinkan GPU tidur saat tidak digunakan. Periksa status suspended dan D3cold. Pembacaan NVML dapat membangunkannya.",
            );
        });
        card(ui, |ui| {
            title(ui, "PRIME Render Offload");
            label(
                ui,
                "Tulis nama program dan argumen. Gunakan tanda kutip untuk spasi. Tanpa shell.",
            );
            ui.add(
                TextEdit::singleline(&mut self.prime_cmd)
                    .desired_width(f32::INFINITY)
                    .hint_text("Contoh: blender"),
            );
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    "Jalankan di RTX",
                    !self.demo
                        && !self.busy
                        && !self.prime_cmd.trim().is_empty()
                        && self.snap.nvidia.as_ref().is_some_and(|g| g.driver),
                ) {
                    self.msg = performance::launch_prime(&self.prime_cmd)
                        .unwrap_or_else(|e| format!("Gagal · {e}"));
                }
                if ui.button("Salin opsi Steam").clicked() {
                    ui.ctx().copy_text("pongo-cc gpu %command%".into());
                    self.msg = "Opsi peluncuran Steam disalin.".into();
                }
                if ui.button("GPU Overclock").clicked() {
                    self.tab = 7;
                }
            });
            label(
                ui,
                "Untuk menguji renderer, jalankan pongo-cc gpu glxinfo -B di terminal.",
            );
        });
    }
    fn overclock_page(&mut self, ui: &mut Ui) {
        let can = self.ready() && self.snap.nvidia.as_ref().is_some_and(|g| g.is_2050());
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, "NVIDIA   /   P0");
                if action(ui, "Baca NVML", !self.busy) {
                    if self.demo {
                        self.msg = "Sampel simulasi.".into();
                    } else {
                        self.busy = true;
                        let tx = self.tx.clone();
                        thread::spawn(move || {
                            let _ = tx.send(Event::Offset(clock::info()));
                        });
                    }
                }
                if ui.add_enabled(can, Button::new("Reset ke 0 MHz")).clicked() {
                    self.send(Action::Tune(Setting::ResetClock))
                }
            });
            if let Some(i) = &self.oc {
                label(
                    ui,
                    format!(
                        "{}    ·    sampel {} °C    ·    core {:+} MHz    ·    VRAM {:+} MHz",
                        i.name, i.temperature, i.core.current, i.memory.current
                    ),
                );
            } else {
                label(
                    ui,
                    "Baca offset untuk memeriksa dukungan. Permintaan ini dapat membangunkan GPU.",
                );
            }
        });
        card(ui, |ui| {
            title(ui, "Sesi overclock sementara");
            let Some(i) = self.oc.clone() else {
                label(ui, "Kontrol akan tersedia setelah pembacaan berhasil.");
                return;
            };
            if !can {
                ui.colored_label(
                    GOLD,
                    "Penulisan memerlukan Pongo 725 dan driver NVIDIA untuk RTX 2050.",
                );
            }
            let mut valid = i.temperature < clock::TEMP_LIMIT;
            if !valid {
                ui.colored_label(GOLD, "Sampel suhu mencapai batas sesi. Tunggu hingga GPU dingin, lalu baca NVML lagi.");
            }
            for (idx, off, cap, name) in [(0, i.core, 100, "Core"), (1, i.memory, 300, "VRAM")] {
                let max = off.max.min(cap);
                if off.min > 0 || max < 0 {
                    label(ui, "Rentang NVML tidak kompatibel.");
                    valid = false;
                    continue;
                }
                ui.add(
                    Slider::new(&mut self.clocks[idx], 0..=max)
                        .suffix(" MHz")
                        .text(name),
                );
            }
            ui.add(
                Slider::new(&mut self.oc_time, 5..=600)
                    .suffix(" dtk")
                    .text("Durasi"),
            );
            if !self.snap.ac {
                ui.colored_label(GOLD, "Sambungkan adaptor daya untuk memulai.");
            }
            label(
                ui,
                format!(
                    "Target adalah offset absolut. Sesi meminta pemulihan nilai semula saat berakhir, adaptor dicabut, sensor gagal atau suhu mencapai {} °C.",
                    clock::TEMP_LIMIT
                ),
            );
            ui.checkbox(
                &mut self.oc_confirm,
                "Saya memahami risiko hang dan kehilangan data. Batas aplikasi tidak menjamin stabilitas.",
            );
            let [core, memory] = self.clocks;
            if action(
                ui,
                "Mulai sesi P0",
                can && valid && self.oc_confirm && self.snap.ac && (core > 0 || memory > 0),
            ) {
                self.send(Action::Tune(Setting::Clock {
                    core,
                    memory,
                    seconds: self.oc_time,
                }));
            }
        });
    }
    fn system(&mut self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, "Identitas perangkat");
            let s = &self.snap;
            row(
                ui,
                "Model",
                format!("{} {}  ·  BIOS {}", s.vendor, s.model, s.bios),
            );
            row(ui, "Kernel", &s.kernel);
            row(ui, "CPU", &s.cpu);
            row(ui, "Frekuensi CPU 0", val(s.freq, " MHz"));
            row(ui, "GPU", format!("{}  ·  {}", s.gpu, val(s.power, " W")));
            row(
                ui,
                "Modul",
                if s.modules.is_empty() {
                    "—".to_owned()
                } else {
                    s.modules.join(", ")
                },
            );
            row(
                ui,
                "hwmon",
                if s.chips.is_empty() {
                    "—".to_owned()
                } else {
                    s.chips.join(", ")
                },
            );
            row(
                ui,
                "Status tray",
                if self._tray.is_some() {
                    "Terhubung"
                } else {
                    "Tidak aktif"
                },
            );
            if ui.button("Salin laporan JSON").clicked() {
                ui.ctx()
                    .copy_text(serde_json::to_string_pretty(&self.snap).unwrap());
                self.msg = "Laporan disalin.".into();
            }
        });
        card(ui, |ui| {
            title(ui, "Preferensi");
            ui.add_enabled_ui(!self.demo,|ui|{
                if self.snap.nvidia.as_ref().is_some_and(|g|g.policy=="auto"){
                    label(ui, "Pemantauan nvidia-smi dijeda selama Runtime D3 otomatis.");
                }else{
                    ui.checkbox(&mut self.nvidia,"Baca nvidia-smi setiap 2 detik. Dapat membangunkan GPU dan menambah konsumsi daya.");
                }
                let mut startup=desktop::startup();
                if ui.checkbox(&mut startup,"Buka panel saat masuk desktop").changed(){let _=self.tx.send(Event::Status(desktop::autostart(startup).unwrap_or_else(|e|e)));}
            });
            label(ui, "Pengaturan kipas manual tidak dijalankan otomatis.");
        });
    }
}
impl eframe::App for Panel {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.tick();
        ctx.request_repaint_after(Duration::from_millis(300));
        SidePanel::left("nav")
            .exact_width(188.)
            .resizable(false)
            .frame(Frame::new().fill(NAV).inner_margin(16))
            .show(ctx, |ui| {
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(28., 28.), Sense::hover());
                    for (x, h) in [(0., 14.), (9., 24.), (18., 19.)] {
                        ui.painter().rect_filled(
                            Rect::from_min_size(r.min + vec2(x, 26. - h), vec2(6., h)),
                            3,
                            MINT,
                        );
                    }
                    ui.label(T::new("PONGO").size(22.).strong());
                });
                label(ui, "Control Center");
                ui.add_space(16.);
                for (i, t) in TABS.iter().enumerate() {
                    let on = i == self.tab;
                    let b = Button::new(T::new(*t).size(15.).color(if on { MINT } else { SOFT }))
                        .min_size(vec2(ui.available_width(), 34.))
                        .fill(if on { C::from_rgb(24, 56, 54) } else { NAV })
                        .stroke(Stroke::NONE)
                        .corner_radius(9);
                    if ui.add(b).clicked() {
                        self.tab = i;
                    }
                }
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    label(ui, format!("Linux    /    v{}", env!("CARGO_PKG_VERSION")));
                    ui.label(
                        T::new(if self.demo {
                            " SIMULASI"
                        } else if hardware::is_target(&self.snap) {
                            " PONGO 725"
                        } else {
                            " HANYA BACA"
                        })
                        .color(if self.demo { GOLD } else { MINT })
                        .strong(),
                    );
                });
            });
        TopBottomPanel::bottom("status")
            .frame(Frame::new().fill(NAV).inner_margin(14))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.busy {
                        ui.spinner();
                        if self.session && ui.button("Akhiri sesi").clicked() {
                            self.stop.store(true, Ordering::Release);
                        }
                        if let Some(n) = self.sample.as_ref().and_then(|r| r.remaining) {
                            ui.label(format!("{n} dtk"));
                        }
                    }
                    ui.label(
                        T::new(&self.msg)
                            .color(if self.msg.starts_with("Gagal") {
                                GOLD
                            } else {
                                SOFT
                            })
                            .size(13.),
                    );
                });
            });
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(26))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(T::new(TABS[self.tab]).size(30.).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            T::new(format!("{}  {}", self.snap.vendor, self.snap.model))
                                .color(MINT)
                                .strong(),
                        );
                    });
                });
                label(ui, SUB[self.tab]);
                ui.add_space(10.);
                ScrollArea::vertical()
                    .id_salt(self.tab)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        0 => self.dashboard(ui),
                        1 => self.cooling(ui),
                        2 => self.power(ui),
                        3 => self.keyboard(ui),
                        4 => self.shortcuts(ui),
                        5 => self.cpu_page(ui),
                        6 => self.graphics_page(ui),
                        7 => self.overclock_page(ui),
                        _ => self.system(ui),
                    });
            });
        self.frames += 1;
        if let Some(file) = &self.shot {
            if self.frames == 4 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            let mut captured = false;
            ctx.input(|i| {
                for event in &i.events {
                    if let egui::Event::Screenshot { image, .. } = event {
                        let mut enc = png::Encoder::new(
                            std::fs::File::create(file).unwrap(),
                            image.width() as u32,
                            image.height() as u32,
                        );
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        enc.write_header()
                            .unwrap()
                            .write_image_data(
                                &image
                                    .pixels
                                    .iter()
                                    .flat_map(|c| c.to_array())
                                    .collect::<Vec<_>>(),
                            )
                            .unwrap();
                        captured = true;
                    }
                }
            });
            if captured {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}
pub fn launch(demo: bool, shot: Option<String>) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1050., 736.])
            .with_min_inner_size([850., 580.])
            .with_app_id("pongo-cc"),
        ..Default::default()
    };
    eframe::run_native(
        "Pongo Control Center",
        options,
        Box::new(move |cc| Ok(Box::new(Panel::new(&cc.egui_ctx, demo, shot)))),
    )
    .map_err(|e| e.to_string())
}
