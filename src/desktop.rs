use crate::Result;
use eframe::egui;
use ksni::blocking::TrayMethods;
use std::{env, fs, path::PathBuf, process::Command};

pub fn binding(key: &str, seq: &str) -> Result<String> {
    if !matches!(
        key,
        "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" | "capslock" | "insert"
    ) {
        return Err("Pilih tombol dari daftar".into());
    }
    let safe = seq.len() <= 96
        && !seq.trim().is_empty()
        && seq
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b' '));
    if !safe {
        return Err("Gunakan huruf, angka, tanda hubung dan spasi (maks. 96).".into());
    }
    Ok(format!("{key} = macro({})", seq.trim()))
}
pub fn bind(key: &str, seq: &str) -> Result<String> {
    let line = binding(key, seq)?;
    let o = Command::new("/usr/bin/keyd")
        .args(["bind", &line])
        .output()
        .map_err(|e| format!("keyd: {e}"))?;
    if o.status.success() {
        Ok(format!("Makro aktif sampai keyd dimuat ulang: {line}"))
    } else {
        Err(format!(
            "keyd menolak makro. {}",
            String::from_utf8_lossy(&o.stderr)
        ))
    }
}
fn config() -> Result<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        .ok_or("Direktori konfigurasi tidak ditemukan".into())
}
fn startup_file() -> Result<PathBuf> {
    Ok(config()?.join("autostart/pongo-cc.desktop"))
}
pub fn startup() -> bool {
    startup_file().is_ok_and(|p| p.is_file())
}
pub fn autostart(enable: bool) -> Result<String> {
    let path = startup_file()?;
    let data = include_str!("../pongo-cc.desktop");
    if enable {
        if !std::path::Path::new(crate::BIN).exists() {
            return Err("Pasang paket Arch dahulu".into());
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        use std::io::Write;
        fs::File::create_new(path)
            .and_then(|mut f| f.write_all(data.as_bytes()))
            .map_err(|e| e.to_string())?;
    } else {
        if fs::read_to_string(&path).unwrap_or_default() != data {
            return Err("Berkas autostart sudah dimodifikasi, tidak dihapus".into());
        }
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok("Pengaturan masuk desktop diperbarui.".into())
}
pub struct Tray(pub egui::Context);
impl Tray {
    fn open(&self) {
        self.0
            .send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.0.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.0.request_repaint();
    }
}
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "pongo-cc".into()
    }
    fn icon_name(&self) -> String {
        "pongo-cc".into()
    }
    fn title(&self) -> String {
        "Pongo Control Center".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        self.open()
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Buka panel".into(),
                activate: Box::new(|t: &mut Self| t.open()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Keluar".into(),
                activate: Box::new(|t: &mut Self| {
                    t.0.send_viewport_cmd(egui::ViewportCommand::Close)
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}
pub fn tray(ctx: &egui::Context) -> Option<ksni::blocking::Handle<Tray>> {
    Tray(ctx.clone()).spawn().ok()
}
